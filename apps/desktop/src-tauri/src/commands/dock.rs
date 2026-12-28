//! Step 3.1 — Verified Real-Browser Handoff & Multi-Window Review Dock Controller.
//!
//! v1 boundary: this module opens a verified official URL in the user's real default
//! browser via `tauri-plugin-opener` and shows a read-only, human-paced review dock.
//! It never scans, reads, or writes the external browser's DOM, and never submits an
//! application on the user's behalf. Any CDP/Playwright/content-script/synthetic-event
//! automation belongs to Phase 4 and must never be added here.

use job_core::security::origin_policy::verify_official_url;
use job_core::security::redaction::CoreError;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};
use tauri::{Manager, State};

use crate::db::repo;
use crate::state::AppState;

/// A Context Pack carries only the *ids* the user explicitly selected, never resolved
/// field values — the dock window resolves these against the full profile itself via
/// `profile_get`, so no extra copy of profile data is duplicated into `applications`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ContextPackInput {
    pub selected_experience_ids: Vec<String>,
    pub selected_project_ids: Vec<String>,
    pub selected_answer_ids: Vec<String>,
    pub free_text_notes: Option<String>,
}

/// Everything the Review Dock window needs to render, bound to exactly one job.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockSessionInfo {
    pub application_id: String,
    pub job_id: String,
    pub job_title: String,
    pub company_name: String,
    pub source_ats: String,
    /// The host verified immediately before opening the browser. Never claimed to be
    /// the final, post-redirect host — `tauri-plugin-opener` gives us no way to observe
    /// that. See `host_status` for how confidently this can be shown to the user.
    pub verified_host: String,
    /// `"verified_before_open"` (host matched the company/provider allowlist) or
    /// `"user_confirmed_unverified"` (host didn't match, but the user explicitly
    /// confirmed opening it anyway). Never `"verified"` on its own — this app never
    /// observes the external browser's real final redirect.
    pub host_status: String,
    pub resume_variant_id: Option<String>,
    pub context_pack: ContextPackInput,
    pub application_status: String,
}

/// Result of attempting to open a verified application. When the apply URL's host isn't
/// in the recognized allowlist for its ATS/company but is otherwise a well-formed HTTPS
/// URL, nothing is opened yet — the frontend must show `pending_host` to the user and
/// re-invoke with `confirm_unverified: true` to proceed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenDockResult {
    pub opened: bool,
    pub needs_confirmation: bool,
    pub pending_host: Option<String>,
    pub session: Option<DockSessionInfo>,
}

struct JobForDock {
    title: String,
    apply_url: String,
    source_ats: String,
    company_name: String,
    canonical_careers_origin: String,
    delivery_state: Option<String>,
}

async fn fetch_job_for_dock(pool: &SqlitePool, job_id: &str) -> Result<JobForDock, CoreError> {
    let row = sqlx::query(
        "SELECT j.title, j.apply_url, j.source_ats, c.name AS company_name, \
                c.canonical_careers_origin, jd.state AS delivery_state \
         FROM jobs j \
         JOIN companies c ON c.id = j.company_id \
         LEFT JOIN job_deliveries jd ON jd.job_id = j.id \
         WHERE j.id = ? \
         LIMIT 1",
    )
    .bind(job_id)
    .fetch_optional(pool)
    .await
    .map_err(|_| CoreError::CryptoFailure)?
    .ok_or(CoreError::InvalidInput)?;

    Ok(JobForDock {
        title: row.get("title"),
        apply_url: row.get("apply_url"),
        source_ats: row.get("source_ats"),
        company_name: row.get("company_name"),
        canonical_careers_origin: row.get("canonical_careers_origin"),
        delivery_state: row.get("delivery_state"),
    })
}

/// The domain family recognized as official for each ATS. `verify_official_url` accepts
/// an exact match or any subdomain of these, so listing the registrable domain is enough.
fn allowed_domains_for_ats(source_ats: &str, canonical_careers_origin: &str) -> Vec<String> {
    match source_ats {
        "greenhouse" => vec!["greenhouse.io".to_string()],
        "lever" => vec!["lever.co".to_string()],
        "ashby" => vec!["ashbyhq.com".to_string()],
        "smart_recruiters" => vec!["smartrecruiters.com".to_string()],
        "workday" => vec!["myworkdayjobs.com".to_string(), "workday.com".to_string()],
        // Unrecognized/custom ("other"): fall back to the company's own declared
        // careers-page host rather than any adapter-specific domain family.
        _ => url::Url::parse(canonical_careers_origin)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_string()))
            .into_iter()
            .collect(),
    }
}

/// Pure, testable core of `open_verified_application`. Returns the cleaned apply URL to
/// open (only when it should actually be opened) alongside the result to report back.
pub async fn open_verified_application_impl(
    pool: &SqlitePool,
    job_id: &str,
    resume_variant_id: Option<String>,
    context_pack: ContextPackInput,
    confirm_unverified: bool,
) -> Result<(OpenDockResult, Option<String>), CoreError> {
    let job = fetch_job_for_dock(pool, job_id).await?;

    if job.delivery_state.as_deref() == Some("closed") {
        return Err(CoreError::InvalidInput);
    }

    let domains = allowed_domains_for_ats(&job.source_ats, &job.canonical_careers_origin);
    let domain_refs: Vec<&str> = domains.iter().map(|d| d.as_str()).collect();

    // Base checks (https-only, no embedded credentials, no unexpected port, no
    // javascript:/data:/file: scheme, normalized IDN) always run and can never be
    // bypassed by `confirm_unverified` — only the allowlist match is soft-failable.
    let base_check = verify_official_url(&job.apply_url, &domain_refs);

    let (cleaned_url, host, allowlisted) = match base_check {
        Ok(cleaned) => {
            let host = url::Url::parse(&cleaned)
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_string()))
                .unwrap_or_default();
            (cleaned, host, true)
        }
        Err(CoreError::OriginBlocked) => {
            // The allowlist check is the only failure mode `verify_official_url` can
            // soft-fail on for an otherwise-valid https URL with no embedded creds,
            // no odd port, and no dangerous scheme. Re-derive the raw host (without
            // the allowlist) purely for display, using the same hard checks again.
            let raw = url::Url::parse(&job.apply_url).map_err(|_| CoreError::OriginBlocked)?;
            if raw.scheme() != "https"
                || !raw.username().is_empty()
                || raw.password().is_some()
                || raw.port().is_some()
            {
                // A hard-fail case (not merely "unrecognized domain") — never offer a
                // confirm-anyway path for these.
                return Err(CoreError::OriginBlocked);
            }
            let host = raw.host_str().unwrap_or_default().to_string();
            (job.apply_url.clone(), host, false)
        }
        Err(other) => return Err(other),
    };

    if !allowlisted && !confirm_unverified {
        return Ok((
            OpenDockResult {
                opened: false,
                needs_confirmation: true,
                pending_host: Some(host),
                session: None,
            },
            None,
        ));
    }

    let host_status = if allowlisted {
        "verified_before_open"
    } else {
        "user_confirmed_unverified"
    };

    let application_id = uuid::Uuid::new_v4().to_string();
    let context_pack_json = serde_json::to_string(&context_pack).unwrap_or_else(|_| "{}".into());
    let app_row = repo::upsert_application(
        pool,
        &application_id,
        job_id,
        resume_variant_id.as_deref(),
        &context_pack_json,
        &host,
        host_status,
    )
    .await
    .map_err(|_| CoreError::CryptoFailure)?;

    // The job's delivery now has an active application in progress against it.
    let _ = crate::sync::ledger::update_delivery_status(
        pool,
        &job_delivery_id(pool, job_id).await.unwrap_or_default(),
        "applied",
    )
    .await;

    let session = DockSessionInfo {
        application_id: app_row.id,
        job_id: job_id.to_string(),
        job_title: job.title,
        company_name: job.company_name,
        source_ats: job.source_ats,
        verified_host: host,
        host_status: host_status.to_string(),
        resume_variant_id: app_row.resume_variant_id,
        context_pack,
        application_status: app_row.status,
    };

    Ok((
        OpenDockResult {
            opened: true,
            needs_confirmation: false,
            pending_host: None,
            session: Some(session),
        },
        Some(cleaned_url),
    ))
}

async fn job_delivery_id(pool: &SqlitePool, job_id: &str) -> Result<String, CoreError> {
    let row = sqlx::query("SELECT id FROM job_deliveries WHERE job_id = ? LIMIT 1")
        .bind(job_id)
        .fetch_optional(pool)
        .await
        .map_err(|_| CoreError::CryptoFailure)?
        .ok_or(CoreError::InvalidInput)?;
    Ok(row.get("id"))
}

/// Verifies `apply_url` again at action time (never trusting a previously-stored
/// officiality flag), opens it in the user's real default browser with zero
/// CDP/automation flags, and shows the always-on-top `review-dock` window bound to this
/// job/application/resume-variant/Context-Pack.
#[tauri::command]
pub async fn open_verified_application(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    job_id: String,
    resume_variant_id: Option<String>,
    context_pack: ContextPackInput,
    confirm_unverified: bool,
) -> Result<OpenDockResult, CoreError> {
    let (result, url_to_open) = open_verified_application_impl(
        &state.pool,
        &job_id,
        resume_variant_id,
        context_pack,
        confirm_unverified,
    )
    .await?;

    if let (Some(url), Some(session)) = (url_to_open, result.session.clone()) {
        use tauri_plugin_opener::OpenerExt;
        app.opener()
            .open_url(url, None::<&str>)
            .map_err(|_| CoreError::InvalidInput)?;

        {
            let mut guard = state.dock_session.write().await;
            *guard = Some(session);
        }

        if let Some(window) = app.get_webview_window("review-dock") {
            let _ = window.show();
            let _ = window.set_focus();
        }
    }

    Ok(result)
}

/// Hides the review dock window and clears the in-memory dock session binding. The
/// persisted `applications` row is left untouched — only the live session ends.
#[tauri::command]
pub async fn close_review_dock(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), CoreError> {
    {
        let mut guard = state.dock_session.write().await;
        *guard = None;
    }
    if let Some(window) = app.get_webview_window("review-dock") {
        let _ = window.hide();
    }
    Ok(())
}

/// The dock's persistent red Stop/Lock control: closes the dock, clears the active
/// application session, and locks the vault — a single action that leaves nothing open.
#[tauri::command]
pub async fn global_abort_session(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), CoreError> {
    {
        let mut guard = state.dock_session.write().await;
        *guard = None;
    }
    if let Some(window) = app.get_webview_window("review-dock") {
        let _ = window.hide();
    }
    crate::commands::auth::auth_lock_impl(&state).await
}

/// Lets the (separate-webview) review-dock window learn which session, if any, it is
/// currently bound to, since window-local React/Zustand state isn't shared across
/// Tauri webviews.
#[tauri::command]
pub async fn dock_get_session(
    state: State<'_, AppState>,
) -> Result<Option<DockSessionInfo>, CoreError> {
    Ok(state.dock_session.read().await.clone())
}

/// Updates the application's status (the dock's status selector). Never transitions to
/// a final-submit-on-the-user's-behalf state automatically — this only records what the
/// user reports after acting in their own browser.
#[tauri::command]
pub async fn dock_update_application_status(
    state: State<'_, AppState>,
    application_id: String,
    new_status: String,
) -> Result<(), CoreError> {
    const VALID: &[&str] = &[
        "in_progress",
        "submitted",
        "interviewing",
        "offer",
        "rejected",
        "withdrawn",
    ];
    if !VALID.contains(&new_status.as_str()) {
        return Err(CoreError::InvalidInput);
    }
    repo::update_application_status(&state.pool, &application_id, &new_status)
        .await
        .map_err(|_| CoreError::CryptoFailure)?;

    {
        let mut guard = state.dock_session.write().await;
        if let Some(session) = guard.as_mut() {
            if session.application_id == application_id {
                session.application_status = new_status;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    async fn test_pool() -> SqlitePool {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dock_test.db");
        let pool = db::init_pool_at(&path).await.unwrap();
        std::mem::forget(dir);
        pool
    }

    async fn seed_job(
        pool: &SqlitePool,
        ats: &str,
        apply_url: &str,
        canonical_careers_origin: &str,
        delivery_state: &str,
    ) -> String {
        let company_id = uuid::Uuid::new_v4().to_string();
        sqlx::query("INSERT INTO companies (id, name, ats_kind, canonical_careers_origin) VALUES (?, 'Visa', ?, ?)")
            .bind(&company_id)
            .bind(ats)
            .bind(canonical_careers_origin)
            .execute(pool)
            .await
            .unwrap();

        let job_id = uuid::Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO jobs (id, company_id, source_ats, external_id, title, description, apply_url, source_url) \
             VALUES (?, ?, ?, 'ext-1', 'Software Engineer - Developer Platform & SRE', 'desc', ?, ?)",
        )
        .bind(&job_id)
        .bind(&company_id)
        .bind(ats)
        .bind(apply_url)
        .bind(apply_url)
        .execute(pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO job_deliveries (id, job_id, identity_key, state) VALUES (?, ?, ?, ?)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(&job_id)
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(delivery_state)
        .execute(pool)
        .await
        .unwrap();

        job_id
    }

    #[tokio::test]
    async fn opens_official_workday_url_and_persists_application() {
        let pool = test_pool().await;
        let job_id = seed_job(
            &pool,
            "workday",
            "https://visa.wd1.myworkdayjobs.com/Visa_Careers/job/Remote/SRE_123",
            "https://visa.wd1.myworkdayjobs.com/wday/cxs/visa/Visa_Careers",
            "new",
        )
        .await;

        let (result, url) = open_verified_application_impl(
            &pool,
            &job_id,
            Some("resume-1".to_string()),
            ContextPackInput::default(),
            false,
        )
        .await
        .unwrap();

        assert!(result.opened);
        assert!(!result.needs_confirmation);
        let session = result.session.unwrap();
        assert_eq!(session.host_status, "verified_before_open");
        assert_eq!(session.verified_host, "visa.wd1.myworkdayjobs.com");
        assert!(
            url.unwrap()
                .starts_with("https://visa.wd1.myworkdayjobs.com")
        );

        let app_row = repo::get_application_by_job_id(&pool, &job_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(app_row.host_status, "verified_before_open");
        assert_eq!(app_row.resume_variant_id.as_deref(), Some("resume-1"));
    }

    #[tokio::test]
    async fn rejects_closed_job() {
        let pool = test_pool().await;
        let job_id = seed_job(
            &pool,
            "greenhouse",
            "https://boards.greenhouse.io/acme/jobs/1",
            "https://acme.com",
            "closed",
        )
        .await;

        let result = open_verified_application_impl(
            &pool,
            &job_id,
            None,
            ContextPackInput::default(),
            false,
        )
        .await;

        assert_eq!(result.unwrap_err(), CoreError::InvalidInput);
    }

    #[tokio::test]
    async fn rejects_non_https_apply_url_even_with_confirmation() {
        let pool = test_pool().await;
        let job_id = seed_job(
            &pool,
            "greenhouse",
            "http://boards.greenhouse.io/acme/jobs/1",
            "https://acme.com",
            "new",
        )
        .await;

        let result = open_verified_application_impl(
            &pool,
            &job_id,
            None,
            ContextPackInput::default(),
            true, // even an explicit confirm cannot override a hard-fail case
        )
        .await;

        assert_eq!(result.unwrap_err(), CoreError::OriginBlocked);
    }

    #[tokio::test]
    async fn rejects_embedded_credential_url_even_with_confirmation() {
        let pool = test_pool().await;
        let job_id = seed_job(
            &pool,
            "greenhouse",
            "https://user:pass@boards.greenhouse.io/acme/jobs/1",
            "https://acme.com",
            "new",
        )
        .await;

        let result =
            open_verified_application_impl(&pool, &job_id, None, ContextPackInput::default(), true)
                .await;

        assert_eq!(result.unwrap_err(), CoreError::OriginBlocked);
    }

    #[tokio::test]
    async fn unrecognized_host_pauses_for_confirmation_then_opens_when_confirmed() {
        let pool = test_pool().await;
        // "other" ATS whose apply_url host doesn't match its own declared careers origin.
        let job_id = seed_job(
            &pool,
            "other",
            "https://careers.not-the-declared-domain.example/jobs/1",
            "https://acme.example",
            "new",
        )
        .await;

        let (first, url) = open_verified_application_impl(
            &pool,
            &job_id,
            None,
            ContextPackInput::default(),
            false,
        )
        .await
        .unwrap();
        assert!(!first.opened);
        assert!(first.needs_confirmation);
        assert_eq!(
            first.pending_host.as_deref(),
            Some("careers.not-the-declared-domain.example")
        );
        assert!(url.is_none());
        assert!(
            repo::get_application_by_job_id(&pool, &job_id)
                .await
                .unwrap()
                .is_none()
        );

        let (second, url2) =
            open_verified_application_impl(&pool, &job_id, None, ContextPackInput::default(), true)
                .await
                .unwrap();
        assert!(second.opened);
        let session = second.session.unwrap();
        assert_eq!(session.host_status, "user_confirmed_unverified");
        assert!(url2.is_some());
    }
}
