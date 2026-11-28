#[tokio::main]
async fn main() -> anyhow::Result<()> {
    pku_simso::run().await
}
