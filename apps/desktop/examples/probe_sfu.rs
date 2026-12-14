//! Verify a native SDK connection using a short-lived room token.
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("LIVEKIT_PUBLIC_URL")?;
    let token = std::env::var("LIVEKIT_TOKEN")?;
    let (room, _events) = tokio::time::timeout(
        Duration::from_secs(20),
        livekit::Room::connect(&url, &token, Default::default()),
    )
    .await??;
    room.close().await?;
    Ok(())
}
