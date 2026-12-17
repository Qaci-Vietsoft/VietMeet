use std::{env, sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use reqwest::{Client, Method, Response, Url, header};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, postgres::PgPoolOptions};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::Error;

pub(super) const STORE_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const UNAVAILABLE: Error = Error(
    axum::http::StatusCode::SERVICE_UNAVAILABLE,
    "storage_unavailable",
);

pub(crate) struct Storage {
    endpoint: Url,
    bucket: String,
    region: String,
    access_key: String,
    secret: String,
    link_key: [u8; 32],
    client: Client,
    /// Operation charges commit independently of the file transaction and before S3.
    counters: PgPool,
    class_a: i64,
    class_b: i64,
    pub(super) max_file: i64,
    pub(super) user_bytes: i64,
    pub(super) global_bytes: i64,
    pub(super) ttl: i64,
    pub(super) upload_rate: i64,
    pub(super) transfers: Arc<Semaphore>,
}

fn setting(prefix: &str, name: &str) -> String {
    format!("{prefix}_{name}")
}

fn required(prefix: &str, name: &str) -> Result<String, String> {
    let key = setting(prefix, name);
    env::var(&key)
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("Missing {key}"))
}

fn cap(prefix: &str, name: &str, default: i64, min: i64) -> Result<i64, String> {
    let key = setting(prefix, name);
    match env::var(&key) {
        Ok(value) => value
            .parse::<i64>()
            .ok()
            .filter(|value| (min..=default).contains(value))
            .ok_or_else(|| format!("{key} must be between {min} and {default}")),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(_) => Err(format!("Invalid {key}")),
    }
}

fn safe_component(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

pub(super) fn hmac(key: &[u8], data: &str) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data.as_bytes());
    mac.finalize().into_bytes().into()
}

pub(super) fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

impl Storage {
    pub(crate) fn from_env(database_url: &str) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        let cloud = env::var("VIETMEET_R2_ENABLED").as_deref() == Ok("1");
        let local = env::var("VIETMEET_FILES_ENABLED").as_deref() == Ok("1");
        let prefix = match (cloud, local) {
            (true, true) => return Err("Select one file storage backend".into()),
            (true, false) => "VIETMEET_R2",
            (false, true) => "VIETMEET_FILES",
            (false, false) => return Ok(None),
        };
        let endpoint = Url::parse(&required(prefix, "ENDPOINT")?)
            .map_err(|_| "Invalid storage endpoint URL")?;
        if endpoint.host_str().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || endpoint.path() != "/"
            || (cloud && endpoint.scheme() != "https")
            || !matches!(endpoint.scheme(), "http" | "https")
        {
            return Err("Invalid storage endpoint URL".into());
        }
        let bucket = required(prefix, "BUCKET")?;
        let region = if cloud { "auto" } else { "us-east-1" }.to_owned();
        let access_key = required(prefix, "ACCESS_KEY_ID")?;
        if !safe_component(&bucket) || !safe_component(&access_key) {
            return Err("Invalid storage bucket or access key ID".into());
        }
        let secret = required(prefix, "SECRET_ACCESS_KEY")?;
        let link_key = hmac(secret.as_bytes(), "VietMeet file transfer URL");
        let counters = PgPoolOptions::new()
            .max_connections(2)
            .connect_lazy(database_url)?;
        Ok(Some(Self {
            endpoint,
            bucket,
            region,
            access_key,
            secret,
            link_key,
            client: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .timeout(STORE_TIMEOUT)
                .build()?,
            counters,
            class_a: cap(prefix, "MONTHLY_MAX_CLASS_A", 300_000, 0)?,
            class_b: cap(prefix, "MONTHLY_MAX_CLASS_B", 3_000_000, 0)?,
            max_file: cap(prefix, "MAX_FILE_BYTES", 25_000_000, 1)?,
            user_bytes: cap(prefix, "USER_MAX_BYTES", 200_000_000, 0)?,
            global_bytes: cap(prefix, "GLOBAL_MAX_BYTES", 5_000_000_000, 0)?,
            ttl: cap(prefix, "PRESIGN_TTL_SECONDS", 300, 1)?,
            upload_rate: cap(prefix, "UPLOADS_PER_USER_PER_MINUTE", 6, 0)?,
            transfers: Arc::new(Semaphore::new(4)),
        }))
    }

    pub(super) fn sign_link(&self, path: &str, user: uuid::Uuid, expires: i64) -> String {
        let bytes = hmac(&self.link_key, &format!("{path}\n{user}\n{expires}"));
        hex(&bytes)
    }

    pub(super) async fn check_read_available(&self) -> Result<(), Error> {
        let used: Option<i64> = sqlx::query_scalar(
            "SELECT count FROM file_storage_operations
             WHERE month = date_trunc('month', timezone('UTC', clock_timestamp()))::date AND class = $1",
        ).bind("b").fetch_optional(&self.counters).await?;
        if used.unwrap_or(0) >= self.class_b {
            return Err(super::QUOTA);
        }
        Ok(())
    }

    async fn charge(db: &mut PgConnection, class: &str, limit: i64) -> Result<String, Error> {
        sqlx::query_scalar(
            "INSERT INTO file_storage_operations (month, class, count)
             SELECT date_trunc('month', timezone('UTC', clock_timestamp()))::date, $1, 1 WHERE $2 > 0
             ON CONFLICT (month, class) DO UPDATE SET count = file_storage_operations.count + 1
             WHERE file_storage_operations.count < $2
             RETURNING month::text",
        )
        .bind(class)
        .bind(limit)
        .fetch_optional(db)
        .await?
        .ok_or(super::QUOTA)
    }

    pub(super) async fn reserve_put(
        &self,
        db: &mut PgConnection,
        file: Uuid,
        version: i32,
    ) -> Result<(), Error> {
        let month = Self::charge(db, "a", self.class_a).await?;
        sqlx::query("INSERT INTO file_put_reservations (file_id, version, month) VALUES ($1, $2, $3::text::date)")
            .bind(file).bind(version).bind(month).execute(db).await?;
        Ok(())
    }

    pub(super) async fn put(
        &self,
        file: Uuid,
        version: i32,
        key: &str,
        body: axum::body::Bytes,
    ) -> Result<Response, Error> {
        let mut tx = self.counters.begin().await?;
        let prepaid: Option<bool> = sqlx::query_scalar(
            "DELETE FROM file_put_reservations WHERE file_id = $1 AND version = $2
             RETURNING month = date_trunc('month', timezone('UTC', clock_timestamp()))::date",
        )
        .bind(file)
        .bind(version)
        .fetch_optional(&mut *tx)
        .await?;
        if prepaid != Some(true) {
            Self::charge(&mut tx, "a", self.class_a).await?;
        }
        tx.commit().await?;
        self.send(Method::PUT, key, Some(body)).await
    }

    pub(super) async fn request(&self, method: Method, key: &str) -> Result<Response, Error> {
        let (class, limit) = match method {
            Method::DELETE => ("free", i64::MAX),
            Method::HEAD | Method::GET => ("b", self.class_b),
            _ => return Err(Error::INTERNAL),
        };
        Self::charge(&mut *self.counters.acquire().await?, class, limit).await?;
        self.send(method, key, None).await
    }

    async fn send(
        &self,
        method: Method,
        key: &str,
        body: Option<axum::body::Bytes>,
    ) -> Result<Response, Error> {
        let path = format!("/{}/{key}", self.bucket);
        let url = self.endpoint.join(&path).map_err(|_| Error::INTERNAL)?;
        let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
        let payload = digest(body.as_deref().unwrap_or_default());
        let now = DateTime::<Utc>::from(std::time::SystemTime::now());
        let date = now.format("%Y%m%d");
        let time = now.format("%Y%m%dT%H%M%SZ");
        let scope = format!("{date}/{}/s3/aws4_request", self.region);
        let headers = "host;x-amz-content-sha256;x-amz-date";
        let canonical = format!(
            "{method}\n{path}\n\nhost:{host}\nx-amz-content-sha256:{payload}\nx-amz-date:{time}\n\n{headers}\n{payload}"
        );
        let signing_input = format!(
            "AWS4-HMAC-SHA256\n{time}\n{scope}\n{}",
            digest(canonical.as_bytes())
        );
        let key = hmac(format!("AWS4{}", self.secret).as_bytes(), &date.to_string());
        let key = hmac(&hmac(&hmac(&key, &self.region), "s3"), "aws4_request");
        let signature = hex(&hmac(&key, &signing_input));
        let mut request = self.client.request(method.clone(), url)
            .header("x-amz-content-sha256", payload)
            .header("x-amz-date", time.to_string())
            .header(header::AUTHORIZATION, format!(
                "AWS4-HMAC-SHA256 Credential={}/{scope},SignedHeaders={headers},Signature={signature}",
                self.access_key
            ));
        if let Some(body) = body {
            request = request.body(body);
        }
        request.send().await.map_err(|_| UNAVAILABLE)
    }
}

fn hex(bytes: &[u8; 32]) -> String {
    use std::fmt::Write;
    let mut output = String::with_capacity(64);
    for byte in bytes {
        write!(output, "{byte:02x}").expect("writing to a String succeeds");
    }
    output
}
