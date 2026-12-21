//! F-Eco sign-in pieces (M16): where the session secret is kept, the browser sign-in
//! (OAuth authorization code with PKCE and a loopback redirect) and the launch code F-Launcher
//! passes to the app. Nothing here talks to the network except the loopback socket.
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

/// Where the session secret lives. Only the operating system's credential store is used for
/// real; nothing is written to a file.
pub trait SessionStore: Send + Sync {
    fn load(&self) -> Option<String>;
    fn save(&self, secret: &str) -> Result<(), String>;
    fn clear(&self);
}

/// Windows Credential Manager, macOS Keychain, or the Secret Service on Linux.
///
/// One entry per app instance: the entry name is derived from the data directory, so two
/// windows started with different `VIETMEET_DATA_DIR` keep separate sessions. The default data
/// directory keeps the original entry name (`session`), so an existing single-instance sign-in
/// still resumes. An old `session` entry is never used by an instance with another data dir.
pub struct KeyringStore {
    service: String,
    user: String,
}

/// Entry name for a data directory: `session` for the default directory, otherwise
/// `session-<first 8 bytes of SHA-256 of the directory path, in hex>`.
pub fn session_entry_name(data_dir: &Path, default_dir: &Path) -> String {
    let data = normalize(data_dir);
    if data == normalize(default_dir) {
        return "session".into();
    }
    let digest = Sha256::digest(data.to_string_lossy().as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("session-{hex}")
}

/// Canonical form when the directory exists, otherwise the absolute path with a trailing
/// separator dropped.
fn normalize(path: &Path) -> PathBuf {
    if let Ok(real) = std::fs::canonicalize(path) {
        return real;
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|d| d.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    abs.components().collect()
}

impl KeyringStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            service: "vietmeet".into(),
            user: session_entry_name(data_dir, &crate::config::default_data_dir()),
        }
    }

    fn entry(&self) -> Result<keyring::Entry, keyring::Error> {
        keyring::Entry::new(&self.service, &self.user)
    }
}

impl SessionStore for KeyringStore {
    fn load(&self) -> Option<String> {
        match self.entry().and_then(|e| e.get_password()) {
            Ok(secret) => Some(secret),
            Err(keyring::Error::NoEntry) => None,
            Err(e) => {
                log::warn!("credential store unavailable: {e}");
                None
            }
        }
    }

    fn save(&self, secret: &str) -> Result<(), String> {
        self.entry()
            .and_then(|e| e.set_password(secret))
            .map_err(|e| e.to_string())
    }

    fn clear(&self) {
        match self.entry().and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(e) => log::warn!("could not remove the stored session: {e}"),
        }
    }
}

/// Keeps the secret in memory (tests, and `VIETMEET_FAKE=1`).
#[derive(Default, Clone)]
pub struct MemoryStore(pub Arc<Mutex<Option<String>>>);

impl SessionStore for MemoryStore {
    fn load(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }

    fn save(&self, secret: &str) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(secret.to_owned());
        Ok(())
    }

    fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64 with the URL-safe alphabet and no padding (RFC 4648 §5), as PKCE needs.
pub fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

/// A PKCE pair (RFC 7636, method S256).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn new() -> Self {
        let mut bytes = Vec::with_capacity(32);
        bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
        bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
        Self::from_verifier(base64url(&bytes))
    }

    pub fn from_verifier(verifier: String) -> Self {
        let challenge = base64url(&Sha256::digest(verifier.as_bytes()));
        Self {
            verifier,
            challenge,
        }
    }
}

impl Default for Pkce {
    fn default() -> Self {
        Self::new()
    }
}

/// Percent-encode a query value.
pub fn encode_component(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode_component(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if bytes.len() >= i + 3 => match u8::from_str_radix(&text[i + 1..i + 3], 16) {
                Ok(b) => {
                    out.push(b);
                    i += 2;
                }
                Err(_) => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The page the user signs in on. The nonce is the PKCE challenge: the server recomputes it from
/// the verifier and checks it in the ID token, so the exchange needs no extra field.
pub fn authorize_url(
    base: &str,
    client_id: &str,
    redirect_uri: &str,
    challenge: &str,
    state: &str,
) -> String {
    let sep = if base.contains('?') { '&' } else { '?' };
    format!(
        "{base}{sep}response_type=code&client_id={}&redirect_uri={}&code_challenge={}&code_challenge_method=S256&scope={}&state={}&nonce={}",
        encode_component(client_id),
        encode_component(redirect_uri),
        encode_component(challenge),
        encode_component("openid profile email"),
        encode_component(state),
        encode_component(challenge),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallbackError {
    /// The browser asked for something else (a favicon, a probe).
    NotTheCallback,
    /// The `state` does not match: not our request.
    WrongState,
    /// The issuer answered with an error (the user said no).
    Denied,
}

/// The authorization code in the first line of the browser's request to the loopback redirect.
pub fn parse_callback(request_line: &str, expected_state: &str) -> Result<String, CallbackError> {
    let mut parts = request_line.split_whitespace();
    if parts.next() != Some("GET") {
        return Err(CallbackError::NotTheCallback);
    }
    let target = parts.next().ok_or(CallbackError::NotTheCallback)?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/callback" {
        return Err(CallbackError::NotTheCallback);
    }
    let get = |key: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(k, _)| *k == key)
            .map(|(_, v)| decode_component(v))
    };
    if get("state").as_deref() != Some(expected_state) {
        return Err(CallbackError::WrongState);
    }
    if get("error").is_some() {
        return Err(CallbackError::Denied);
    }
    get("code")
        .filter(|c| !c.is_empty())
        .ok_or(CallbackError::Denied)
}

/// What the browser tab shows once the redirect arrived.
const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>VietMeet</title>\
<p style=\"font-family:sans-serif;margin:3em\">Đăng nhập xong. Bạn có thể đóng tab này và quay lại VietMeet.</p>";

/// Wait on the loopback listener for the redirect. `stop` is polled so the user can cancel.
pub fn wait_for_code(
    listener: &TcpListener,
    expected_state: &str,
    timeout: Duration,
    stop: &dyn Fn() -> bool,
) -> Result<String, CallbackError> {
    listener
        .set_nonblocking(true)
        .map_err(|_| CallbackError::Denied)?;
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline && !stop() {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let line = head.lines().next().unwrap_or("");
                let result = parse_callback(line, expected_state);
                let (status, body) = match &result {
                    Ok(_) => ("200 OK", DONE_PAGE),
                    Err(CallbackError::NotTheCallback) => ("404 Not Found", ""),
                    Err(_) => ("400 Bad Request", ""),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                match result {
                    Err(CallbackError::NotTheCallback) => {}
                    other => return other,
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    Err(CallbackError::Denied)
}

/// Bind the loopback port the redirect comes back to.
pub fn bind_loopback() -> std::io::Result<(TcpListener, String)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    Ok((listener, format!("http://127.0.0.1:{port}/callback")))
}

/// Open a page in the default browser.
pub fn open_in_browser(url: &str) -> bool {
    use std::process::{Command, Stdio};
    let mut command = if cfg!(target_os = "windows") {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

/// The launch code F-Launcher passes: `FECO_LAUNCH_CODE`, `--launch-code <code>` or
/// `vietmeet://launch?code=<code>`.
pub fn launch_code<I: IntoIterator<Item = String>>(args: I, env: Option<String>) -> Option<String> {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--launch-code" {
            return args.next().filter(|c| !c.trim().is_empty());
        }
        if let Some(code) = arg.strip_prefix("--launch-code=") {
            return Some(code.to_owned()).filter(|c| !c.trim().is_empty());
        }
        if arg.to_lowercase().starts_with("vietmeet://launch")
            && let Some((_, query)) = arg.split_once('?')
            && let Some(code) = query
                .split('&')
                .filter_map(|p| p.split_once('='))
                .find(|(k, _)| *k == "code")
        {
            return Some(decode_component(code.1)).filter(|c| !c.is_empty());
        }
    }
    env.map(|c| c.trim().to_owned()).filter(|c| !c.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_data_dir_keeps_the_original_entry_name() {
        let default = Path::new("/nonexistent/share/vietmeet");
        assert_eq!(session_entry_name(default, default), "session");
        assert_eq!(
            session_entry_name(Path::new("/nonexistent/share/vietmeet/"), default),
            "session"
        );
    }

    #[test]
    fn different_data_dirs_get_different_entry_names() {
        let default = Path::new("/nonexistent/share/vietmeet");
        let a = session_entry_name(Path::new("/nonexistent/a"), default);
        let b = session_entry_name(Path::new("/nonexistent/b"), default);
        assert_ne!(a, b);
        assert_ne!(a, "session");
        assert!(a.starts_with("session-") && a.len() == "session-".len() + 16);
        assert_eq!(a, session_entry_name(Path::new("/nonexistent/a/"), default));
    }

    #[test]
    fn symlinked_data_dirs_share_one_entry() {
        let base = std::env::temp_dir().join(format!("vm-keying-{}", uuid::Uuid::new_v4()));
        let real = base.join("real");
        std::fs::create_dir_all(&real).unwrap();
        #[cfg(unix)]
        {
            let link = base.join("link");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            let default = Path::new("/nonexistent/share/vietmeet");
            assert_eq!(
                session_entry_name(&real, default),
                session_entry_name(&link, default)
            );
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn base64url_matches_the_rfc_vectors() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(b"foob"), "Zm9vYg");
        assert_eq!(base64url(&[0xfb, 0xff, 0xfe]), "-__-");
    }

    #[test]
    fn the_challenge_matches_the_rfc_7636_example() {
        let pkce = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into());
        assert_eq!(
            pkce.challenge,
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn a_new_pair_is_long_url_safe_and_different_each_time() {
        let a = Pkce::new();
        assert_eq!(a.verifier.len(), 43);
        assert!(
            a.verifier
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        assert_ne!(a.verifier, Pkce::new().verifier);
        assert_eq!(Pkce::from_verifier(a.verifier.clone()), a);
    }

    #[test]
    fn the_authorize_url_carries_every_part_encoded() {
        let url = authorize_url(
            "https://id.example/authorize",
            "vietmeet",
            "http://127.0.0.1:5555/callback",
            "CH",
            "st",
        );
        assert!(
            url.starts_with("https://id.example/authorize?response_type=code&client_id=vietmeet")
        );
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A5555%2Fcallback"));
        assert!(url.contains("code_challenge=CH&code_challenge_method=S256"));
        assert!(url.contains("&scope=openid%20profile%20email&state=st"));
        // The nonce equals the challenge: the server recomputes it from the verifier.
        assert!(url.ends_with("&nonce=CH"));
        let with_query = authorize_url("https://id.example/a?x=1", "c", "r", "h", "s");
        assert!(with_query.contains("a?x=1&response_type=code"));
    }

    #[test]
    fn the_callback_gives_the_code_only_for_our_state() {
        assert_eq!(
            parse_callback("GET /callback?code=abc%2B1&state=S HTTP/1.1", "S").as_deref(),
            Ok("abc+1")
        );
        assert_eq!(
            parse_callback("GET /callback?code=abc&state=other HTTP/1.1", "S"),
            Err(CallbackError::WrongState)
        );
        assert_eq!(
            parse_callback("GET /callback?error=access_denied&state=S HTTP/1.1", "S"),
            Err(CallbackError::Denied)
        );
        assert_eq!(
            parse_callback("GET /callback?state=S HTTP/1.1", "S"),
            Err(CallbackError::Denied)
        );
        assert_eq!(
            parse_callback("GET /favicon.ico HTTP/1.1", "S"),
            Err(CallbackError::NotTheCallback)
        );
        assert_eq!(
            parse_callback("POST /callback?code=a&state=S HTTP/1.1", "S"),
            Err(CallbackError::NotTheCallback)
        );
    }

    #[test]
    fn the_loopback_redirect_is_received_and_a_stray_request_is_skipped() {
        let (listener, redirect) = bind_loopback().unwrap();
        let port: u16 = redirect
            .trim_start_matches("http://127.0.0.1:")
            .trim_end_matches("/callback")
            .parse()
            .unwrap();
        let browser = std::thread::spawn(move || {
            let get = |path: &str| {
                let mut s = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
                write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let mut answer = String::new();
                s.read_to_string(&mut answer).unwrap();
                answer
            };
            let stray = get("/favicon.ico");
            let done = get("/callback?code=the-code&state=S1");
            (stray, done)
        });
        let code = wait_for_code(&listener, "S1", Duration::from_secs(5), &|| false);
        assert_eq!(code.as_deref(), Ok("the-code"));
        let (stray, done) = browser.join().unwrap();
        assert!(stray.starts_with("HTTP/1.1 404"));
        assert!(done.starts_with("HTTP/1.1 200") && done.contains("Đăng nhập xong"));
    }

    #[test]
    fn waiting_stops_when_asked_to() {
        let (listener, _) = bind_loopback().unwrap();
        let started = Instant::now();
        let result = wait_for_code(&listener, "S", Duration::from_secs(30), &|| true);
        assert_eq!(result, Err(CallbackError::Denied));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn the_launch_code_comes_from_the_arguments_or_the_environment() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            launch_code(args(&["d", "--launch-code", "abc"]), None).as_deref(),
            Some("abc")
        );
        assert_eq!(
            launch_code(args(&["d", "--launch-code=xyz"]), Some("env".into())).as_deref(),
            Some("xyz")
        );
        assert_eq!(
            launch_code(args(&["d", "vietmeet://launch?code=a%3Db&x=1"]), None).as_deref(),
            Some("a=b")
        );
        assert_eq!(
            launch_code(args(&["d"]), Some(" env ".into())).as_deref(),
            Some("env")
        );
        assert_eq!(launch_code(args(&["d"]), Some("  ".into())), None);
        assert_eq!(launch_code(args(&["d", "vietmeet://join/abc"]), None), None);
    }

    /// The package carries the F-Launcher manifest, and the app has no updater of its own.
    #[test]
    fn the_manifest_exists_and_the_app_depends_on_no_updater() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let manifest = std::fs::read_to_string(root.join("integrations/f-eco/f-app.toml")).unwrap();
        for needle in [
            "id = \"vietmeet\"",
            "[scopes]",
            "[permissions]",
            "camera = true",
        ] {
            assert!(manifest.contains(needle), "{needle}");
        }
        let cargo = std::fs::read_to_string(root.join("apps/desktop/Cargo.toml")).unwrap();
        for updater in [
            "self_update",
            "self-update",
            "auto-update",
            "tauri-plugin-updater",
            "sparkle",
            "velopack",
        ] {
            assert!(!cargo.contains(updater), "{updater}");
        }
    }

    #[test]
    fn the_memory_store_keeps_and_forgets() {
        let store = MemoryStore::default();
        assert_eq!(store.load(), None);
        store.save("s1").unwrap();
        assert_eq!(store.load().as_deref(), Some("s1"));
        store.clear();
        assert_eq!(store.load(), None);
    }
}
