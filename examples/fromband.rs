//! Run with AUDENIQ_B2B_BASE_URL, AUDENIQ_B2B_CLIENT_ID and
//! AUDENIQ_B2B_CLIENT_SECRET supplied by your server's secret manager.
//! Read-only connection check; does not activate policies or send releases.
use audeniq_b2b_sdk::Client;
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::new(
        &std::env::var("AUDENIQ_B2B_BASE_URL")?,
        std::env::var("AUDENIQ_B2B_CLIENT_ID")?,
        std::env::var("AUDENIQ_B2B_CLIENT_SECRET")?,
    )?;
    let context = client.operating_context().await?;
    println!("Partner operating context: {}", context);
    let policy = client.review_workflow().await?;
    println!(
        "First review enabled: {}; required approvals: {}",
        policy.policy.enabled, policy.policy.required_approvals
    );
    let capabilities = client.capabilities(None).await?;
    println!("DSP supply: {capabilities}");
    Ok(())
}
