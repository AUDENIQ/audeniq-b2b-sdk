# AUDENIQ B2B Rust SDK

Server-side asynchronous Rust client. Keep client secrets in the integrating company's secret manager, never a browser or mobile application.

This workspace crate is not yet published to crates.io. For a reproducible integration, pin the Git revision or vendor the crate:

```toml
[dependencies]
audeniq-b2b-sdk = { path = "../audeniq/crates/b2b-sdk" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust,no_run
use audeniq_b2b_sdk::Client;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::new(
        &std::env::var("AUDENIQ_B2B_BASE_URL")?, // https://<API host>/v1/apps/b2b
        std::env::var("AUDENIQ_B2B_CLIENT_ID")?,
        std::env::var("AUDENIQ_B2B_CLIENT_SECRET")?,
    )?;
    let policy = client.operating_policy().await?;
    let platforms = client.capabilities(None).await?;
    println!("Brand: {}, DSP response: {}", policy.policy.brand_name, platforms);
    Ok(())
}
```

`cargo run -p audeniq-b2b-sdk --example fromband` performs read-only connection checks. It does not change the company's operating policies or submit a release.

Authentication uses client credentials with a cached token and a mutex preventing concurrent token refresh storms. Redirects are disabled. HTTPS is required outside loopback. Resource paths cannot leave the B2B API base. Read requests refresh an expired token once. GET and explicitly receipt-backed writes can retry bounded 429/502/503/504 responses; generic writes are never retried automatically. After a transport error, query operation state and reuse the same idempotency key before attempting the write again.

Money is an exact decimal string in the row's currency. Do not convert it to an IEEE floating-point number. `page()` keeps cursors opaque, bounds page sizes, and rejects a server response that repeats the requested cursor. Process and commit a page before saving its next cursor.

For incoming webhooks call `verify_webhook(secret, raw_body, timestamp, signature, unix_seconds)` before parsing. Verify the exact request bytes, persist event IDs for deduplication, acknowledge promptly, and process asynchronously. The verifier enforces the API's five-minute timestamp tolerance. It does not replace durable replay protection.

Typed methods cover white-label policies, customer review, DSP policy, rights proposals and holds, royalty hierarchies, FX allocation, ERN intake and pagination. `request()` supports the remaining published REST API without unsafe automatic write replay. Rustdoc and `/openapi.json` are the source for signatures and HTTP scopes.
