use chrono::{DateTime, Utc};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Review status of a value that may have been auto-extracted (e.g. from a resume PDF).
/// A value imported from a resume must stay `NeedsReview` until a human confirms it;
/// only `Confirmed` values are eligible for autofill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    NeedsReview,
    Confirmed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Education {
    pub id: Uuid,
    pub institution: String,
    pub degree: String,
    pub field_of_study: Option<String>,
    pub start_date: Option<DateTime<Utc>>,
    pub end_date: Option<DateTime<Utc>>,
    pub gpa: Option<String>,
    pub review_status: ReviewStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Experience {
    pub id: Uuid,
    pub company: String,
    pub title: String,
    pub location: Option<String>,
    pub start_date: Option<DateTime<Utc>>,
    pub end_date: Option<DateTime<Utc>>,
    pub is_current: bool,
    pub bullet_points: Vec<String>,
    pub review_status: ReviewStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub technologies: Vec<String>,
    pub url: Option<String>,
    pub review_status: ReviewStatus,
}

/// Explicit, non-inferred work authorization. JobPilot must never guess this value.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkAuthorization {
    pub requires_sponsorship: bool,
    pub authorized_countries: Vec<String>,
    pub visa_status: Option<String>,
    pub review_status: ReviewStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobPreferences {
    pub desired_titles: Vec<String>,
    pub desired_locations: Vec<String>,
    pub remote_ok: bool,
    pub excluded_locations: Vec<String>,
    pub excluded_companies: Vec<String>,
    pub min_salary: Option<i64>,
}

/// A reusable answer for recurring application-form questions (e.g. "Why do you want to work here?").
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnswerBankItem {
    pub id: Uuid,
    pub question_pattern: String,
    pub answer: String,
    pub tags: Vec<String>,
}

/// A reference to a stored document (resume variant, cover letter, etc.) — never the bytes themselves.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentRef {
    pub id: Uuid,
    pub label: String,
    pub file_path: String,
    pub is_default: bool,
}

/// The candidate's full profile. Secret-like fields (e.g. a phone number the user marks sensitive)
/// are wrapped in `SecretString` so they never leak through `Debug` formatting.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateProfile {
    pub id: Uuid,
    pub full_name: String,
    pub email: String,
    /// Never (de)serialized: `SecretString` intentionally has no `Serialize` impl so a
    /// phone number can't accidentally leak through a logged or persisted IPC payload.
    #[serde(skip)]
    pub phone: Option<SecretString>,
    pub education: Vec<Education>,
    pub experience: Vec<Experience>,
    pub projects: Vec<Project>,
    pub preferences: JobPreferences,
    pub work_authorization: WorkAuthorization,
    pub answer_bank: Vec<AnswerBankItem>,
    pub resume_variants: Vec<DocumentRef>,
    pub updated_at: DateTime<Utc>,
}

/// A curated, user-selected subset of profile data assembled for one AI-assisted drafting
/// request. Only fields the user has explicitly selected may appear here — never the whole profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextPack {
    pub selected_experience_ids: Vec<Uuid>,
    pub selected_project_ids: Vec<Uuid>,
    pub selected_answer_ids: Vec<Uuid>,
    pub free_text_notes: Option<String>,
}
