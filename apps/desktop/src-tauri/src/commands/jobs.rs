use job_core::security::redaction::CoreError;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};

use crate::state::AppState;
use crate::sync::adapter::detect_ats_from_url;
use crate::sync::ledger;
use crate::sync::runner;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyListItem {
    pub id: String,
    pub name: String,
    pub ats_kind: String,
    pub canonical_careers_origin: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobListItem {
    pub job_id: String,
    pub delivery_id: String,
    pub company_name: String,
    pub title: String,
    pub description: String,
    pub location: Option<String>,
    pub remote: bool,
    pub employment_type: Option<String>,
    pub apply_url: String,
    pub source_url: String,
    pub officiality: String,
    pub state: String,
    pub match_score: Option<f64>,
    pub match_reasons: Vec<String>,
    pub first_seen_at: String,
    pub last_seen_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncResultDto {
    pub company_name: String,
    pub success: bool,
    pub new_jobs: usize,
    pub updated_jobs: usize,
    pub reopened_jobs: usize,
    pub error: Option<String>,
}

// --- impl functions (testable without tauri::State) ---

pub async fn companies_list_impl(pool: &SqlitePool) -> Result<Vec<CompanyListItem>, CoreError> {
    let rows = sqlx::query("SELECT id, name, ats_kind, canonical_careers_origin, enabled FROM companies ORDER BY name")
        .fetch_all(pool)
        .await
        .map_err(|_| CoreError::CryptoFailure)?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let enabled_int: i32 = r.get("enabled");
            CompanyListItem {
                id: r.get("id"),
                name: r.get("name"),
                ats_kind: r.get("ats_kind"),
                canonical_careers_origin: r.get("canonical_careers_origin"),
                enabled: enabled_int != 0,
            }
        })
        .collect())
}

pub async fn companies_add_from_url_impl(
    pool: &SqlitePool,
    url: &str,
    company_name: &str,
) -> Result<CompanyListItem, CoreError> {
    let detected = detect_ats_from_url(url).ok_or(CoreError::InvalidInput)?;

    let ats_str = serde_json::to_value(&detected.ats_kind)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or("other".into());

    let origin = detected.base_url.unwrap_or_else(|| url.to_string());
    let id = crate::db::repo::ensure_company(pool, company_name, &ats_str, &origin)
        .await
        .map_err(|_| CoreError::CryptoFailure)?;

    Ok(CompanyListItem {
        id,
        name: company_name.into(),
        ats_kind: ats_str,
        canonical_careers_origin: origin,
        enabled: true,
    })
}

pub async fn companies_toggle_impl(
    pool: &SqlitePool,
    company_id: &str,
    enabled: bool,
) -> Result<(), CoreError> {
    sqlx::query("UPDATE companies SET enabled = ? WHERE id = ?")
        .bind(enabled as i32)
        .bind(company_id)
        .execute(pool)
        .await
        .map_err(|_| CoreError::CryptoFailure)?;
    Ok(())
}

pub async fn jobs_sync_now_impl(pool: &SqlitePool) -> Result<Vec<SyncResultDto>, CoreError> {
    let results = runner::sync_all_enabled(pool, None).await;
    Ok(results
        .into_iter()
        .map(|r| match r.outcome {
            Ok(o) => SyncResultDto {
                company_name: r.company_name,
                success: true,
                new_jobs: o.new_jobs,
                updated_jobs: o.updated_jobs,
                reopened_jobs: o.reopened_jobs,
                error: None,
            },
            Err(e) => SyncResultDto {
                company_name: r.company_name,
                success: false,
                new_jobs: 0,
                updated_jobs: 0,
                reopened_jobs: 0,
                error: Some(e),
            },
        })
        .collect())
}

pub async fn jobs_list_impl(
    pool: &SqlitePool,
    filter: &str,
) -> Result<Vec<JobListItem>, CoreError> {
    let state_filter = match filter {
        "new" => "AND jd.state = 'new'",
        "reopened" => "AND jd.state = 'reopened'",
        "all_open" => "AND jd.state IN ('new', 'reopened', 'all_open')",
        "saved" => "AND jd.state = 'saved'",
        "applied" => "AND jd.state = 'applied'",
        _ => "",
    };

    let query = format!(
        "SELECT j.id AS job_id, jd.id AS delivery_id, c.name AS company_name, \
         j.title, j.description, j.location, j.remote, j.employment_type, \
         j.apply_url, j.source_url, j.officiality, jd.state, jd.match_score, \
         jd.match_reasons_json, j.first_seen_at, jd.last_seen_at \
         FROM jobs j \
         JOIN job_deliveries jd ON jd.job_id = j.id \
         JOIN companies c ON c.id = j.company_id \
         WHERE 1=1 {state_filter} \
         ORDER BY jd.match_score DESC, j.first_seen_at DESC"
    );

    let rows = sqlx::query(&query)
        .fetch_all(pool)
        .await
        .map_err(|_| CoreError::CryptoFailure)?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let reasons_json: String = r.get("match_reasons_json");
            let reasons: Vec<String> =
                serde_json::from_str(&reasons_json).unwrap_or_default();
            let remote_int: i32 = r.get("remote");
            JobListItem {
                job_id: r.get("job_id"),
                delivery_id: r.get("delivery_id"),
                company_name: r.get("company_name"),
                title: r.get("title"),
                description: r.get("description"),
                location: r.get("location"),
                remote: remote_int != 0,
                employment_type: r.get("employment_type"),
                apply_url: r.get("apply_url"),
                source_url: r.get("source_url"),
                officiality: r.get("officiality"),
                state: r.get("state"),
                match_score: r.get("match_score"),
                match_reasons: reasons,
                first_seen_at: r.get("first_seen_at"),
                last_seen_at: r.get("last_seen_at"),
            }
        })
        .collect())
}

pub async fn jobs_mark_delivered_impl(
    pool: &SqlitePool,
    delivery_id: &str,
) -> Result<(), CoreError> {
    ledger::mark_delivered(pool, delivery_id)
        .await
        .map_err(|_| CoreError::CryptoFailure)?;
    Ok(())
}

pub async fn jobs_update_status_impl(
    pool: &SqlitePool,
    delivery_id: &str,
    new_state: &str,
) -> Result<(), CoreError> {
    ledger::update_delivery_status(pool, delivery_id, new_state)
        .await
        .map_err(|_| CoreError::CryptoFailure)?;
    Ok(())
}

// --- Tauri command wrappers ---

#[tauri::command]
pub async fn companies_list(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<CompanyListItem>, CoreError> {
    companies_list_impl(&state.pool).await
}

#[tauri::command]
pub async fn companies_add_from_url(
    state: tauri::State<'_, AppState>,
    url: String,
    company_name: String,
) -> Result<CompanyListItem, CoreError> {
    companies_add_from_url_impl(&state.pool, &url, &company_name).await
}

#[tauri::command]
pub async fn companies_toggle(
    state: tauri::State<'_, AppState>,
    company_id: String,
    enabled: bool,
) -> Result<(), CoreError> {
    companies_toggle_impl(&state.pool, &company_id, enabled).await
}

#[tauri::command]
pub async fn jobs_sync_now(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<SyncResultDto>, CoreError> {
    jobs_sync_now_impl(&state.pool).await
}

#[tauri::command]
pub async fn jobs_list(
    state: tauri::State<'_, AppState>,
    filter: String,
) -> Result<Vec<JobListItem>, CoreError> {
    jobs_list_impl(&state.pool, &filter).await
}

#[tauri::command]
pub async fn jobs_mark_delivered(
    state: tauri::State<'_, AppState>,
    delivery_id: String,
) -> Result<(), CoreError> {
    jobs_mark_delivered_impl(&state.pool, &delivery_id).await
}

#[tauri::command]
pub async fn jobs_update_status(
    state: tauri::State<'_, AppState>,
    delivery_id: String,
    new_state: String,
) -> Result<(), CoreError> {
    jobs_update_status_impl(&state.pool, &delivery_id, &new_state).await
}
