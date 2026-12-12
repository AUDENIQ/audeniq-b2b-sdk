use super::{Client, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

/// Restricted interface. No raw requests, production submissions or webhook dispatch.
#[derive(Clone)]
pub struct SandboxClient(Client);

#[derive(Debug, Clone, Deserialize)]
pub struct Scenario {
    pub name: String,
    pub actions: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SandboxSession {
    pub id: Uuid,
    pub scenario: String,
    pub state: String,
    pub row_version: i64,
    pub next_action: Option<String>,
    pub complete: bool,
    pub event_type: String,
    pub expires_at: String,
    pub fixtures: Value,
}
#[derive(Debug, Deserialize)]
pub struct SandboxSessions {
    pub items: Vec<SandboxSession>,
    pub remaining: usize,
}
#[derive(Debug, Deserialize)]
pub struct SandboxEvent {
    pub id: Uuid,
    #[serde(rename = "type")]
    pub event_type: String,
    pub resource_id: String,
    pub data: SandboxSession,
}
#[derive(Deserialize)]
struct Items<T> {
    items: Vec<T>,
}

impl SandboxClient {
    pub fn new(
        base: &str,
        client_id: impl Into<String>,
        secret: impl Into<String>,
    ) -> Result<Self> {
        Ok(Client::new(base, client_id, secret)?.sandbox())
    }
    pub async fn scenarios(&self) -> Result<Vec<Scenario>> {
        #[derive(Deserialize)]
        struct Catalog {
            scenarios: Vec<Scenario>,
        }
        Ok(self.0.get::<Catalog>("/sandbox/scenarios").await?.scenarios)
    }
    pub async fn fixtures(&self) -> Result<Value> {
        self.0.get("/sandbox/fixtures").await
    }
    pub async fn sessions(&self) -> Result<SandboxSessions> {
        self.0.get("/sandbox/sessions").await
    }
    pub async fn create(&self, scenario: &str) -> Result<SandboxSession> {
        self.0
            .post("/sandbox/sessions", json!({"scenario":scenario}), None)
            .await
    }
    pub async fn session(&self, id: Uuid) -> Result<SandboxSession> {
        self.0.get(&format!("/sandbox/sessions/{id}")).await
    }
    /// Advance one advertised step. Reload the session on conflict or uncertain transport.
    pub async fn advance(&self, session: &SandboxSession) -> Result<SandboxSession> {
        let action = session
            .next_action
            .as_ref()
            .ok_or_else(|| Error::local("SDK_SESSION_COMPLETE", "No further sandbox action"))?;
        self.0
            .post(
                &format!("/sandbox/sessions/{}/advance", session.id),
                json!({"row_version":session.row_version,"action":action}),
                None,
            )
            .await
    }
    pub async fn preview_event(&self, id: Uuid) -> Result<SandboxEvent> {
        self.0
            .get(&format!("/sandbox/sessions/{id}/event-preview"))
            .await
    }
    pub async fn close(&self, session: &SandboxSession) -> Result<()> {
        #[derive(Deserialize)]
        struct Closed {
            id: Uuid,
            closed: bool,
        }
        let result: Closed = self
            .0
            .post(
                &format!("/sandbox/sessions/{}/close", session.id),
                json!({"row_version":session.row_version}),
                None,
            )
            .await?;
        if !result.closed || result.id != session.id {
            return Err(Error::local(
                "SDK_RESPONSE_INVALID",
                "Session closure not confirmed",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
pub struct ReleaseStatus {
    pub title: String,
    pub status: String,
    pub agreement_status: Option<String>,
    pub corrections_required: Vec<Value>,
    pub delivery_status_by_dsp: Value,
    pub live_status_by_dsp: Value,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome<T> {
    Result(T),
    Error(String),
}
#[derive(Debug, Deserialize)]
pub struct StatusItem {
    pub release_id: Uuid,
    #[serde(flatten)]
    pub outcome: Outcome<ReleaseStatus>,
}

#[derive(Serialize)]
pub struct Declarations {
    pub rights_confirmed: bool,
    pub adult_confirmed: bool,
    pub is_cover: bool,
    pub is_remix: bool,
    pub contains_samples: bool,
    pub ai_involved: bool,
    pub explicit_content: bool,
}
/// Contains a short-lived credential. Do not log or persist the full preview.
#[derive(Deserialize)]
pub struct SubmissionPreview {
    pub ready_to_submit: bool,
    pub blocking: Vec<Value>,
    pub confirmation_token: Option<String>,
    pub confirmation_expires_at: Option<String>,
    #[serde(flatten)]
    pub application: serde_json::Map<String, Value>,
}
pub struct Submission {
    pub key: String,
    pub release_id: Uuid,
    pub confirmation_token: String,
    pub declarations: Declarations,
    pub artist_confirmed: bool,
}
#[derive(Debug, Deserialize)]
pub struct SubmissionItem {
    pub key: String,
    #[serde(flatten)]
    pub outcome: Outcome<Value>,
}
fn check_size(n: usize) -> Result<()> {
    if !(1..=50).contains(&n) {
        return Err(Error::local("SDK_BATCH_SIZE", "Expected 1–50 items"));
    }
    Ok(())
}
impl Client {
    pub fn sandbox(&self) -> SandboxClient {
        let mut client = self.clone();
        client.sandbox_only = true;
        SandboxClient(client)
    }
    /// Obtain the complete preview for artist review. This does not submit a release.
    pub async fn preview_submission(
        &self,
        id: Uuid,
        declarations: &Declarations,
    ) -> Result<SubmissionPreview> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("declarations", &json!(declarations).to_string())
            .finish();
        self.get(&format!("/releases/{id}/submission/preview?{query}"))
            .await
    }
    pub async fn release_statuses(&self, ids: &[Uuid]) -> Result<Vec<StatusItem>> {
        check_size(ids.len())?;
        let response: Items<StatusItem> = self
            .post("/bulk/releases/status", json!({"release_ids":ids}), None)
            .await?;
        if !response
            .items
            .iter()
            .map(|i| i.release_id)
            .eq(ids.iter().copied())
        {
            return Err(Error::local(
                "SDK_RESPONSE_INVALID",
                "Unexpected release IDs or order",
            ));
        }
        Ok(response.items)
    }
    /// LIVE review submission. Supply the exact declarations confirmed by each artist.
    /// Inspect every outcome. No automatic POST replay.
    pub async fn submit_releases(&self, entries: &[Submission]) -> Result<Vec<SubmissionItem>> {
        check_size(entries.len())?;
        let mut keys = std::collections::HashSet::new();
        let mut items = Vec::with_capacity(entries.len());
        for entry in entries {
            if !entry.artist_confirmed || !(20..=4096).contains(&entry.confirmation_token.len()) {
                return Err(Error::local(
                    "SDK_CONFIRMATION_REQUIRED",
                    "Explicit artist confirmation and preview token required",
                ));
            }
            if !(8..=120).contains(&entry.key.len())
                || entry.key.chars().any(char::is_control)
                || !keys.insert(&entry.key)
            {
                return Err(Error::local(
                    "SDK_KEY_INVALID",
                    "Distinct 8–120 byte keys required",
                ));
            }
            items.push(json!({"key":entry.key,"release_id":entry.release_id,"confirmation_token":entry.confirmation_token,"data":{"artist_confirmed":entry.artist_confirmed,"declarations":entry.declarations}}));
        }
        let response: Items<SubmissionItem> = self
            .post("/bulk/submit", json!({"items":items}), None)
            .await?;
        if !response
            .items
            .iter()
            .map(|i| &i.key)
            .eq(entries.iter().map(|e| &e.key))
        {
            return Err(Error::local(
                "SDK_RESPONSE_INVALID",
                "Reconcile unexpected submission receipts before retrying",
            ));
        }
        Ok(response.items)
    }
}
