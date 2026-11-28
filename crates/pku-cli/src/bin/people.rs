#[tokio::main]
async fn main() -> anyhow::Result<()> {
    pku_campus_services::run_people().await
}
