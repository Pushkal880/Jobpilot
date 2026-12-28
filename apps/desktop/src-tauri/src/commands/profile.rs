use job_core::models::profile::CandidateProfile;
use job_core::security::redaction::CoreError;
use tauri::{Manager, State};

use crate::db::repo;
use crate::resume::pdf_parser::{self, ResumeExtractionPreview};
use crate::state::AppState;

pub async fn profile_get_impl(state: &AppState) -> Result<Option<CandidateProfile>, CoreError> {
    let Some(user) = repo::get_user(&state.pool)
        .await
        .map_err(|_| CoreError::CryptoFailure)?
    else {
        return Ok(None);
    };
    let json = repo::get_profile_json(&state.pool, &user.id)
        .await
        .map_err(|_| CoreError::CryptoFailure)?;
    match json {
        Some(j) => serde_json::from_str(&j)
            .map(Some)
            .map_err(|_| CoreError::CryptoFailure),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn profile_get(
    state: State<'_, AppState>,
) -> Result<Option<CandidateProfile>, CoreError> {
    profile_get_impl(&state).await
}

/// Persist the canonical profile. The caller (UI) is responsible for only sending values
/// the user has confirmed — this command does not itself enforce `needs_review` transitions.
pub async fn profile_save_impl(
    state: &AppState,
    profile: CandidateProfile,
) -> Result<(), CoreError> {
    let user = repo::get_user(&state.pool)
        .await
        .map_err(|_| CoreError::CryptoFailure)?
        .ok_or(CoreError::InvalidInput)?;
    let json = serde_json::to_string(&profile).map_err(|_| CoreError::InvalidInput)?;
    repo::upsert_profile_json(&state.pool, &user.id, &json)
        .await
        .map_err(|_| CoreError::CryptoFailure)
}

#[tauri::command]
pub async fn profile_save(
    state: State<'_, AppState>,
    profile: CandidateProfile,
) -> Result<(), CoreError> {
    profile_save_impl(&state, profile).await
}

/// Extract candidate values from a local PDF for review. Returns a preview DTO only —
/// nothing here mutates the saved profile; the user must confirm each value first.
pub fn profile_import_pdf_preview_impl(
    dll_path: &std::path::Path,
    pdf_path: &str,
) -> Result<ResumeExtractionPreview, CoreError> {
    let pdfium = pdf_parser::load_pdfium(dll_path)?;
    let text = pdf_parser::extract_layout_sorted_text(&pdfium, std::path::Path::new(pdf_path))?;
    Ok(pdf_parser::parse_resume_candidates(&text))
}

#[tauri::command]
pub async fn profile_import_pdf_preview(
    app_handle: tauri::AppHandle,
    pdf_path: String,
) -> Result<ResumeExtractionPreview, CoreError> {
    let dll_path = app_handle
        .path()
        .resolve("resources/pdfium.dll", tauri::path::BaseDirectory::Resource)
        .map_err(|_| CoreError::CryptoFailure)?;
    profile_import_pdf_preview_impl(&dll_path, &pdf_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use job_core::models::profile::{JobPreferences, ReviewStatus, WorkAuthorization};

    async fn test_state() -> AppState {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let pool = crate::db::init_pool_at(&path).await.unwrap();
        std::mem::forget(dir);
        AppState::new(pool, false).await
    }

    fn sample_profile(user_id: uuid::Uuid) -> CandidateProfile {
        CandidateProfile {
            id: user_id,
            full_name: "Jane Doe".to_string(),
            email: "jane@example.com".to_string(),
            phone: None,
            education: vec![],
            experience: vec![],
            projects: vec![],
            preferences: JobPreferences {
                desired_titles: vec!["Software Engineer".to_string()],
                desired_locations: vec![],
                remote_ok: true,
                excluded_locations: vec![],
                excluded_companies: vec![],
                min_salary: None,
            },
            work_authorization: WorkAuthorization {
                requires_sponsorship: false,
                authorized_countries: vec!["US".to_string()],
                visa_status: None,
                review_status: ReviewStatus::Confirmed,
            },
            answer_bank: vec![],
            resume_variants: vec![],
            updated_at: chrono::Utc::now(),
        }
    }

    #[tokio::test]
    async fn save_then_get_round_trips_profile() {
        let _guard = crate::commands::test_support::KEYRING_TEST_LOCK
            .lock()
            .unwrap();
        let state = test_state().await;
        crate::commands::auth::auth_sign_up_impl(
            &state,
            "correct horse battery staple".to_string(),
        )
        .await
        .unwrap();

        let profile = sample_profile(uuid::Uuid::new_v4());
        profile_save_impl(&state, profile.clone()).await.unwrap();

        let loaded = profile_get_impl(&state)
            .await
            .unwrap()
            .expect("profile should exist");
        assert_eq!(loaded.full_name, profile.full_name);
        assert_eq!(loaded.email, profile.email);

        let _ = crate::vault::os_keyring::delete_wrapped_dek();
    }

    #[tokio::test]
    async fn get_returns_none_before_any_save() {
        let _guard = crate::commands::test_support::KEYRING_TEST_LOCK
            .lock()
            .unwrap();
        let state = test_state().await;
        crate::commands::auth::auth_sign_up_impl(
            &state,
            "correct horse battery staple".to_string(),
        )
        .await
        .unwrap();

        let loaded = profile_get_impl(&state).await.unwrap();
        assert!(loaded.is_none());

        let _ = crate::vault::os_keyring::delete_wrapped_dek();
    }

    #[test]
    fn pdf_preview_extracts_from_real_resume_and_flags_needs_review() {
        let dll_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("pdfium.dll");
        let preview = profile_import_pdf_preview_impl(
            &dll_path,
            "C:\\Dev\\job_assistant\\Resume_TPBIT-BTECH10734231789699780.pdf",
        )
        .unwrap();
        assert!(!preview.emails.is_empty());
        assert!(preview.emails.iter().all(|c| c.needs_review));
    }
}
