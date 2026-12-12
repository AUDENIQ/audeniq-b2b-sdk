# AUDENIQ B2B Rust SDK

Server-side asynchronous Rust client. Keep client secrets in the integrating company's secret manager, never a browser or mobile application.

This crate is not yet published to crates.io. For a reproducible integration, pin the Git tag or vendor the crate:

```toml
[dependencies]
audeniq-b2b-sdk = { git = "https://github.com/AUDENIQ/audeniq-b2b-sdk.git", tag = "v0.9.0" }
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

Version 0.2 adds API and DDEX media receiving and distributor staff management. A company may use both metadata protocols and both media directions under the same organization.

`push_file(&FilePush { external_id, protocol, kind, content_type }, path, idempotency_key)` hashes and streams a local file to the native signed upload URL, then requests native validation. The storage request never receives the API token or employee header. An interrupted upload is not automatically repeated: inspect the intake and its events, recover a fresh upload grant, or resume using the current row version. If completion returns UPLOAD_BUSY, retry completion instead of uploading again. READY requires the backend's native safety checks and exact original SHA-256; it does not mean release approval.

For Pull, call `receive_media` with `MediaIntake { direction: "PULL".into(), source_url: Some(public_https_url), .. }`. Provide the exact byte count and lowercase SHA-256. Poll `media_intake` or consume `media.status_changed`; expired authorization and source URLs pause receiving until an authorized `resume_media` call. Signed URLs must not be logged.

`register_employee`, `employee`, `update_employee`, `employee_events`, and `employee_access` manage company staff references and native membership invitations. `with_employee(employee_uuid)` adds optional company-asserted attribution. It shares the service token cache and does not impersonate an employee or grant approval rights. Linked users still accept native invitations themselves. See `/integration/receiving-guide` for complete HTTP flows, cursor semantics, and retry recovery.

Version 0.3 adds `ddex_profiles`, `validate_ddex_message`, `receive_ddex_message`, `ddex_message`, and `ddex_messages` for full offline XSD validation and immutable exchange receipts. `DdexMessage` carries an external reference, exact original XML and optional native release ID. RECEIVED / NOT_APPLIED confirms validated retention only; it does not apply MEAD changes, create rights, send DSP messages or post RDR revenue. RDR-N evidence additionally requires `settlement:read`. Read `/ddex/guide` before using these APIs.

Version 0.4 adds `preview_ddex_application`, `apply_ddex_application`, `ddex_application`, and `rdr_sales`. Send current native release row versions in `DdexApplication`, review the preview, then return its exact confirmation hash with an idempotency key. MEAD changes remain drafts requiring native review. RDR requires the additional opt-in `settlement:import` scope and `settlement:read`; source review, bank receipts and actual ledger posting are separate. Sales reports preserve combined territory sets without multiplying units by country. `MediaIntake::pull_https` accepts a customer-generated final signed HTTPS URL from S3/R2 or another object store; Push uses AUDENIQ's own configured store (R2 deployment example provided). Contracts are negotiated per customer; importing a report does not create a charge or change contract fees.

Version 0.5 adds catalog-transfer preview/queue/verification, per-integration
certification submission, artist profile and platform-page settings, public artist
and release page lifecycle, permanent URI changes, pre-release metadata and pitch
eligibility/revision. Use `PageUri.expected_slug`, profile/release `row_version`
and the pitch `updated_at` precondition to prevent overwriting concurrent edits.
Page deletion unpublishes while retaining URI ownership; explicit save restores.
Certification accepts native evidence and still requires independent AUDENIQ
review. It never enables live DSP delivery by itself.

## Headless workflows (0.6)

Use `preview_business_action` then explicit `execute_business_action`; reconcile RUNNING/UNCERTAIN through `business_action` before creating another intent. `release_compliance`, `record_partner_rights_check`, guardian consent and signing session methods preserve native verification and review. Signer tokens travel only in JSON bodies. The production identity-provider adapter is not yet implemented. Customer attestations never create native rights grants or bypass review.

## Business verification (0.7)

Use `BusinessVerificationSubmission` with `expected_version` and an external ID. `submit_business_verification`, `business_profile`, `business_verification` and `business_verification_history` keep customer submissions separate from staff approval. `download_business_evidence` accepts the immutable evidence digest, verifies downloaded bytes and enforces a 20 MiB bound. Before service activation, the organization OWNER uses the native organization onboarding APIs documented in `docs/B2B_BUSINESS_VERIFICATION.md`.

## Support attachments and change streams (0.8)

Use typed support ticket/message inputs with admitted DOCUMENT asset IDs and receipt-backed keys. `download_support_attachment` verifies the immutable SHA-256 before returning bytes. `ChangeFilters` works with both `changes` pages and `change_stream`. Persist an event ID only after processing its page, including empty checkpoint pages; reconnect explicitly with the same filters. Own ACL invalidations bypass filters. The stream parser bounds frames and validates cursor IDs. Tokens remain in Authorization headers.

## DDEX version selection (0.9)

`ddex_capabilities()` returns typed per-profile capabilities. ERN 3.8, 3.8.1,
3.8.2, 3.8.3, 4.0, 4.1, 4.1.1, 4.2, 4.3, 4.3.1 and 4.3.2 are separate
`DdexProfile` variants, alongside MEAD 1.1 and RDR-N 1.5.

Use `validate_ddex_message_for(DdexProfile::Ern432, xml)`,
`receive_ddex_message_for`, `validate_ern_for` or `queue_ern_for` to pin the
exact expected source profile. These methods send `expected_profile` and keep
XML bytes unchanged. Mismatches fail rather than selecting an older version.
Existing methods continue to auto-detect the exact root namespace.

Schema validation/retention, native release intake and DSP output are distinct
capabilities. Check `native_intake_message_types` and `outbound_generation`;
a valid PurgeReleaseMessage is evidence, not an automatic cancellation command.
Native intake still needs registered asset UUIDs and explicit artist mappings.

## License

AUDENIQ B2B SDK License — see [LICENSE.md](LICENSE.md). The source is
public for inspection. Use requires a valid AUDENIQ B2B partner agreement;
free or unrestricted use is not permitted.

## 0.10.0 development branch

The v0.9.0 pin above does not include these additions. Use the matching
0.10.0 source bundle as a path dependency. Requires the corresponding API update.

```rust,no_run
use audeniq_b2b_sdk::SandboxClient;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sandbox = SandboxClient::new(
        "https://api.audeniq.com/v1/apps/b2b",
        std::env::var("CLIENT_ID")?, std::env::var("CLIENT_SECRET")?,
    )?;
    let mut session = sandbox.create("delivery_failure").await?;
    while !session.complete {
        session = sandbox.advance(&session).await?;
        let event = sandbox.preview_event(session.id).await?;
        println!("{} {}", event.event_type, event.data.state);
    }
    sandbox.close(&session).await?;
    Ok(())
}
```

Use `scenarios()` and `fixtures()` for discovery. Recover with `sessions()` or
`session(id)` after a timeout or HTTP 409. Closing removes only the test session.
The wrapper exposes no live methods or outbound webhook dispatch. It sends
`Audeniq-Sandbox: true` after authentication. Credentials retain their original scopes.

On the live `Client`, use `preview_submission(id, &declarations)` to inspect
`blocking` and show the full application to the artist. A ready preview still
requires a confirmation token and explicit artist approval. Never log the token.
`release_statuses(&ids)` reads review, corrections and DSP
status for 1–50 releases with releases:read. Match each item's `outcome` against
`Outcome::Result(status)` or `Outcome::Error(code)`. `submit_releases(&entries)`
starts **real review** with releases:write and releases:submit. Supply distinct
keys, valid preview tokens and the exact declarations explicitly confirmed by
each artist. Inspect every receipt even on HTTP 200. Reconcile uncertain writes
before retrying with the same keys and unchanged input.
