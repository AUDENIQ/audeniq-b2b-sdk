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
