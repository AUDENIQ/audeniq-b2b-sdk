//! Server-side AUDENIQ B2B SDK. Credentials and tokens never belong in a
//! browser. Writes retry automatically only through explicitly receipt-backed
//! methods. Monetary values remain exact strings. See examples/fromband.rs.
pub mod models;
mod partner;
pub use models::*;
pub use partner::*;
use reqwest::{Client as Http, Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    fmt,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
use url::Url;
use uuid::Uuid;
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
    employee: Option<Uuid>,
    sandbox_only: bool,
}
struct Inner {
    http: Http,
    stream_http: Http,
    base: Url,
    client_id: String,
    client_secret: String,
    token: Mutex<Option<Token>>,
}
struct Token {
    value: String,
    until: Instant,
}
#[derive(Debug)]
pub struct Error {
    pub status: Option<u16>,
    pub code: String,
    pub message: String,
    pub request_id: Option<String>,
    pub details: Value,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for Error {}
impl Error {
    fn local(code: &str, message: &str) -> Self {
        Self {
            status: None,
            code: code.into(),
            message: message.into(),
            request_id: None,
            details: Value::Null,
        }
    }
}
type Result<T> = std::result::Result<T, Error>;
impl Client {
    pub async fn create_support_ticket(
        &self,
        input: &SupportTicketInput,
        key: &str,
    ) -> Result<Value> {
        self.post("/support/tickets", json!(input), Some(key)).await
    }
    pub async fn reply_support_ticket(
        &self,
        id: Uuid,
        input: &SupportMessageInput,
        key: &str,
    ) -> Result<Value> {
        self.post(
            &format!("/support/tickets/{id}/messages"),
            json!(input),
            Some(key),
        )
        .await
    }
    pub async fn reopen_support_ticket(
        &self,
        id: Uuid,
        input: &SupportMessageInput,
        key: &str,
    ) -> Result<Value> {
        self.post(
            &format!("/support/tickets/{id}/reopen"),
            json!(input),
            Some(key),
        )
        .await
    }
    pub async fn support_messages(
        &self,
        id: Uuid,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Value> {
        let mut url = self.url(&format!("/support/tickets/{id}/messages"))?;
        if !(1..=100).contains(&limit) {
            return Err(Error::local("SDK_PAGE_INVALID", "Use limit 1-100"));
        }
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("limit", &limit.to_string());
            if let Some(after) = after {
                q.append_pair("after", after);
            }
        }
        self.get(&url.as_str()[self.inner.base.as_str().len()..])
            .await
    }
    pub async fn download_support_attachment(
        &self,
        ticket: Uuid,
        message: Uuid,
        asset: Uuid,
        sha256: &str,
    ) -> Result<Vec<u8>> {
        self.download_document(
            &format!("/support/tickets/{ticket}/messages/{message}/attachments/{asset}"),
            sha256,
        )
        .await
    }
    fn changes_url(
        &self,
        path: &str,
        filters: &ChangeFilters,
        after: Option<&str>,
        until: Option<&str>,
        limit: u16,
    ) -> Result<Url> {
        if !(1..=500).contains(&limit) {
            return Err(Error::local("SDK_PAGE_INVALID", "Use limit 1-500"));
        }
        for cursor in [after, until].into_iter().flatten() {
            if cursor.is_empty()
                || cursor.len() > 19
                || !cursor.bytes().all(|b| b.is_ascii_digit())
                || cursor.parse::<i64>().is_err()
            {
                return Err(Error::local(
                    "SDK_CURSOR_INVALID",
                    "Use a nonnegative decimal-string cursor",
                ));
            }
        }
        let mut url = self.url(path)?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("limit", &limit.to_string());
            if let Some(after) = after {
                q.append_pair("after", after);
            }
            if let Some(until) = until {
                q.append_pair("until", until);
            }
            if !filters.resource_types.is_empty() {
                q.append_pair("resource_types", &filters.resource_types.join(","));
            }
            if !filters.operations.is_empty() {
                q.append_pair("operations", &filters.operations.join(","));
            }
            if let Some(id) = filters.release_id {
                q.append_pair("release_id", &id.to_string());
            }
            if let Some(id) = filters.artist_id {
                q.append_pair("artist_id", &id.to_string());
            }
        }
        Ok(url)
    }
    pub async fn changes(
        &self,
        filters: &ChangeFilters,
        after: Option<&str>,
        until: Option<&str>,
        limit: u16,
    ) -> Result<Value> {
        let url = self.changes_url("/sync/changes", filters, after, until, limit)?;
        self.get(&url.as_str()[self.inner.base.as_str().len()..])
            .await
    }
    /// Reconnection is explicit: persist processed event IDs, retain the same
    /// filters and pass the checkpoint back as after. Tokens never enter URLs.
    pub async fn change_stream(
        &self,
        filters: &ChangeFilters,
        after: Option<&str>,
        limit: u16,
    ) -> Result<ChangeStream> {
        let url = self.changes_url("/sync/stream", filters, after, None, limit)?;
        let mut request = self
            .inner
            .stream_http
            .get(url)
            .bearer_auth(self.token().await?)
            .header("accept", "text/event-stream");
        if let Some(employee) = self.employee {
            request = request.header("x-audeniq-employee-id", employee.to_string());
        }
        let response = request
            .send()
            .await
            .map_err(|_| Error::local("SDK_STREAM_TRANSPORT", "Stream connection unavailable"))?;
        if !response.status().is_success() {
            return Err(Error {
                status: Some(response.status().as_u16()),
                ..Error::local("SDK_STREAM_REJECTED", "Stream access refused")
            });
        }
        if !response
            .headers()
            .get("content-type")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|m| m.starts_with("text/event-stream"))
        {
            return Err(Error::local(
                "SDK_STREAM_INVALID",
                "Expected an event stream",
            ));
        }
        Ok(ChangeStream {
            response,
            buffer: Vec::new(),
        })
    }
    pub async fn business_profile(&self) -> Result<Value> {
        self.get("/company/business-profile").await
    }
    pub async fn submit_business_verification(
        &self,
        input: &BusinessVerificationSubmission,
    ) -> Result<Value> {
        self.post("/company/business-verifications", json!(input), None)
            .await
    }
    pub async fn business_verification(&self, id: Uuid) -> Result<Value> {
        self.get(&format!("/company/business-verifications/{id}"))
            .await
    }
    pub async fn business_verification_history(
        &self,
        after_version: i64,
        limit: u16,
    ) -> Result<Value> {
        if after_version < 0 || !(1..=100).contains(&limit) {
            return Err(Error::local(
                "SDK_PAGE_INVALID",
                "Use a nonnegative version and limit 1-100",
            ));
        }
        self.get(&format!(
            "/company/business-verifications?after_version={after_version}&limit={limit}"
        ))
        .await
    }
    /// Private authenticated download, bounded to 20 MiB and checked against
    /// the immutable submission's evidence SHA-256. Does not write a local file.
    pub async fn download_business_evidence(
        &self,
        id: Uuid,
        asset: Uuid,
        expected_sha256: &str,
    ) -> Result<Vec<u8>> {
        self.download_document(
            &format!("/company/business-verifications/{id}/evidence/{asset}"),
            expected_sha256,
        )
        .await
    }
    async fn download_document(&self, path: &str, expected_sha256: &str) -> Result<Vec<u8>> {
        use sha2::Digest;
        if expected_sha256.len() != 64
            || !expected_sha256
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            return Err(Error::local(
                "SDK_DIGEST_INVALID",
                "Use the evidence SHA-256 from the submission",
            ));
        }
        let mut request = self
            .inner
            .http
            .get(self.url(path)?)
            .bearer_auth(self.token().await?);
        if let Some(employee) = self.employee {
            request = request.header("x-audeniq-employee-id", employee.to_string());
        }
        let mut response = request
            .send()
            .await
            .map_err(|_| Error::local("SDK_EVIDENCE_TRANSPORT", "Evidence download unavailable"))?;
        if !response.status().is_success() {
            return Err(Error {
                status: Some(response.status().as_u16()),
                ..Error::local("SDK_EVIDENCE_REJECTED", "Evidence access refused")
            });
        }
        let max = 20 * 1024 * 1024;
        if response.content_length().is_some_and(|n| n > max as u64) {
            return Err(Error::local(
                "SDK_EVIDENCE_TOO_LARGE",
                "Document exceeds 20 MiB",
            ));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| Error::local("SDK_EVIDENCE_TRANSPORT", "Evidence download incomplete"))?
        {
            if bytes.len() + chunk.len() > max {
                return Err(Error::local(
                    "SDK_EVIDENCE_TOO_LARGE",
                    "Document exceeds 20 MiB",
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        let digest = sha2::Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if digest != expected_sha256 {
            return Err(Error::local(
                "SDK_EVIDENCE_DIGEST_MISMATCH",
                "Document bytes differ from the submission",
            ));
        }
        Ok(bytes)
    }
    /// Immutable preview; no native effect until explicit execute_business_action.
    pub async fn preview_business_action(
        &self,
        action: &str,
        parameters: Value,
    ) -> Result<BusinessActionPreview> {
        self.post(
            "/actions/preview",
            json!({"action":action,"parameters":parameters}),
            None,
        )
        .await
    }
    /// Never auto-retries. On an uncertain transport outcome read the preview ID first.
    pub async fn execute_business_action(&self, confirmation_token: &str) -> Result<Value> {
        self.post(
            "/actions",
            json!({"confirmation_token":confirmation_token,"confirmed":true}),
            None,
        )
        .await
    }
    pub async fn business_action(&self, id: Uuid) -> Result<Value> {
        self.get(&format!("/actions/{id}")).await
    }
    pub async fn cancel_business_action(&self, id: Uuid) -> Result<Value> {
        self.post(&format!("/actions/{id}/cancel"), json!({}), None)
            .await
    }
    pub async fn release_compliance(&self, release: Uuid) -> Result<Value> {
        self.get(&format!("/releases/{release}/compliance")).await
    }
    pub async fn record_partner_rights_check(
        &self,
        release: Uuid,
        input: &PartnerRightsCheck,
    ) -> Result<Value> {
        self.post(
            &format!("/releases/{release}/partner-rights-checks"),
            json!(input),
            None,
        )
        .await
    }
    pub async fn revoke_partner_rights_check(
        &self,
        release: Uuid,
        check: Uuid,
        reason: &str,
    ) -> Result<Value> {
        self.post(
            &format!("/releases/{release}/partner-rights-checks/{check}/revoke"),
            json!({"reason":reason}),
            None,
        )
        .await
    }
    pub async fn guardian_consent(&self, release: Uuid) -> Result<Value> {
        self.get(&format!("/releases/{release}/guardian-consent"))
            .await
    }
    pub async fn request_guardian_consent(
        &self,
        release: Uuid,
        input: &GuardianConsentRequest,
    ) -> Result<Value> {
        self.post(
            &format!("/releases/{release}/guardian-consent"),
            json!(input),
            None,
        )
        .await
    }
    /// Token travels in the request body, never a request URL.
    pub async fn signing_session(&self, token: &str) -> Result<Value> {
        self.post("/signing-sessions/view", json!({"token":token}), None)
            .await
    }
    pub async fn verify_signer_identity(&self, token: &str, transaction_id: &str) -> Result<Value> {
        self.post(
            "/signing-sessions/identity",
            json!({"token":token,"input":{"transaction_id":transaction_id}}),
            None,
        )
        .await
    }
    pub async fn sign_verified_session(&self, token: &str, input: &Value) -> Result<Value> {
        self.post(
            "/signing-sessions/sign",
            json!({"token":token,"input":input}),
            None,
        )
        .await
    }
    pub async fn decline_signing_session(&self, token: &str, reason: &str) -> Result<Value> {
        self.post(
            "/signing-sessions/decline",
            json!({"token":token,"input":{"reason":reason}}),
            None,
        )
        .await
    }
    pub async fn create_signing_request(&self, input: &Value) -> Result<Value> {
        self.post("/signing-requests", input.clone(), None).await
    }
    pub async fn reissue_signing_request(&self, id: Uuid, channel: &str) -> Result<Value> {
        self.post(
            &format!("/signing-requests/{id}/reissue"),
            json!({"channel":channel}),
            None,
        )
        .await
    }
    pub async fn cancel_signing_request(&self, id: Uuid) -> Result<Value> {
        self.post(&format!("/signing-requests/{id}/cancel"), json!({}), None)
            .await
    }
    pub async fn document(&self, id: Uuid) -> Result<Value> {
        self.get(&format!("/documents/{id}")).await
    }
    pub async fn create_document(&self, input: &Value) -> Result<Value> {
        self.post("/documents", input.clone(), None).await
    }
    pub async fn check_document(&self, id: Uuid) -> Result<Value> {
        self.post(&format!("/documents/{id}/check"), json!({}), None)
            .await
    }
    pub async fn sign_document(&self, id: Uuid, input: &Value) -> Result<Value> {
        self.post(&format!("/documents/{id}/sign"), input.clone(), None)
            .await
    }
    pub async fn attach_document_proof(&self, id: Uuid, input: &Value) -> Result<Value> {
        self.post(&format!("/documents/{id}/proof"), input.clone(), None)
            .await
    }
    pub async fn withdraw_document_proof(&self, id: Uuid) -> Result<Value> {
        self.request(
            Method::DELETE,
            &format!("/documents/{id}/proof"),
            None,
            None,
        )
        .await
    }
    pub async fn release_application(&self, release: Uuid) -> Result<Value> {
        self.get(&format!("/releases/{release}/application")).await
    }
    pub async fn save_release_application(&self, release: Uuid, input: &Value) -> Result<Value> {
        self.put(&format!("/releases/{release}/application"), input.clone())
            .await
    }
    pub async fn asset(&self, id: Uuid) -> Result<Value> {
        self.get(&format!("/assets/{id}")).await
    }
    pub async fn cancel_upload(&self, id: Uuid) -> Result<Value> {
        self.post(&format!("/uploads/{id}/cancel"), json!({}), None)
            .await
    }
    pub async fn release_automation(&self, release: Uuid) -> Result<Value> {
        self.get(&format!("/releases/{release}/automation")).await
    }
    /// HTTPS is required except for loopback HTTP used by local integration tests.
    pub fn new(
        base_url: &str,
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
    ) -> Result<Self> {
        let mut base =
            Url::parse(base_url).map_err(|_| Error::local("SDK_URL_INVALID", "Invalid API URL"))?;
        let local = matches!(base.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if (base.scheme() != "https" && !(base.scheme() == "http" && local))
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || base.path().trim_end_matches('/') != "/v1/apps/b2b"
        {
            return Err(Error::local(
                "SDK_URL_INVALID",
                "Use the HTTPS /v1/apps/b2b base URL",
            ));
        }
        base.set_path("/v1/apps/b2b");
        let http = Http::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(40))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| Error::local("SDK_HTTP_INIT", "HTTP client unavailable"))?;
        let stream_http = Http::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(45))
            .build()
            .map_err(|_| Error::local("SDK_HTTP_INIT", "HTTP stream client unavailable"))?;
        Ok(Self {
            employee: None,
            sandbox_only: false,
            inner: Arc::new(Inner {
                http,
                stream_http,
                base,
                client_id: client_id.into(),
                client_secret: client_secret.into(),
                token: Mutex::new(None),
            }),
        })
    }
    /// Customer-asserted audit attribution. Authentication, approvals and
    /// resource ACLs continue to use the actual service/user principal.
    pub fn with_employee(&self, id: Uuid) -> Self {
        Self {
            inner: self.inner.clone(),
            employee: Some(id),
            sandbox_only: self.sandbox_only,
        }
    }
    fn url(&self, path: &str) -> Result<Url> {
        if !path.starts_with('/')
            || path.starts_with("//")
            || path.len() > 8000
            || path.chars().any(char::is_control)
        {
            return Err(Error::local("SDK_PATH_INVALID", "Use a relative API path"));
        }
        let url = Url::parse(&format!("{}{path}", self.inner.base))
            .map_err(|_| Error::local("SDK_PATH_INVALID", "Invalid API path"))?;
        if url.origin() != self.inner.base.origin()
            || !url.path().starts_with("/v1/apps/b2b/")
            || url.fragment().is_some()
        {
            return Err(Error::local(
                "SDK_PATH_INVALID",
                "API path escaped the configured base",
            ));
        }
        Ok(url)
    }
    async fn token(&self) -> Result<String> {
        let mut cached = self.inner.token.lock().await;
        if let Some(token) = cached.as_ref().filter(|t| Instant::now() < t.until) {
            return Ok(token.value.clone());
        }
        let body = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", "client_credentials")
            .append_pair("client_id", &self.inner.client_id)
            .append_pair("client_secret", &self.inner.client_secret)
            .finish();
        let response = self
            .inner
            .http
            .post(self.url("/token")?)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|_| Error::local("SDK_TOKEN_TRANSPORT", "Token endpoint unavailable"))?;
        if !response.status().is_success() {
            return Err(Error {
                status: Some(response.status().as_u16()),
                ..Error::local("SDK_TOKEN_REJECTED", "OAuth client authentication failed")
            });
        }
        #[derive(serde::Deserialize)]
        struct Reply {
            access_token: String,
            expires_in: u64,
            token_type: String,
        }
        let reply: Reply = response
            .json()
            .await
            .map_err(|_| Error::local("SDK_TOKEN_INVALID", "Invalid OAuth token response"))?;
        if !reply.token_type.eq_ignore_ascii_case("bearer") || reply.access_token.is_empty() {
            return Err(Error::local(
                "SDK_TOKEN_INVALID",
                "Invalid OAuth token type",
            ));
        }
        let value = reply.access_token;
        *cached = Some(Token {
            value: value.clone(),
            until: Instant::now()
                + Duration::from_secs(reply.expires_in.min(86400).saturating_sub(10)),
        });
        Ok(value)
    }
    /// Generic calls never replay a write automatically. Prefer typed receipt-backed methods.
    pub async fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        key: Option<&str>,
    ) -> Result<T> {
        self.send(method, path, body, key, false).await
    }
    async fn send<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        key: Option<&str>,
        receipt: bool,
    ) -> Result<T> {
        let url = self.url(path)?;
        if self.sandbox_only
            && (!url.path().starts_with("/v1/apps/b2b/sandbox/")
                || url.path().contains("/webhooks/"))
        {
            return Err(Error::local("SDK_SANDBOX_ONLY", "Simulator routes only"));
        }
        if key.is_some_and(|k| !(8..=120).contains(&k.len()) || k.chars().any(char::is_control)) {
            return Err(Error::local(
                "SDK_KEY_INVALID",
                "Idempotency key must contain 8–120 characters",
            ));
        }
        let mut refresh = false;
        let mut retries = 0;
        loop {
            let token = self.token().await?;
            let mut request = self
                .inner
                .http
                .request(method.clone(), url.clone())
                .bearer_auth(&token);
            if self.sandbox_only {
                request = request.header("audeniq-sandbox", "true");
            }
            if let Some(body) = body {
                request = request.json(body);
            }
            if let Some(employee) = self.employee {
                request = request.header("x-audeniq-employee-id", employee.to_string());
            }
            if let Some(key) = key {
                request = request.header("idempotency-key", key);
            }
            let response = request.send().await.map_err(|_| {
                Error::local(
                    "SDK_TRANSPORT",
                    "API transport failed; reconcile uncertain writes before retrying",
                )
            })?;
            if method == Method::GET && response.status() == StatusCode::UNAUTHORIZED && !refresh {
                let mut cached = self.inner.token.lock().await;
                if cached.as_ref().is_some_and(|t| t.value == token) {
                    *cached = None;
                }
                refresh = true;
                continue;
            }
            let retry = (method == Method::GET || receipt && key.is_some())
                && matches!(response.status().as_u16(), 429 | 502 | 503 | 504)
                && retries < 2;
            if retry {
                let delay = response
                    .headers()
                    .get("retry-after")
                    .and_then(|h| h.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(1 << retries);
                if delay <= 60 {
                    retries += 1;
                    tokio::time::sleep(Duration::from_secs(delay)).await;
                    continue;
                }
            }
            let status = response.status();
            let request_id = response
                .headers()
                .get("x-request-id")
                .or_else(|| response.headers().get("x-audeniq-request-id"))
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let value: Value = response.json().await.map_err(|_| Error {
                status: Some(status.as_u16()),
                request_id: request_id.clone(),
                ..Error::local("SDK_RESPONSE_INVALID", "API response is not JSON")
            })?;
            if !status.is_success() {
                let e = &value["error"];
                return Err(Error {
                    status: Some(status.as_u16()),
                    code: e["code"].as_str().unwrap_or("HTTP_ERROR").into(),
                    message: e["message"].as_str().unwrap_or("API request failed").into(),
                    request_id,
                    details: e.get("details").cloned().unwrap_or(Value::Null),
                });
            }
            if self.sandbox_only && (value["sandbox"] != true || value["livemode"] != false) {
                return Err(Error::local(
                    "SDK_RESPONSE_INVALID",
                    "Missing simulator response markers",
                ));
            }
            return serde_json::from_value(value).map_err(|_| Error {
                status: Some(status.as_u16()),
                request_id,
                ..Error::local(
                    "SDK_RESPONSE_INVALID",
                    "Response does not match the API contract",
                )
            });
        }
    }
    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.request(Method::GET, path, None, None).await
    }
    async fn put<T: DeserializeOwned>(&self, path: &str, body: Value) -> Result<T> {
        self.request(Method::PUT, path, Some(&body), None).await
    }
    async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: Value,
        key: Option<&str>,
    ) -> Result<T> {
        self.send(Method::POST, path, Some(&body), key, key.is_some())
            .await
    }
    pub async fn operating_policy(&self) -> Result<Versioned<OperatingPolicy>> {
        self.get("/operating-policy").await
    }
    pub async fn save_operating_policy(&self, value: &Versioned<OperatingPolicy>) -> Result<Value> {
        self.put("/operating-policy", json!(value)).await
    }
    pub async fn operating_context(&self) -> Result<Value> {
        self.get("/integration/operating-context").await
    }
    pub async fn review_workflow(&self) -> Result<Versioned<ReviewWorkflow>> {
        self.get("/review-workflow").await
    }
    pub async fn save_review_workflow(&self, value: &Versioned<ReviewWorkflow>) -> Result<Value> {
        self.put("/review-workflow", json!(value)).await
    }
    pub async fn request_review(
        &self,
        release: Uuid,
        row_version: i64,
        key: &str,
    ) -> Result<IdResult> {
        self.post(
            &format!("/releases/{release}/partner-reviews"),
            json!({"row_version":row_version}),
            Some(key),
        )
        .await
    }
    pub async fn review(&self, release: Uuid, review: Uuid) -> Result<PartnerReview> {
        self.get(&format!("/releases/{release}/partner-reviews/{review}"))
            .await
    }
    pub async fn decide_review(
        &self,
        release: Uuid,
        review: Uuid,
        approve: bool,
        note: &str,
    ) -> Result<Value> {
        self.post(
            &format!("/releases/{release}/partner-reviews/{review}/decisions"),
            json!({"decision":if approve{"APPROVE"}else{"REQUEST_CHANGES"},"note":note}),
            None,
        )
        .await
    }
    pub async fn dsp_policy(&self) -> Result<Versioned<DspPolicy>> {
        self.get("/distribution/dsp-policy").await
    }
    pub async fn save_dsp_policy(&self, value: &Versioned<DspPolicy>) -> Result<Value> {
        self.put("/distribution/dsp-policy", json!(value)).await
    }
    pub async fn capabilities(&self, release: Option<Uuid>) -> Result<Value> {
        self.get(&format!(
            "/distribution/capabilities{}",
            release
                .map(|r| format!("?release_id={r}"))
                .unwrap_or_default()
        ))
        .await
    }
    pub async fn quotas(&self) -> Result<Value> {
        self.get("/quotas").await
    }
    pub async fn ugc_policy(&self) -> Result<Versioned<UgcPolicy>> {
        self.get("/distribution/ugc-policy").await
    }
    pub async fn save_ugc_policy(&self, value: &Versioned<UgcPolicy>) -> Result<Value> {
        self.put("/distribution/ugc-policy", json!(value)).await
    }
    pub async fn contact_events(&self, after: Option<&str>, limit: u16) -> Result<Page<Value>> {
        self.page("/contact-events", after, limit).await
    }
    pub async fn dsp_change_impact(
        &self,
        release: Uuid,
        version: Uuid,
        against: Uuid,
    ) -> Result<Value> {
        self.get(&format!(
            "/releases/{release}/versions/{version}/dsp-impact?against={against}"
        ))
        .await
    }
    pub async fn allocation_calculation(&self, id: Uuid) -> Result<Value> {
        self.get(&format!("/settlement/allocations/{id}")).await
    }
    pub async fn queue_reconciliation(&self, report: Uuid, key: &str) -> Result<IdResult> {
        self.post(
            "/settlement/reconciliation-runs",
            json!({"report_id":report}),
            Some(key),
        )
        .await
    }
    pub async fn reconciliation_run(&self, id: Uuid) -> Result<Value> {
        self.get(&format!("/settlement/reconciliation-runs/{id}"))
            .await
    }
    pub async fn artist_profile_requests(
        &self,
        artist: Uuid,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Page<Value>> {
        self.page(&format!("/artists/{artist}/profile-requests"), after, limit)
            .await
    }
    pub async fn request_artist_profile(&self, artist: Uuid, request: &Value) -> Result<IdResult> {
        self.post(
            &format!("/artists/{artist}/profile-requests"),
            request.clone(),
            None,
        )
        .await
    }
    pub async fn preview_ddex_application(
        &self,
        id: Uuid,
        input: &DdexApplication,
    ) -> Result<Value> {
        self.post(
            &format!("/ddex/messages/{id}/application/preview"),
            json!(input),
            None,
        )
        .await
    }
    pub async fn apply_ddex_application(
        &self,
        id: Uuid,
        input: &DdexApplication,
        key: &str,
    ) -> Result<Value> {
        self.post(
            &format!("/ddex/messages/{id}/application"),
            json!(input),
            Some(key),
        )
        .await
    }
    pub async fn ddex_application(&self, id: Uuid) -> Result<Value> {
        self.get(&format!("/ddex/messages/{id}/application")).await
    }
    pub async fn rdr_sales(
        &self,
        release: Uuid,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Page<Value>> {
        self.page(&format!("/releases/{release}/rdr-sales"), after, limit)
            .await
    }
    pub async fn ddex_capabilities(&self) -> Result<DdexCapabilities> {
        self.get("/ddex/profiles").await
    }
    pub async fn validate_ddex_message_for(
        &self,
        profile: DdexProfile,
        xml: &str,
    ) -> Result<Value> {
        self.post(
            "/ddex/messages/validate",
            json!({"xml":xml,"expected_profile":profile}),
            None,
        )
        .await
    }
    pub async fn receive_ddex_message_for(
        &self,
        profile: DdexProfile,
        value: &DdexMessage,
        key: &str,
    ) -> Result<IdResult> {
        let mut body = json!(value);
        body["expected_profile"] = json!(profile);
        self.post("/ddex/messages", body, Some(key)).await
    }
    pub async fn validate_ern_for(&self, profile: DdexProfile, value: &ErnIntake) -> Result<Value> {
        let mut body = json!(value);
        body["expected_profile"] = json!(profile);
        self.post("/ddex/validate", body, None).await
    }
    pub async fn queue_ern_for(
        &self,
        profile: DdexProfile,
        value: &ErnIntake,
        key: &str,
    ) -> Result<IdResult> {
        let mut body = json!(value);
        body["expected_profile"] = json!(profile);
        self.post("/ddex/intakes", body, Some(key)).await
    }
    pub async fn ddex_profiles(&self) -> Result<Value> {
        self.get("/ddex/profiles").await
    }
    pub async fn validate_ddex_message(&self, xml: &str) -> Result<Value> {
        self.post("/ddex/messages/validate", json!({"xml":xml}), None)
            .await
    }
    pub async fn receive_ddex_message(&self, value: &DdexMessage, key: &str) -> Result<IdResult> {
        self.post("/ddex/messages", json!(value), Some(key)).await
    }
    pub async fn ddex_message(&self, id: Uuid) -> Result<Value> {
        self.get(&format!("/ddex/messages/{id}")).await
    }
    pub async fn ddex_messages(&self, after: Option<&str>, limit: u16) -> Result<Page<Value>> {
        self.page("/ddex/messages", after, limit).await
    }
    pub async fn integration_channels(&self) -> Result<Value> {
        self.get("/integration/channels").await
    }
    pub async fn receive_media(&self, value: &MediaIntake, key: &str) -> Result<IdResult> {
        self.post("/media/intakes", json!(value), Some(key)).await
    }
    pub async fn media_intake(&self, id: Uuid) -> Result<Value> {
        self.get(&format!("/media/intakes/{id}")).await
    }
    pub async fn media_upload_grant(&self, id: Uuid) -> Result<Value> {
        self.post(
            &format!("/media/intakes/{id}/upload-grant"),
            json!({}),
            None,
        )
        .await
    }
    pub async fn complete_media(&self, id: Uuid) -> Result<Value> {
        self.post(&format!("/media/intakes/{id}/complete"), json!({}), None)
            .await
    }
    pub async fn resume_media(
        &self,
        id: Uuid,
        version: i64,
        source_url: Option<&str>,
    ) -> Result<Value> {
        self.post(
            &format!("/media/intakes/{id}/resume"),
            json!({"row_version":version,"source_url":source_url}),
            None,
        )
        .await
    }
    pub async fn cancel_media(&self, id: Uuid) -> Result<Value> {
        self.post(&format!("/media/intakes/{id}/cancel"), json!({}), None)
            .await
    }
    pub async fn register_employee(&self, value: &EmployeeInput) -> Result<IdResult> {
        self.post("/workforce/employees", json!(value), None).await
    }
    pub async fn employees(&self, after: Option<&str>, limit: u16) -> Result<Page<Value>> {
        self.page("/workforce/employees", after, limit).await
    }
    pub async fn employee_by_external_id(&self, external: &str) -> Result<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("external_id", external)
            .finish();
        self.get(&format!("/workforce/employees/by-external-id?{query}"))
            .await
    }
    pub async fn employee_access(
        &self,
        id: Uuid,
        version: i64,
        role: &str,
        enabled: bool,
    ) -> Result<Value> {
        self.put(
            &format!("/workforce/employees/{id}/access"),
            json!({"row_version":version,"role":role,"enabled":enabled}),
        )
        .await
    }
    pub async fn employee(&self, id: Uuid) -> Result<EmployeeRecord> {
        self.get(&format!("/workforce/employees/{id}")).await
    }
    pub async fn update_employee(&self, id: Uuid, value: &EmployeeUpdate) -> Result<Value> {
        self.put(&format!("/workforce/employees/{id}"), json!(value))
            .await
    }
    pub async fn media_events(&self, id: Uuid, after_version: i64) -> Result<Value> {
        self.get(&format!(
            "/media/intakes/{id}/events?after_version={after_version}&limit=100"
        ))
        .await
    }
    pub async fn employee_events(&self, id: Uuid, after_version: i64) -> Result<Value> {
        self.get(&format!(
            "/workforce/employees/{id}/events?after_version={after_version}&limit=100"
        ))
        .await
    }
    /// Hash and stream the opened file directly to the native signed Push URL.
    /// The external PUT has no API bearer, does not follow redirects, and is
    /// not automatically retried. After an UPLOAD_BUSY error, retry only
    /// complete_media(id); the file may already be stored successfully.
    pub async fn push_file(
        &self,
        info: &FilePush,
        path: impl AsRef<std::path::Path>,
        key: &str,
    ) -> Result<Value> {
        use sha2::{Digest, Sha256};
        use tokio::io::{AsyncReadExt, AsyncSeekExt};
        let mut file = tokio::fs::File::open(path).await.map_err(|_| {
            Error::local(
                "SDK_FILE_UNAVAILABLE",
                "Cannot open the selected media file",
            )
        })?;
        let size = file
            .metadata()
            .await
            .map_err(|_| Error::local("SDK_FILE_UNAVAILABLE", "Cannot read media file metadata"))?
            .len();
        if size == 0 || size > 536870912 {
            return Err(Error::local(
                "SDK_FILE_SIZE",
                "Media must contain 1–536870912 bytes",
            ));
        }
        let mut hash = Sha256::new();
        let mut count = 0u64;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let n = file
                .read(&mut buffer)
                .await
                .map_err(|_| Error::local("SDK_FILE_READ", "Cannot read selected media file"))?;
            if n == 0 {
                break;
            }
            count += n as u64;
            if count > size {
                return Err(Error::local(
                    "SDK_FILE_CHANGED",
                    "Media file changed while hashing",
                ));
            }
            hash.update(&buffer[..n]);
        }
        if count != size {
            return Err(Error::local(
                "SDK_FILE_CHANGED",
                "Media file changed while hashing",
            ));
        }
        let sha256 = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        let intake = self
            .receive_media(
                &MediaIntake {
                    protocol: info.protocol.clone(),
                    direction: "PUSH".into(),
                    external_id: info.external_id.clone(),
                    kind: info.kind.clone(),
                    content_type: info.content_type.clone(),
                    size_bytes: size as i64,
                    sha256,
                    source_url: None,
                },
                key,
            )
            .await?;
        let grant: MediaUploadGrant =
            serde_json::from_value(self.media_upload_grant(intake.id).await?).map_err(|_| {
                Error::local("SDK_UPLOAD_GRANT_INVALID", "Invalid signed upload grant")
            })?;
        let target = Url::parse(&grant.grant.url)
            .map_err(|_| Error::local("SDK_UPLOAD_GRANT_INVALID", "Invalid signed upload URL"))?;
        let local = matches!(target.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if grant.grant.method != "PUT"
            || (target.scheme() != "https" && !(target.scheme() == "http" && local))
            || !target.username().is_empty()
            || target.password().is_some()
            || target.fragment().is_some()
        {
            return Err(Error::local(
                "SDK_UPLOAD_GRANT_INVALID",
                "Signed upload must use HTTPS PUT",
            ));
        }
        let upload = Http::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(1800))
            .build()
            .map_err(|_| Error::local("SDK_HTTP_INIT", "Upload client unavailable"))?;
        let mut request = upload.put(target);
        for (name, value) in &grant.grant.headers {
            let name = name.to_ascii_lowercase();
            if !matches!(
                name.as_str(),
                "content-type" | "content-length" | "if-none-match" | "content-md5"
            ) && !name.starts_with("x-amz-")
            {
                return Err(Error::local(
                    "SDK_UPLOAD_GRANT_INVALID",
                    "Unexpected signed upload header",
                ));
            }
            request = request.header(name, value);
        }
        file.seek(std::io::SeekFrom::Start(0))
            .await
            .map_err(|_| Error::local("SDK_FILE_READ", "Cannot rewind selected media file"))?;
        let response = request
            .body(reqwest::Body::from(file))
            .send()
            .await
            .map_err(|_| {
                Error::local(
                    "SDK_UPLOAD_TRANSPORT",
                    "Upload outcome is uncertain; inspect intake state before retrying",
                )
            })?;
        if !response.status().is_success() {
            return Err(Error {
                status: Some(response.status().as_u16()),
                ..Error::local(
                    "SDK_UPLOAD_HTTP",
                    "Storage rejected the signed upload; inspect intake state",
                )
            });
        }
        self.complete_media(intake.id).await
    }
    pub async fn rights(&self, release: Uuid) -> Result<Value> {
        self.get(&format!("/releases/{release}/rights")).await
    }
    pub async fn propose_rights(&self, release: Uuid, claim: &RightsClaim) -> Result<IdResult> {
        self.post(
            &format!("/releases/{release}/rights/claims"),
            json!(claim),
            None,
        )
        .await
    }
    pub async fn hold_rights(
        &self,
        release: Uuid,
        external_id: &str,
        reason: &str,
        evidence: Uuid,
    ) -> Result<IdResult> {
        self.post(
            &format!("/releases/{release}/rights/holds"),
            json!({"external_id":external_id,"reason":reason,"evidence_asset_id":evidence}),
            None,
        )
        .await
    }
    pub async fn royalty_hierarchy(
        &self,
        release: Uuid,
        value: &RoyaltyHierarchy,
    ) -> Result<IdResult> {
        self.post(
            &format!("/releases/{release}/royalty-hierarchies"),
            json!(value),
            None,
        )
        .await
    }
    pub async fn allocate_royalties(
        &self,
        source: Uuid,
        fx_quote: Option<Uuid>,
    ) -> Result<IdResult> {
        self.post(
            "/settlement/allocations",
            json!({"source_transaction_id":source,"fx_quote_id":fx_quote}),
            None,
        )
        .await
    }
    pub async fn validate_ern(&self, value: &ErnIntake) -> Result<Value> {
        self.post("/ddex/validate", json!(value), None).await
    }
    pub async fn queue_ern(&self, value: &ErnIntake, key: &str) -> Result<IdResult> {
        self.post("/ddex/intakes", json!(value), Some(key)).await
    }
    pub async fn import_status(&self, id: Uuid) -> Result<Value> {
        self.get(&format!("/ddex/intakes/{id}")).await
    }

    pub async fn marketing_capabilities(&self) -> Result<Value> {
        self.get("/marketing/capabilities").await
    }
    pub async fn artist_page(&self, artist: Uuid) -> Result<Value> {
        self.get(&format!("/artists/{artist}/page")).await
    }
    pub async fn save_artist_page(
        &self,
        artist: Uuid,
        settings: &ArtistPageSettings,
    ) -> Result<Value> {
        self.put(&format!("/artists/{artist}/page"), json!(settings))
            .await
    }
    pub async fn delete_artist_page(&self, artist: Uuid) -> Result<Value> {
        self.request(
            Method::DELETE,
            &format!("/artists/{artist}/page"),
            None,
            None,
        )
        .await
    }
    pub async fn set_artist_page_uri(&self, artist: Uuid, uri: &PageUri) -> Result<Value> {
        self.put(&format!("/artists/{artist}/page/uri"), json!(uri))
            .await
    }
    pub async fn artist_profile(&self, artist: Uuid) -> Result<Value> {
        self.get(&format!("/artists/{artist}/profile")).await
    }
    pub async fn save_artist_profile(
        &self,
        artist: Uuid,
        row_version: i64,
        name: Option<&str>,
        profile: Value,
    ) -> Result<Value> {
        let mut body = json!({"row_version":row_version,"profile":profile});
        if let Some(name) = name {
            body["name"] = json!(name);
        }
        self.put(&format!("/artists/{artist}/profile"), body).await
    }
    pub async fn artist_platform_pages(&self, artist: Uuid) -> Result<Value> {
        self.get(&format!("/artists/{artist}/pages")).await
    }
    pub async fn save_artist_platform_pages(
        &self,
        artist: Uuid,
        links: &std::collections::BTreeMap<String, String>,
    ) -> Result<Value> {
        self.put(&format!("/artists/{artist}/pages"), json!({"links":links}))
            .await
    }
    pub async fn unlink_artist_platform_page(&self, artist: Uuid, platform: &str) -> Result<Value> {
        if ![
            "spotify", "apple", "melon", "genie", "flo", "bugs", "vibe", "youtube",
        ]
        .contains(&platform)
        {
            return Err(Error::local(
                "SDK_PLATFORM_INVALID",
                "Unknown artist platform",
            ));
        }
        self.request(
            Method::DELETE,
            &format!("/artists/{artist}/pages/{platform}"),
            None,
            None,
        )
        .await
    }
    pub async fn release_link(&self, release: Uuid) -> Result<Value> {
        self.get(&format!("/releases/{release}/release-link")).await
    }
    pub async fn save_release_link(
        &self,
        release: Uuid,
        settings: &ReleaseLinkSettings,
    ) -> Result<Value> {
        self.put(
            &format!("/releases/{release}/release-link"),
            json!(settings),
        )
        .await
    }
    pub async fn delete_release_link(&self, release: Uuid) -> Result<Value> {
        self.request(
            Method::DELETE,
            &format!("/releases/{release}/release-link"),
            None,
            None,
        )
        .await
    }
    pub async fn set_release_link_uri(&self, release: Uuid, uri: &PageUri) -> Result<Value> {
        self.put(&format!("/releases/{release}/smart-link/uri"), json!(uri))
            .await
    }
    pub async fn pre_release_settings(&self, release: Uuid) -> Result<Value> {
        self.get(&format!("/releases/{release}/pre-release")).await
    }
    pub async fn save_pre_release_settings(
        &self,
        release: Uuid,
        settings: &PreReleaseSettings,
    ) -> Result<Value> {
        self.put(&format!("/releases/{release}/pre-release"), json!(settings))
            .await
    }
    pub async fn clear_pre_release_settings(
        &self,
        release: Uuid,
        row_version: i64,
    ) -> Result<Value> {
        self.request(
            Method::DELETE,
            &format!("/releases/{release}/pre-release"),
            Some(&json!({"row_version":row_version})),
            None,
        )
        .await
    }
    /// Only before AUDENIQ starts review. Use the exact updated_at from GET pitch.
    pub async fn revise_playlist_pitch(
        &self,
        release: Uuid,
        expected_updated_at: &str,
        pitch: &Value,
    ) -> Result<Value> {
        self.put(
            &format!("/releases/{release}/pitch/content"),
            json!({"expected_updated_at":expected_updated_at,"pitch":pitch}),
        )
        .await
    }
    pub async fn pitch_eligibility(&self, release: Uuid) -> Result<Value> {
        self.get(&format!("/releases/{release}/pitch/eligibility"))
            .await
    }
    pub async fn certification_requirements(&self) -> Result<Value> {
        self.get("/integration/certification-requirements").await
    }
    pub async fn create_certification(
        &self,
        settings: &IntegrationCertification,
    ) -> Result<IdResult> {
        self.post("/integration/certifications", json!(settings), None)
            .await
    }
    pub async fn certification(&self, id: Uuid) -> Result<Value> {
        self.get(&format!("/integration/certifications/{id}")).await
    }
    pub async fn submit_certification(
        &self,
        id: Uuid,
        row_version: i64,
        evidence: &CertificationEvidence,
    ) -> Result<Value> {
        self.post(
            &format!("/integration/certifications/{id}/submit"),
            json!({"row_version":row_version,"evidence":evidence}),
            None,
        )
        .await
    }
    pub async fn preview_catalog_migration(
        &self,
        source_distributor: &str,
        items: &[Value],
    ) -> Result<Value> {
        self.post(
            "/catalog-migrations/preview",
            json!({"source_distributor":source_distributor,"items":items}),
            None,
        )
        .await
    }
    pub async fn queue_catalog_migration(
        &self,
        external_id: &str,
        source_distributor: &str,
        items: &[Value],
        key: &str,
    ) -> Result<IdResult> {
        self.post("/catalog-migrations",json!({"external_id":external_id,"source_distributor":source_distributor,"items":items}),Some(key)).await
    }
    pub async fn verify_catalog_migration(
        &self,
        id: Uuid,
        offset: u16,
        limit: u16,
    ) -> Result<Value> {
        self.get(&format!(
            "/catalog-migrations/{id}/verification?offset={offset}&limit={limit}"
        ))
        .await
    }
    /// Fetch a bounded page, preserving opaque cursors as strings. Save the next
    /// cursor only after processing its rows; monetary JSON values remain strings.
    pub async fn page<T: DeserializeOwned>(
        &self,
        path: &str,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Page<T>> {
        if !(1..=100).contains(&limit) {
            return Err(Error::local("SDK_PAGE_INVALID", "Page limit must be 1–100"));
        }
        let mut url = self.url(path)?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("limit", &limit.to_string());
            if let Some(after) = after {
                query.append_pair("after", after);
            }
        }
        let relative = &url.as_str()[self.inner.base.as_str().len()..];
        let page: Page<T> = self.get(relative).await?;
        if after.is_some()
            && (page.next_after.as_deref() == after || page.next_cursor.as_deref() == after)
        {
            return Err(Error::local(
                "SDK_CURSOR_STALLED",
                "Server repeated the current cursor",
            ));
        }
        Ok(page)
    }
}
/// Verify timestamp + exact raw bytes before parsing a webhook. The caller
/// must additionally deduplicate event IDs in durable storage.
pub fn verify_webhook(
    secret: &str,
    raw: &[u8],
    timestamp: &str,
    signature: &str,
    now: u64,
) -> bool {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
    if secret.is_empty()
        || timestamp.is_empty()
        || timestamp.len() > 15
        || !timestamp.bytes().all(|b| b.is_ascii_digit())
        || signature.len() != 64
        || !signature
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return false;
    }
    let Ok(time) = timestamp.parse::<u64>() else {
        return false;
    };
    if now.abs_diff(time) > 300 {
        return false;
    }
    let mut bytes = [0u8; 32];
    for (i, pair) in signature.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let hex = |b: u8| if b <= b'9' { b - b'0' } else { b - b'a' + 10 };
        bytes[i] = hex(pair[0]) * 16 + hex(pair[1]);
    }
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(raw);
    mac.verify_slice(&bytes).is_ok()
}

/// An authenticated stream intentionally has no Debug implementation.
pub struct ChangeStream {
    response: reqwest::Response,
    buffer: Vec<u8>,
}
impl ChangeStream {
    pub async fn next_event(&mut self) -> Result<Option<ChangeEvent>> {
        loop {
            let lf = self
                .buffer
                .windows(2)
                .position(|w| w == b"\n\n")
                .map(|i| (i, 2));
            let crlf = self
                .buffer
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .map(|i| (i, 4));
            if let Some((end, width)) = lf.into_iter().chain(crlf).min_by_key(|p| p.0) {
                let raw = self.buffer.drain(..end + width).collect::<Vec<_>>();
                let text = std::str::from_utf8(&raw)
                    .map_err(|_| Error::local("SDK_STREAM_INVALID", "Invalid UTF-8 event"))?;
                let mut event = "message".to_owned();
                let mut id = None;
                let mut data = Vec::new();
                for line in text.lines() {
                    if let Some(v) = line.strip_prefix("event:") {
                        event = v.trim_start().to_owned();
                    } else if let Some(v) = line.strip_prefix("id:") {
                        id = Some(v.trim_start().to_owned());
                    } else if let Some(v) = line.strip_prefix("data:") {
                        data.push(v.strip_prefix(' ').unwrap_or(v));
                    }
                }
                if data.is_empty() {
                    continue;
                }
                let data: Value = serde_json::from_str(&data.join("\n"))
                    .map_err(|_| Error::local("SDK_STREAM_INVALID", "Invalid event JSON"))?;
                if matches!(event.as_str(), "changes" | "checkpoint")
                    && (id.as_deref().is_none_or(|id| {
                        id.is_empty()
                            || id.len() > 19
                            || !id.bytes().all(|b| b.is_ascii_digit())
                            || id.parse::<i64>().is_err()
                    }) || id.as_deref() != data["next_after"].as_str())
                {
                    return Err(Error::local(
                        "SDK_STREAM_CURSOR_MISMATCH",
                        "Event ID differs from the page cursor",
                    ));
                }
                return Ok(Some(ChangeEvent { event, id, data }));
            }
            match self.response.chunk().await.map_err(|_| {
                Error::local(
                    "SDK_STREAM_TRANSPORT",
                    "Stream ended; resume from the last processed cursor",
                )
            })? {
                Some(chunk) => {
                    if self.buffer.len() + chunk.len() > 1024 * 1024 {
                        return Err(Error::local("SDK_STREAM_TOO_LARGE", "Event exceeds 1 MiB"));
                    }
                    self.buffer.extend_from_slice(&chunk);
                }
                None => {
                    if self.buffer.is_empty() {
                        return Ok(None);
                    }
                    return Err(Error::local(
                        "SDK_STREAM_INCOMPLETE",
                        "Incomplete event; resume from the last processed cursor",
                    ));
                }
            }
        }
    }
}
