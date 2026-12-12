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

#[tokio::test]
async fn file_push_streams_to_storage_without_forwarding_api_credentials() {
    use audeniq_b2b_sdk::FilePush;
    use axum::{body::Bytes, routing::put};
    use tokio::{io::AsyncWriteExt, sync::Mutex};
    use uuid::Uuid;
    #[derive(Clone)]
    struct Fixture {
        base: String,
        counts: Counts,
        bytes: Arc<Mutex<Vec<u8>>>,
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let counts = Counts::default();
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let fixture = Fixture {
        base: base.clone(),
        counts: counts.clone(),
        bytes: bytes.clone(),
    };
    async fn auth(State(f): State<Fixture>) -> Json<Value> {
        f.counts.tokens.fetch_add(1, Ordering::SeqCst);
        Json(json!({"access_token":"test-token","token_type":"Bearer","expires_in":3600}))
    }
    async fn queue(h: HeaderMap, Json(v): Json<Value>) -> Json<Value> {
        assert_eq!(h["authorization"], "Bearer test-token");
        assert_eq!(h["idempotency-key"], "file-push-receipt");
        assert_eq!(
            h["x-audeniq-employee-id"],
            "00000000-0000-0000-0000-000000000101"
        );
        assert_eq!(v["protocol"], "DDEX");
        assert_eq!(v["sha256"].as_str().unwrap().len(), 64);
        Json(json!({"id":"00000000-0000-0000-0000-000000000102","status":"PENDING"}))
    }
    async fn grant(State(f): State<Fixture>, h: HeaderMap) -> Json<Value> {
        assert_eq!(h["authorization"], "Bearer test-token");
        Json(
            json!({"asset_id":"00000000-0000-0000-0000-000000000103","upload_session_id":"00000000-0000-0000-0000-000000000104","expected_key":"quarantine/fixture","grant":{"method":"PUT","url":format!("{}/object",f.base),"headers":{"content-type":"audio/wav","content-length":"21","x-amz-meta-upload-nonce":"fixture-nonce"},"expires_at":"2030-01-01T00:00:00Z"}}),
        )
    }
    async fn receive(
        State(f): State<Fixture>,
        h: HeaderMap,
        body: Bytes,
    ) -> axum::http::StatusCode {
        assert!(!h.contains_key("authorization"));
        assert!(!h.contains_key("cookie"));
        assert!(!h.contains_key("x-audeniq-employee-id"));
        assert_eq!(h["x-amz-meta-upload-nonce"], "fixture-nonce");
        *f.bytes.lock().await = body.to_vec();
        axum::http::StatusCode::OK
    }
    async fn complete(State(f): State<Fixture>, h: HeaderMap) -> Json<Value> {
        assert_eq!(h["authorization"], "Bearer test-token");
        assert_eq!(*f.bytes.lock().await, b"native-audio-fixture!");
        f.counts.calls.fetch_add(1, Ordering::SeqCst);
        Json(json!({"status":"READY"}))
    }
    let app = Router::new()
        .route("/v1/apps/b2b/token", post(auth))
        .route("/v1/apps/b2b/media/intakes", post(queue))
        .route("/v1/apps/b2b/media/intakes/{id}/upload-grant", post(grant))
        .route("/v1/apps/b2b/media/intakes/{id}/complete", post(complete))
        .route("/object", put(receive))
        .with_state(fixture);
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("audeniq-sdk-file-{}-{stamp}", std::process::id()));
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .await
        .unwrap();
    file.write_all(b"native-audio-fixture!").await.unwrap();
    drop(file);
    let client = Client::new(&format!("{base}/v1/apps/b2b"), "client", "secret")
        .unwrap()
        .with_employee(Uuid::parse_str("00000000-0000-0000-0000-000000000101").unwrap());
    let result = client
        .push_file(
            &FilePush {
                external_id: "ERN-MSG-A1".into(),
                protocol: "DDEX".into(),
                kind: "AUDIO".into(),
                content_type: "audio/wav".into(),
            },
            &path,
            "file-push-receipt",
        )
        .await;
    tokio::fs::remove_file(&path).await.unwrap();
    server.abort();
    let result = result.unwrap();
    assert_eq!(result["status"], "READY");
    assert_eq!(counts.tokens.load(Ordering::SeqCst), 1);
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn lifecycle_sdk_preserves_uri_and_metadata_preconditions() {
    use audeniq_b2b_sdk::{IntegrationCertification, PageUri, PreReleaseSettings};
    use axum::http::{Method, Uri};
    async fn lifecycle(
        method: Method,
        uri: Uri,
        h: HeaderMap,
        body: axum::body::Bytes,
    ) -> Json<Value> {
        assert_eq!(h["authorization"], "Bearer test-token");
        let value: Value = if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).unwrap()
        };
        match (method.as_str(), uri.path()) {
            ("PUT", p) if p.ends_with("/smart-link/uri") => {
                assert_eq!(
                    value,
                    json!({"expected_slug":"stable-old","handle":"stable-new"})
                );
            }
            ("PUT", p) if p.ends_with("/pre-release") => {
                assert_eq!(value["row_version"], 7);
                assert_eq!(value["preorder_start"], "2027-03-01");
            }
            ("DELETE", p) if p.ends_with("/pre-release") => {
                assert_eq!(value, json!({"row_version":8}));
            }
            ("POST", p) if p.ends_with("/integration/certifications") => {
                assert_eq!(value["protocols"], json!(["API", "DDEX"]));
                assert_eq!(value["directions"], json!(["PUSH", "PULL"]));
            }
            _ => panic!("Unexpected SDK request: {method} {uri}"),
        }
        Json(json!({"id":"00000000-0000-4000-8000-000000000001","saved":true}))
    }
    let app = Router::new()
        .route("/v1/apps/b2b/token", post(token))
        .route("/v1/apps/b2b/{*rest}", axum::routing::any(lifecycle))
        .with_state(Counts::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1/apps/b2b", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let client = Client::new(&base, "client", "secret").unwrap();
    let release = uuid::Uuid::parse_str("00000000-0000-4000-8000-000000000002").unwrap();
    client
        .set_release_link_uri(
            release,
            &PageUri {
                expected_slug: "stable-old".into(),
                handle: "stable-new".into(),
            },
        )
        .await
        .unwrap();
    client
        .save_pre_release_settings(
            release,
            &PreReleaseSettings {
                row_version: 7,
                preorder_start: Some("2027-03-01".into()),
                preview_starts: Default::default(),
            },
        )
        .await
        .unwrap();
    client.clear_pre_release_settings(release, 8).await.unwrap();
    client
        .create_certification(&IntegrationCertification {
            external_id: "partner-v1".into(),
            protocols: vec!["API".into(), "DDEX".into()],
            directions: vec!["PUSH".into(), "PULL".into()],
        })
        .await
        .unwrap();
    task.abort();
}

#[tokio::test]
async fn headless_confirmation_and_signer_credentials_use_json_bodies() {
    async fn session(h: HeaderMap, Json(body): Json<Value>) -> Json<Value> {
        assert_eq!(h["authorization"], "Bearer test-token");
        assert_eq!(body, json!({"token":"private-session-token"}));
        Json(json!({"status":"PENDING"}))
    }
    async fn execute(Json(body): Json<Value>) -> Json<Value> {
        assert_eq!(
            body,
            json!({"confirmation_token":"immutable-intent-token","confirmed":true})
        );
        Json(json!({"status":"SUCCEEDED"}))
    }
    let app = Router::new()
        .route("/v1/apps/b2b/token", post(token))
        .route("/v1/apps/b2b/signing-sessions/view", post(session))
        .route("/v1/apps/b2b/actions", post(execute))
        .with_state(Counts::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1/apps/b2b", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let client = Client::new(&base, "client", "secret").unwrap();
    assert_eq!(
        client
            .signing_session("private-session-token")
            .await
            .unwrap()["status"],
        "PENDING"
    );
    assert_eq!(
        client
            .execute_business_action("immutable-intent-token")
            .await
            .unwrap()["status"],
        "SUCCEEDED"
    );
    task.abort();
}

#[tokio::test]
async fn business_submission_and_evidence_download_preserve_the_api_contract() {
    use audeniq_b2b_sdk::{BusinessEvidence, BusinessProfile, BusinessVerificationSubmission};
    use sha2::Digest;
    let submission = uuid::Uuid::from_u128(1);
    let asset = uuid::Uuid::from_u128(2);
    async fn submit(h: HeaderMap, Json(body): Json<Value>) -> Json<Value> {
        assert_eq!(h["authorization"], "Bearer test-token");
        assert_eq!(body["expected_version"], 0);
        assert_eq!(body["profile"]["country"], "KR");
        assert!(body.get("status").is_none());
        Json(json!({"status":"SUBMITTED","business_verified":false}))
    }
    async fn proof(h: HeaderMap) -> &'static str {
        assert_eq!(h["authorization"], "Bearer test-token");
        "%PDF-1.4 evidence"
    }
    let app = Router::new()
        .route("/v1/apps/b2b/token", post(token))
        .route("/v1/apps/b2b/company/business-verifications", post(submit))
        .route(
            "/v1/apps/b2b/company/business-verifications/{id}/evidence/{asset}",
            get(proof),
        )
        .with_state(Counts::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::new(
        &format!("http://{}/v1/apps/b2b", listener.local_addr().unwrap()),
        "client",
        "secret",
    )
    .unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let input = BusinessVerificationSubmission {
        external_id: "company-1".into(),
        expected_version: 0,
        profile: BusinessProfile {
            country: "KR".into(),
            entity_type: "CORPORATION".into(),
            legal_name: "Company".into(),
            registration_number: "1234567891".into(),
            corporation_number: Some("1101110000002".into()),
            representative_name: "Representative".into(),
            registered_address: "Registered address".into(),
        },
        evidence: vec![BusinessEvidence {
            role: "BUSINESS_REGISTRATION".into(),
            asset_id: asset,
        }],
    };
    assert_eq!(
        client.submit_business_verification(&input).await.unwrap()["status"],
        "SUBMITTED"
    );
    let sha = sha2::Sha256::digest(b"%PDF-1.4 evidence")
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    assert_eq!(
        client
            .download_business_evidence(submission, asset, &sha)
            .await
            .unwrap(),
        b"%PDF-1.4 evidence"
    );
    assert_eq!(
        client
            .download_business_evidence(submission, asset, &"0".repeat(64))
            .await
            .unwrap_err()
            .code,
        "SDK_EVIDENCE_DIGEST_MISMATCH"
    );
    task.abort();
}

#[tokio::test]
async fn support_attachments_and_filtered_changes_use_authenticated_contracts() {
    use audeniq_b2b_sdk::{ChangeFilters, SupportAttachmentInput, SupportTicketInput};
    async fn create(h: HeaderMap, Json(v): Json<Value>) -> Json<Value> {
        assert_eq!(h["authorization"], "Bearer test-token");
        assert_eq!(h["idempotency-key"], "support-file-request-1");
        assert_eq!(v["attachments"][0]["file_name"], "screenshot.pdf");
        Json(json!({"id":"receipt","message_id":"message"}))
    }
    async fn changes(
        h: HeaderMap,
        axum::extract::Query(q): axum::extract::Query<std::collections::BTreeMap<String, String>>,
    ) -> Json<Value> {
        assert_eq!(h["authorization"], "Bearer test-token");
        assert_eq!(q["resource_types"], "release,inquiry");
        assert_eq!(q["operations"], "update");
        assert_eq!(q["after"], "9");
        Json(json!({"items":[],"next_after":"10","has_more":false}))
    }
    let app = Router::new()
        .route("/v1/apps/b2b/token", post(token))
        .route("/v1/apps/b2b/support/tickets", post(create))
        .route("/v1/apps/b2b/sync/changes", get(changes))
        .with_state(Counts::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::new(
        &format!("http://{}/v1/apps/b2b", listener.local_addr().unwrap()),
        "client",
        "secret",
    )
    .unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let input = SupportTicketInput {
        category: "OTHER".into(),
        subject: "Support".into(),
        body: "Please inspect the evidence.".into(),
        release_id: None,
        external_id: None,
        attachments: vec![SupportAttachmentInput {
            asset_id: uuid::Uuid::from_u128(1),
            file_name: "screenshot.pdf".into(),
        }],
    };
    client
        .create_support_ticket(&input, "support-file-request-1")
        .await
        .unwrap();
    let filters = ChangeFilters {
        resource_types: vec!["release".into(), "inquiry".into()],
        operations: vec!["update".into()],
        ..Default::default()
    };
    assert_eq!(
        client.changes(&filters, Some("9"), None, 50).await.unwrap()["next_after"],
        "10"
    );
    task.abort();
}
#[tokio::test]
async fn sse_client_parses_comments_multiline_json_and_reconnection_ids() {
    use audeniq_b2b_sdk::ChangeFilters;
    async fn stream(
        h: HeaderMap,
        axum::extract::Query(q): axum::extract::Query<std::collections::BTreeMap<String, String>>,
    ) -> impl axum::response::IntoResponse {
        assert_eq!(h["authorization"], "Bearer test-token");
        assert_eq!(h["accept"], "text/event-stream");
        assert_eq!(q["after"], "9");
        assert!(!q.contains_key("access_token"));
        (
            [("content-type", "text/event-stream")],
            ": keep-alive\n\nid: 10\nevent: changes\ndata: {\"next_after\":\"10\",\ndata: \"items\":[]}\n\nevent: end\r\ndata: {\"reason\":\"lifetime\"}\r\n\r\n",
        )
    }
    let app = Router::new()
        .route("/v1/apps/b2b/token", post(token))
        .route("/v1/apps/b2b/sync/stream", get(stream))
        .with_state(Counts::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::new(
        &format!("http://{}/v1/apps/b2b", listener.local_addr().unwrap()),
        "client",
        "secret",
    )
    .unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let mut stream = client
        .change_stream(&ChangeFilters::default(), Some("9"), 50)
        .await
        .unwrap();
    let page = stream.next_event().await.unwrap().unwrap();
    assert_eq!(page.event, "changes");
    assert_eq!(page.id.as_deref(), Some("10"));
    assert_eq!(page.data["next_after"], "10");
    assert_eq!(stream.next_event().await.unwrap().unwrap().event, "end");
    assert!(stream.next_event().await.unwrap().is_none());
    assert_eq!(
        client
            .change_stream(&ChangeFilters::default(), Some("not-a-cursor"), 50)
            .await
            .err()
            .unwrap()
            .code,
        "SDK_CURSOR_INVALID"
    );
    task.abort();
}
#[tokio::test]
async fn sse_client_refuses_mismatched_cursors() {
    async fn stream() -> impl axum::response::IntoResponse {
        (
            [("content-type", "text/event-stream")],
            "id: 11\nevent: checkpoint\ndata: {\"next_after\":\"12\",\"items\":[]}\n\n",
        )
    }
    let app = Router::new()
        .route("/v1/apps/b2b/token", post(token))
        .route("/v1/apps/b2b/sync/stream", get(stream))
        .with_state(Counts::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::new(
        &format!("http://{}/v1/apps/b2b", listener.local_addr().unwrap()),
        "client",
        "secret",
    )
    .unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let mut stream = client
        .change_stream(&Default::default(), None, 50)
        .await
        .unwrap();
    assert_eq!(
        stream.next_event().await.unwrap_err().code,
        "SDK_STREAM_CURSOR_MISMATCH"
    );
    task.abort();
}

#[tokio::test]
async fn ddex_profiles_and_exact_version_pins_are_sent_without_xml_conversion() {
    use audeniq_b2b_sdk::{DdexMessage, DdexProfile, ErnIntake};
    async fn profiles() -> Json<Value> {
        Json(
            json!({"profiles":[{"profile":"ERN_432","namespace":"http://ddex.net/xml/ern/432","version":"4.3.2","validation":"FULL_OFFLINE_XSD","message_types":["NewReleaseMessage","PurgeReleaseMessage"],"native_release_intake":true,"outbound_generation":false,"latest_recommended_ern":true}],"recommended_ern_profile":"ERN_432","native_intake_message_types":["NewReleaseMessage"],"max_xml_bytes":8388608}),
        )
    }
    async fn pinned(h: HeaderMap, Json(body): Json<Value>) -> Json<Value> {
        assert_eq!(h["authorization"], "Bearer test-token");
        assert_eq!(body["expected_profile"], "ERN_432");
        assert_eq!(body["xml"], "<exact-original-xml/>");
        Json(json!({"id":"00000000-0000-0000-0000-000000000001","profile":"ERN_432"}))
    }
    let app = Router::new()
        .route("/v1/apps/b2b/token", post(token))
        .route("/v1/apps/b2b/ddex/profiles", get(profiles))
        .route("/v1/apps/b2b/ddex/messages/validate", post(pinned))
        .route("/v1/apps/b2b/ddex/messages", post(pinned))
        .route("/v1/apps/b2b/ddex/validate", post(pinned))
        .route("/v1/apps/b2b/ddex/intakes", post(pinned))
        .with_state(Counts::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::new(
        &format!("http://{}/v1/apps/b2b", listener.local_addr().unwrap()),
        "client",
        "secret",
    )
    .unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let capabilities = client.ddex_capabilities().await.unwrap();
    assert_eq!(capabilities.recommended_ern_profile, DdexProfile::Ern432);
    assert_eq!(capabilities.profiles[0].version, "4.3.2");
    assert!(!capabilities.profiles[0].outbound_generation);
    client
        .validate_ddex_message_for(DdexProfile::Ern432, "<exact-original-xml/>")
        .await
        .unwrap();
    let message = DdexMessage {
        external_id: "example".into(),
        xml: "<exact-original-xml/>".into(),
        release_id: None,
    };
    client
        .receive_ddex_message_for(DdexProfile::Ern432, &message, "version-pin-archive")
        .await
        .unwrap();
    let intake = ErnIntake {
        xml: message.xml,
        assets: Default::default(),
        artists: Default::default(),
        label_id: None,
    };
    client
        .validate_ern_for(DdexProfile::Ern432, &intake)
        .await
        .unwrap();
    client
        .queue_ern_for(DdexProfile::Ern432, &intake, "version-pin-intake")
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_string(&DdexProfile::Ern382).unwrap(),
        "\"ERN_382\""
    );
    task.abort();
}

#[tokio::test]
async fn sandbox_is_marked_and_uses_the_returned_version() {
    let id = uuid::Uuid::nil();
    let snapshot = json!({"id":id,"scenario":"takedown","state":"DRAFT","row_version":3,"next_action":"submit","complete":false,"event_type":"sandbox.release.status_changed","expires_at":"2027-01-01T00:00:00Z","fixtures":{},"sandbox":true,"livemode":false});
    let initial = snapshot.clone();
    let app = Router::new()
        .route("/v1/apps/b2b/token", post(token))
        .route(
            "/v1/apps/b2b/sandbox/sessions",
            get(move |h: HeaderMap| async move {
                assert_eq!(h["audeniq-sandbox"], "true");
                Json(json!({"sandbox":true,"livemode":false,"remaining":19,"items":[initial]}))
            }),
        )
        .route(
            "/v1/apps/b2b/sandbox/sessions/{id}/advance",
            post(move |h: HeaderMap, Json(body): Json<Value>| async move {
                assert_eq!(h["audeniq-sandbox"], "true");
                assert_eq!(body, json!({"row_version":3,"action":"submit"}));
                let mut next = snapshot;
                next["row_version"] = json!(4);
                Json(next)
            }),
        )
        .route(
            "/v1/apps/b2b/sandbox/sessions/{id}/close",
            post(move |h: HeaderMap, Json(body): Json<Value>| async move {
                assert_eq!(h["audeniq-sandbox"], "true");
                assert_eq!(body, json!({"row_version":4}));
                Json(json!({"sandbox":true,"livemode":false,"id":id,"closed":true}))
            }),
        )
        .route(
            "/v1/apps/b2b/sandbox/fixtures",
            get(|| async { Json(json!({"sandbox":true,"livemode":true})) }),
        )
        .with_state(Counts::default());
    let (client, task) = partner_mock(app).await;
    let sandbox = client.sandbox();
    let sessions = sandbox.sessions().await.unwrap();
    assert_eq!(sessions.remaining, 19);
    let next = sandbox.advance(&sessions.items[0]).await.unwrap();
    sandbox.close(&next).await.unwrap();
    assert_eq!(
        sandbox.fixtures().await.unwrap_err().code,
        "SDK_RESPONSE_INVALID"
    );
    task.abort();
}

async fn partner_mock(app: Router) -> (Client, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1/apps/b2b", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (Client::new(&base, "client", "secret").unwrap(), task)
}

#[tokio::test]
async fn live_batches_validate_before_sending_and_keep_per_item_errors() {
    use audeniq_b2b_sdk::{Declarations, Outcome, Submission};
    let id = uuid::Uuid::nil();
    let other = uuid::Uuid::from_u128(1);
    let counts = Counts::default();
    let app=Router::new()
        .route("/v1/apps/b2b/token",post(token))
        .route("/v1/apps/b2b/bulk/releases/status",post(move |h:HeaderMap,Json(body):Json<Value>|async move {
            assert!(!h.contains_key("audeniq-sandbox"));
            assert_eq!(body,json!({"release_ids":[id,other]}));
            Json(json!({"items":[{"release_id":id,"result":{"title":"Test","status":"DRAFT","corrections_required":[],"delivery_status_by_dsp":{},"live_status_by_dsp":{}}},{"release_id":other,"error":"NOT_FOUND"}]}))
        }))
        .route("/v1/apps/b2b/bulk/submit",post(move |Json(body):Json<Value>|async move {
            let item=&body["items"][0];
            assert_eq!(item["data"]["artist_confirmed"],true);
            assert_eq!(item["data"]["declarations"]["is_cover"],true);
            Json(json!({"items":[{"key":item["key"],"error":"CONFIRMATION_INVALID"}]}))
        }))
        .with_state(counts.clone());
    let (client, task) = partner_mock(app).await;
    let mut entries = [Submission {
        key: "partner-0001".into(),
        release_id: id,
        confirmation_token: "a".repeat(20),
        artist_confirmed: false,
        declarations: Declarations {
            rights_confirmed: true,
            adult_confirmed: true,
            is_cover: true,
            is_remix: false,
            contains_samples: false,
            ai_involved: false,
            explicit_content: false,
        },
    }];
    assert_eq!(
        client.submit_releases(&entries).await.unwrap_err().code,
        "SDK_CONFIRMATION_REQUIRED"
    );
    assert!(client.release_statuses(&[id; 51]).await.is_err());
    assert_eq!(counts.tokens.load(Ordering::SeqCst), 0);
    let items = client.release_statuses(&[id, other]).await.unwrap();
    assert!(matches!(&items[0].outcome,Outcome::Result(r) if r.status=="DRAFT"));
    assert!(matches!(&items[1].outcome,Outcome::Error(code) if code=="NOT_FOUND"));
    entries[0].artist_confirmed = true;
    let results = client.submit_releases(&entries).await.unwrap();
    assert!(matches!(&results[0].outcome,Outcome::Error(code) if code=="CONFIRMATION_INVALID"));
    task.abort();
}

#[tokio::test]
async fn preview_encodes_declarations_without_assuming_a_token() {
    use audeniq_b2b_sdk::Declarations;
    let app=Router::new()
        .route("/v1/apps/b2b/token",post(token))
        .route("/v1/apps/b2b/releases/{id}/submission/preview",get(|axum::extract::Query(q):axum::extract::Query<std::collections::HashMap<String,String>>|async move {
            let declarations:Value=serde_json::from_str(&q["declarations"]).unwrap();
            assert_eq!(declarations["contains_samples"],true);
            Json(json!({"ready_to_submit":false,"blocking":[{"code":"RIGHTS"}],"title":"Example"}))
        }))
        .with_state(Counts::default());
    let (client, task) = partner_mock(app).await;
    let preview = client
        .preview_submission(
            uuid::Uuid::nil(),
            &Declarations {
                rights_confirmed: false,
                adult_confirmed: true,
                is_cover: false,
                is_remix: false,
                contains_samples: true,
                ai_involved: false,
                explicit_content: false,
            },
        )
        .await
        .unwrap();
    assert!(!preview.ready_to_submit);
    assert!(preview.confirmation_token.is_none());
    assert_eq!(preview.application["title"], "Example");
    task.abort();
}
