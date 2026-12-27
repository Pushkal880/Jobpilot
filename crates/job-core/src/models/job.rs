use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The applicant tracking system a job posting was sourced from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtsKind {
    Greenhouse,
    Lever,
    Ashby,
    SmartRecruiters,
    Workday,
    Other,
}

/// Whether a job posting resolves to a company's own, verified careers domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfficialityStatus {
    Official,
    Unverified,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Company {
    pub id: Uuid,
    pub name: String,
    pub ats_kind: AtsKind,
    pub canonical_careers_origin: String,
    pub enabled: bool,
}

/// A job posting normalized into one shared schema regardless of source ATS.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormalizedJob {
    pub id: Uuid,
    pub company_id: Uuid,
    pub source_ats: AtsKind,
    pub external_id: String,
    pub title: String,
    pub description: String,
    pub location: Option<String>,
    pub remote: bool,
    pub employment_type: Option<String>,
    pub apply_url: String,
    pub source_url: String,
    pub officiality: OfficialityStatus,
    pub posted_at: Option<DateTime<Utc>>,
    pub first_seen_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
}

/// Lifecycle state of a delivered job within the local watchlist/dashboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobDeliveryState {
    New,
    Reopened,
    AllOpen,
    Saved,
    Applied,
    Closed,
}

/// The delivery ledger entry binding a normalized job to its state for this user,
/// keyed by a stable identity so repeated syncs cannot duplicate or falsely re-open it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobDelivery {
    pub id: Uuid,
    pub job_id: Uuid,
    pub identity_key: String,
    pub state: JobDeliveryState,
    pub match_score: Option<f64>,
    pub match_reasons: Vec<String>,
    pub delivered_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
}
