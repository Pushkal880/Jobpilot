use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// How sensitive a detected form field is. Drives whether a fill proposal may be
/// auto-applied or must always be reviewed by the user before submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldRiskLevel {
    Low,
    Medium,
    High,
    Critical,
}

/// A field discovered on an application form page, identified by its stable_id
/// rather than a transient DOM id so re-renders don't break tracking.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormField {
    pub stable_id: String,
    pub label: String,
    pub field_type: String,
    pub risk_level: FieldRiskLevel,
    pub options: Vec<String>,
    pub required: bool,
}

/// Lifecycle status of a proposed autofill value, requiring explicit user approval
/// before it is ever written into a real application form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    Pending,
    Approved,
    Rejected,
    Applied,
}

/// A proposed value for one form field, awaiting review.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FillProposal {
    pub id: Uuid,
    pub stable_id: String,
    pub proposed_value: String,
    pub source: String,
    pub status: ProposalStatus,
}

/// An action JobPilot is permitted to perform automatically because it carries no
/// risk of submitting data or money on the user's behalf (e.g. scrolling, reading a field).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafeAction {
    ReadField,
    ScrollIntoView,
    HighlightField,
    OpenReviewDock,
}
