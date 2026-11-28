#[tokio::main]
async fn main() -> anyhow::Result<()> {
    pku_shuttle::run().await
}
