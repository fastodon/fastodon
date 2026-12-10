#[tokio::main]
pub async fn start() -> Result<(), Box<dyn std::error::Error>> {
    mastodon_streaming::run().await
}
