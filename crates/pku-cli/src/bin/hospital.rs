#[tokio::main]
async fn main() -> anyhow::Result<()> {
    pku_hospital::run().await
}
