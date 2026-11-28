#[tokio::main]
async fn main() -> anyhow::Result<()> {
    pku_venues::run().await
}
