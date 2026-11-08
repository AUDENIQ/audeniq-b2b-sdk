use audeniq_b2b_sdk::{Client, verify_webhook};
use axum::{
    Json, Router,
    extract::State,
    http::HeaderMap,
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
#[derive(Clone, Default)]
struct Counts {
    tokens: Arc<AtomicUsize>,
    calls: Arc<AtomicUsize>,
}
async fn token(State(c): State<Counts>) -> Json<Value> {
    c.tokens.fetch_add(1, Ordering::SeqCst);
    Json(json!({"access_token":"test-token","token_type":"Bearer","expires_in":3600}))
}
async fn resource(State(c): State<Counts>, h: HeaderMap) -> Json<Value> {
    assert_eq!(h["authorization"], "Bearer test-token");
    c.calls.fetch_add(1, Ordering::SeqCst);
    Json(json!({"items":[{"amount":"1234567890.01"}],"next_after":"cursor-opaque"}))
}
async fn server() -> (Client, Counts, tokio::task::JoinHandle<()>) {
    let c = Counts::default();
    let app = Router::new()
        .route("/v1/apps/b2b/token", post(token))
        .route("/v1/apps/b2b/rows", get(resource))
        .with_state(c.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1/apps/b2b", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (Client::new(&base, "client", "secret").unwrap(), c, task)
}
#[tokio::test]
async fn parallel_calls_reuse_one_token_and_preserve_money_and_cursor() {
    let (client, c, task) = server().await;
    let (a, b) = tokio::join!(
        client.page::<Value>("/rows", None, 10),
        client.page::<Value>("/rows", None, 10)
    );
    for page in [a.unwrap(), b.unwrap()] {
        assert_eq!(page.items[0]["amount"], "1234567890.01");
        assert_eq!(page.next_after.as_deref(), Some("cursor-opaque"));
    }
    assert_eq!(c.tokens.load(Ordering::SeqCst), 1);
    assert_eq!(c.calls.load(Ordering::SeqCst), 2);
    task.abort();
}
#[tokio::test]
async fn url_escape_is_rejected_before_credentials_can_be_sent() {
    let (client, c, task) = server().await;
    for path in [
        "https://evil.example/",
        "//evil.example/",
        "/../../private",
        "/../token",
    ] {
        assert!(
            client
                .request::<Value>(reqwest::Method::GET, path, None, None)
                .await
                .is_err(),
            "{path}"
        );
    }
    assert_eq!(c.tokens.load(Ordering::SeqCst), 0);
    task.abort();
}
#[test]
fn insecure_remote_and_credential_urls_are_rejected() {
    for url in [
        "http://api.example/v1/apps/b2b",
        "https://user:secret@api.example/v1/apps/b2b",
        "https://api.example/v1/apps/b2b?key=x",
        "https://api.example/other",
    ] {
        assert!(Client::new(url, "client", "secret").is_err());
    }
}
#[test]
fn webhook_signature_requires_exact_bytes_and_fresh_timestamp() {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
    let raw = br#"{"id":"event-1"}"#;
    let mut mac = Hmac::<Sha256>::new_from_slice(b"hook-secret").unwrap();
    mac.update(b"1000.");
    mac.update(raw);
    let signature = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect::<String>();
    assert!(verify_webhook("hook-secret", raw, "1000", &signature, 1001));
    assert!(!verify_webhook(
        "hook-secret",
        b"{}",
        "1000",
        &signature,
        1001
    ));
    assert!(!verify_webhook(
        "hook-secret",
        raw,
        "1000",
        &signature,
        1301
    ));
    assert!(!verify_webhook("wrong", raw, "1000", &signature, 1001));
}

#[tokio::test]
async fn generic_writes_are_not_replayed_on_retryable_errors() {
    async fn unavailable(State(c): State<Counts>) -> (axum::http::StatusCode, Json<Value>) {
        c.calls.fetch_add(1, Ordering::SeqCst);
        (
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":{"code":"BUSY"}})),
        )
    }
    let counts = Counts::default();
    let app = Router::new()
        .route("/v1/apps/b2b/token", post(token))
        .route("/v1/apps/b2b/writes", post(unavailable))
        .with_state(counts.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1/apps/b2b", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let client = Client::new(&base, "client", "secret").unwrap();
    let err = client
        .request::<Value>(
            reqwest::Method::POST,
            "/writes",
            Some(&json!({"amount":"1.00"})),
            Some("write-key-123"),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, "BUSY");
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
    task.abort();
}
#[tokio::test]
async fn expired_get_token_is_refreshed_once() {
    async fn expired(State(c): State<Counts>) -> (axum::http::StatusCode, Json<Value>) {
        let n = c.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            (
                axum::http::StatusCode::UNAUTHORIZED,
                Json(json!({"error":{"code":"EXPIRED"}})),
            )
        } else {
            (axum::http::StatusCode::OK, Json(json!({"ok":true})))
        }
    }
    let counts = Counts::default();
    let app = Router::new()
        .route("/v1/apps/b2b/token", post(token))
        .route("/v1/apps/b2b/expired", get(expired))
        .with_state(counts.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1/apps/b2b", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let client = Client::new(&base, "client", "secret").unwrap();
    let result: Value = client
        .request(reqwest::Method::GET, "/expired", None, None)
        .await
        .unwrap();
    assert_eq!(result["ok"], true);
    assert_eq!(counts.tokens.load(Ordering::SeqCst), 2);
    assert_eq!(counts.calls.load(Ordering::SeqCst), 2);
    task.abort();
}
