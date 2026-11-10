use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;
/// Decimal amounts are never represented as floating-point JSON numbers.
pub type Money = String;
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Versioned<T> {
    pub row_version: i64,
    pub policy: T,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Channels {
    pub email: bool,
    pub push: bool,
    pub in_app: bool,
    pub sms: bool,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct OperatingPolicy {
    pub brand_name: String,
    pub website: String,
    pub logo_asset_id: Option<Uuid>,
    pub support_url: String,
    pub support_owner: String,
    pub operations_owner: String,
    pub artist_contact: String,
    pub channels: Channels,
    #[serde(default)]
    pub delegated_permissions_required: bool,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReviewWorkflow {
    pub enabled: bool,
    pub required_approvals: u16,
    pub reviewer_user_ids: Vec<Uuid>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DistributionRule {
    pub dsp: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_id: Option<Uuid>,
    pub allowed: bool,
    #[serde(default)]
    pub territories: Vec<String>,
    #[serde(default)]
    pub excluded_territories: Vec<String>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DspRequirement {
    pub dsp: String,
    #[serde(default)]
    pub lead_days: u16,
    #[serde(default)]
    pub block_explicit: bool,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub credit_roles: Vec<String>,
    pub minimum_sample_rate: Option<i32>,
    pub minimum_bit_depth: Option<i32>,
}
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DspPolicy {
    pub rules: Vec<DistributionRule>,
    pub requirements: Vec<DspRequirement>,
}
#[derive(Debug, Clone, Deserialize)]
pub struct IdResult {
    pub id: Uuid,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub row_version: Option<i64>,
}
#[derive(Debug, Clone, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    #[serde(default)]
    pub next_after: Option<String>,
    #[serde(default)]
    pub next_cursor: Option<String>,
}
#[derive(Debug, Clone, Deserialize)]
pub struct PartnerReview {
    pub id: Uuid,
    pub status: String,
    pub requested_by: Uuid,
    pub release_version: i64,
    pub workflow_version: i64,
    pub dsp_policy_version: i64,
    pub release_policy_version: i64,
    #[serde(default)]
    pub decisions: Vec<Value>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RightsGrant {
    pub grant_class: String,
    pub right_type: String,
    pub rights_holder: String,
    #[serde(default)]
    pub track_ids: Vec<Uuid>,
    pub share_bps: Option<u32>,
    #[serde(default)]
    pub territories: Vec<String>,
    #[serde(default)]
    pub uses: Vec<String>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    #[serde(default)]
    pub exclusive: bool,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RightsClaim {
    pub external_id: String,
    pub document_asset_id: Uuid,
    pub title: String,
    pub grants: Vec<RightsGrant>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RoyaltyNode {
    pub key: String,
    pub kind: String,
    pub share_bps: u32,
    pub artist_id: Option<Uuid>,
    pub label_id: Option<Uuid>,
    pub advance_id: Option<Uuid>,
    #[serde(default)]
    pub children: Vec<RoyaltyNode>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RoyaltyHierarchy {
    pub contract_reference: String,
    pub valid_from: String,
    pub supersedes_id: Option<Uuid>,
    pub hierarchy: RoyaltyNode,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ErnIntake {
    pub xml: String,
    #[serde(default)]
    pub assets: std::collections::BTreeMap<String, Uuid>,
    #[serde(default)]
    pub artists: std::collections::BTreeMap<String, Uuid>,
    pub label_id: Option<Uuid>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct UgcPolicy {
    pub deny_social: bool,
    pub deny_content_id: bool,
    pub require_exclusive_master: bool,
    pub rules: Vec<DistributionRule>,
}

/// URLs can contain short-lived credentials. This input intentionally does
/// not implement Debug; the server retains its source URL encrypted.
#[derive(Clone, Deserialize, Serialize)]
pub struct MediaIntake {
    pub protocol: String,
    pub direction: String,
    pub external_id: String,
    pub kind: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EmployeeInput {
    pub external_id: String,
    pub display_name: String,
    #[serde(default)]
    pub department: String,
    pub native_user_id: Option<Uuid>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EmployeeUpdate {
    pub row_version: i64,
    pub display_name: String,
    pub department: String,
    pub employment_status: String,
    pub native_user_id: Option<Uuid>,
}
#[derive(Debug, Clone, Deserialize)]
pub struct EmployeeRecord {
    pub id: Uuid,
    pub external_id: String,
    pub display_name: String,
    pub department: String,
    pub employment_status: String,
    pub native_user_id: Option<Uuid>,
    pub row_version: i64,
    pub membership: Option<Value>,
    #[serde(default)]
    pub operating_permissions: Vec<Value>,
}
impl EmployeeRecord {
    pub fn update(&self) -> EmployeeUpdate {
        EmployeeUpdate {
            row_version: self.row_version,
            display_name: self.display_name.clone(),
            department: self.department.clone(),
            employment_status: self.employment_status.clone(),
            native_user_id: self.native_user_id,
        }
    }
}
#[derive(Debug, Clone)]
pub struct FilePush {
    pub external_id: String,
    pub protocol: String,
    pub kind: String,
    pub content_type: String,
}
// Upload grants contain short-lived credentials and deliberately omit Debug.
#[derive(Clone, Deserialize)]
pub struct MediaUploadGrant {
    pub asset_id: Uuid,
    pub upload_session_id: Uuid,
    pub expected_key: String,
    pub grant: ObjectUploadGrant,
}
#[derive(Clone, Deserialize)]
pub struct ObjectUploadGrant {
    pub url: String,
    pub method: String,
    pub headers: std::collections::BTreeMap<String, String>,
    pub expires_at: String,
}

/// Exact XML can contain private metadata and signed source descriptors.
#[derive(Clone, Serialize)]
pub struct DdexMessage {
    pub external_id: String,
    pub xml: String,
    pub release_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DdexTargetVersion {
    pub id: Uuid,
    pub row_version: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DdexApplication {
    pub releases: Vec<DdexTargetVersion>,
    pub dsp: Option<String>,
    pub lyrics_language: Option<String>,
    #[serde(default)]
    pub resource_mappings: std::collections::BTreeMap<String, Uuid>,
    pub confirmation: Option<String>,
}
impl MediaIntake {
    /// Customer-owned S3/R2/GCS/Azure storage uses its final signed HTTPS GET
    /// URL. Never pass long-lived storage keys or an S3 multipart ETag as SHA-256.
    pub fn pull_https(
        external_id: String,
        kind: String,
        content_type: String,
        size_bytes: i64,
        sha256: String,
        source_url: String,
    ) -> Self {
        Self {
            protocol: "API".into(),
            direction: "PULL".into(),
            external_id,
            kind,
            content_type,
            size_bytes,
            sha256,
            source_url: Some(source_url),
        }
    }
}

/// Stable public handles remain reserved to their original resource after rename/deletion.
#[derive(Debug, Clone, Serialize)]
pub struct PageUri {
    pub expected_slug: String,
    pub handle: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct ReleaseLinkSettings {
    pub enabled: bool,
    pub links: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_lyrics: Option<bool>,
}
#[derive(Debug, Clone, Serialize)]
pub struct ArtistPageSettings {
    pub enabled: bool,
    pub bio: String,
    pub links: Vec<ArtistPageLink>,
    pub contact: String,
    /// Empty preserves the current handle or issues a random one on first save.
    pub handle: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cheers: Option<bool>,
}
#[derive(Debug, Clone, Serialize)]
pub struct ArtistPageLink {
    pub label: String,
    pub url: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct PreReleaseSettings {
    pub row_version: i64,
    /// ISO date, 1–90 days before release; None clears the preorder date.
    pub preorder_start: Option<String>,
    /// Replaces all preview start settings. UUIDs must belong to this release.
    pub preview_starts: std::collections::BTreeMap<Uuid, u32>,
}
#[derive(Debug, Clone, Serialize)]
pub struct IntegrationCertification {
    /// Stable customer integration/version ID, scoped to the organization.
    pub external_id: String,
    pub protocols: Vec<String>,
    pub directions: Vec<String>,
}
#[derive(Debug, Clone, Serialize)]
pub struct CertificationEvidence {
    pub release_id: Option<Uuid>,
    pub ddex_intake_id: Option<Uuid>,
    pub push_intake_id: Option<Uuid>,
    pub pull_intake_id: Option<Uuid>,
    pub webhook_delivery_id: Uuid,
}

/// Confirmation credentials deliberately do not implement Debug.
#[derive(Clone, Deserialize)]
pub struct BusinessActionPreview {
    pub id: Uuid,
    pub confirmation_token: String,
    #[serde(flatten)]
    pub detail: Value,
}
#[derive(Debug, Clone, Serialize)]
pub struct PartnerRightsCheck {
    pub external_id: String,
    pub row_version: i64,
    pub outcome: String,
    pub checked_at: String,
    pub checklist: std::collections::BTreeMap<String, bool>,
    pub evidence_asset_ids: Vec<Uuid>,
    pub note: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct GuardianConsentRequest {
    pub guardian_name: String,
    pub relation: String,
    pub channel: String,
}

/// Legal identity details should not be included in routine Debug logs.
#[derive(Clone, Serialize, Deserialize)]
pub struct BusinessProfile {
    pub country: String,
    pub entity_type: String,
    pub legal_name: String,
    pub registration_number: String,
    pub corporation_number: Option<String>,
    pub representative_name: String,
    pub registered_address: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct BusinessEvidence {
    pub role: String,
    pub asset_id: Uuid,
}
#[derive(Clone, Serialize)]
pub struct BusinessVerificationSubmission {
    pub external_id: String,
    pub expected_version: i64,
    pub profile: BusinessProfile,
    pub evidence: Vec<BusinessEvidence>,
}

#[derive(Clone, Serialize)]
pub struct SupportAttachmentInput {
    pub asset_id: Uuid,
    pub file_name: String,
}
#[derive(Clone, Serialize)]
pub struct SupportMessageInput {
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<SupportAttachmentInput>,
}
#[derive(Clone, Serialize)]
pub struct SupportTicketInput {
    pub category: String,
    pub subject: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<SupportAttachmentInput>,
}
#[derive(Clone, Default)]
pub struct ChangeFilters {
    pub resource_types: Vec<String>,
    pub operations: Vec<String>,
    pub release_id: Option<Uuid>,
    pub artist_id: Option<Uuid>,
}
#[derive(Debug, Clone)]
pub struct ChangeEvent {
    pub event: String,
    pub id: Option<String>,
    pub data: Value,
}

/// Exact, server-pinned schema profiles. Validation and native application
/// capabilities are reported independently by `/ddex/profiles`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DdexProfile {
    #[serde(rename = "ERN_38")]
    Ern38,
    #[serde(rename = "ERN_381")]
    Ern381,
    #[serde(rename = "ERN_382")]
    Ern382,
    #[serde(rename = "ERN_383")]
    Ern383,
    #[serde(rename = "ERN_40")]
    Ern40,
    #[serde(rename = "ERN_41")]
    Ern41,
    #[serde(rename = "ERN_411")]
    Ern411,
    #[serde(rename = "ERN_42")]
    Ern42,
    #[serde(rename = "ERN_43")]
    Ern43,
    #[serde(rename = "ERN_431")]
    Ern431,
    #[serde(rename = "ERN_432")]
    Ern432,
    #[serde(rename = "MEAD_11")]
    Mead11,
    #[serde(rename = "RDR_N_15")]
    RdrN15,
}
#[derive(Debug, Clone, Deserialize)]
pub struct DdexProfileCapabilities {
    pub profile: DdexProfile,
    pub namespace: String,
    pub version: String,
    pub validation: String,
    pub message_types: Vec<String>,
    pub native_release_intake: bool,
    pub outbound_generation: bool,
    pub latest_recommended_ern: bool,
}
#[derive(Debug, Clone, Deserialize)]
pub struct DdexCapabilities {
    pub profiles: Vec<DdexProfileCapabilities>,
    pub recommended_ern_profile: DdexProfile,
    pub native_intake_message_types: Vec<String>,
    pub max_xml_bytes: usize,
}
