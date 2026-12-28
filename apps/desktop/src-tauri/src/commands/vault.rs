use job_core::security::origin_policy;
use job_core::security::redaction::CoreError;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::db::repo;
use crate::state::AppState;
use crate::vault::crypto;

/// Company name, tenant origin, last-used time, and redacted status only — never a
/// stored password, even in redacted form.
#[derive(Debug, Serialize)]
pub struct CredentialMetadata {
    pub id: String,
    pub company_id: String,
    pub company_name: String,
    pub canonical_tenant_origin: String,
    pub allowed_sso_origins: Vec<String>,
    pub last_result: String,
    pub updated_at: String,
}

pub async fn vault_list_metadata_impl(
    state: &AppState,
) -> Result<Vec<CredentialMetadata>, CoreError> {
    {
        let session = state.session.read().await;
        session.with_dek(|_| ())?;
    }
    let rows = repo::list_credentials(&state.pool)
        .await
        .map_err(|_| CoreError::CryptoFailure)?;
    Ok(rows
        .into_iter()
        .map(|r| CredentialMetadata {
            id: r.id,
            company_id: r.company_id,
            company_name: r.company_name,
            canonical_tenant_origin: r.canonical_tenant_origin,
            allowed_sso_origins: serde_json::from_str(&r.allowed_sso_origins_json)
                .unwrap_or_default(),
            last_result: r.last_result,
            updated_at: r.updated_at,
        })
        .collect())
}

#[tauri::command]
pub async fn vault_list_metadata(
    state: State<'_, AppState>,
) -> Result<Vec<CredentialMetadata>, CoreError> {
    vault_list_metadata_impl(&state).await
}

#[derive(Debug, Deserialize)]
pub struct UpsertCredentialInput {
    pub credential_id: Option<String>,
    pub company_name: String,
    pub canonical_tenant_origin: String,
    pub allowed_sso_origins: Vec<String>,
    pub username: String,
    pub password: String,
}

/// Accepts plaintext only long enough, inside this command's Rust stack frame, to encrypt
/// it under the unlocked vault's DEK. The response (`Result<(), CoreError>`) never carries
/// a credential value back to TypeScript.
pub async fn vault_upsert_credential_impl(
    state: &AppState,
    input: UpsertCredentialInput,
) -> Result<(), CoreError> {
    let dek = {
        let session = state.session.read().await;
        session.with_dek(|dek| *dek)?
    };

    origin_policy::validate_workday_origins(
        &input.canonical_tenant_origin,
        &input.allowed_sso_origins,
    )?;

    let company_id = repo::ensure_company(
        &state.pool,
        &input.company_name,
        "workday",
        &input.canonical_tenant_origin,
    )
    .await
    .map_err(|_| CoreError::CryptoFailure)?;

    let credential_id = input
        .credential_id
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let aad =
        crypto::build_credential_aad(&credential_id, &company_id, &input.canonical_tenant_origin);

    let username_nonce = {
        use aes_gcm::Aes256Gcm;
        use aes_gcm::aead::{AeadCore, OsRng};
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let mut bytes = [0u8; crypto::NONCE_LEN];
        bytes.copy_from_slice(nonce.as_slice());
        bytes
    };
    let password_nonce = crypto::derive_secondary_nonce(&username_nonce, b"password");

    let encrypted_username = crypto::encrypt_with_explicit_nonce(
        &dek,
        input.username.as_bytes(),
        &aad,
        &username_nonce,
    )?;
    let encrypted_password = crypto::encrypt_with_explicit_nonce(
        &dek,
        input.password.as_bytes(),
        &aad,
        &password_nonce,
    )?;

    let allowed_sso_origins_json =
        serde_json::to_string(&input.allowed_sso_origins).map_err(|_| CoreError::InvalidInput)?;

    repo::upsert_credential(
        &state.pool,
        &credential_id,
        &company_id,
        &encrypted_username.ciphertext,
        &encrypted_password.ciphertext,
        &username_nonce,
        &crypto::aad_hash(&aad),
        &input.canonical_tenant_origin,
        &allowed_sso_origins_json,
    )
    .await
    .map_err(|_| CoreError::CryptoFailure)
}

#[tauri::command]
pub async fn vault_upsert_credential(
    state: State<'_, AppState>,
    input: UpsertCredentialInput,
) -> Result<(), CoreError> {
    vault_upsert_credential_impl(&state, input).await
}

/// Deletion needs no plaintext or DEK access, so it is permitted regardless of lock state.
pub async fn vault_delete_credential_impl(
    state: &AppState,
    credential_id: String,
) -> Result<(), CoreError> {
    repo::delete_credential(&state.pool, &credential_id)
        .await
        .map_err(|_| CoreError::CryptoFailure)
}

#[tauri::command]
pub async fn vault_delete_credential(
    state: State<'_, AppState>,
    credential_id: String,
) -> Result<(), CoreError> {
    vault_delete_credential_impl(&state, credential_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::test_support::KEYRING_TEST_LOCK;

    async fn test_state() -> AppState {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let pool = crate::db::init_pool_at(&path).await.unwrap();
        std::mem::forget(dir);
        AppState::new(pool, false).await
    }

    fn sample_input() -> UpsertCredentialInput {
        UpsertCredentialInput {
            credential_id: None,
            company_name: "Acme Corp".to_string(),
            canonical_tenant_origin: "https://acme.myworkdayjobs.com/careers".to_string(),
            allowed_sso_origins: vec!["https://acme.workday.com/sso".to_string()],
            username: "jane.doe".to_string(),
            password: "hunter2-super-secret".to_string(),
        }
    }

    #[tokio::test]
    async fn upsert_and_list_while_locked_fails_closed() {
        let _guard = KEYRING_TEST_LOCK.lock().unwrap();
        let state = test_state().await;
        crate::commands::auth::auth_sign_up_impl(
            &state,
            "correct horse battery staple".to_string(),
        )
        .await
        .unwrap();
        crate::commands::auth::auth_lock_impl(&state).await.unwrap();

        let upsert_result = vault_upsert_credential_impl(&state, sample_input()).await;
        assert_eq!(upsert_result.err(), Some(CoreError::Locked));

        let list_result = vault_list_metadata_impl(&state).await;
        assert_eq!(list_result.err(), Some(CoreError::Locked));

        let _ = crate::vault::os_keyring::delete_wrapped_dek();
    }

    #[tokio::test]
    async fn upsert_and_list_while_unlocked_succeeds_and_never_leaks_plaintext_password() {
        let _guard = KEYRING_TEST_LOCK.lock().unwrap();
        let state = test_state().await;
        crate::commands::auth::auth_sign_up_impl(
            &state,
            "correct horse battery staple".to_string(),
        )
        .await
        .unwrap();

        vault_upsert_credential_impl(&state, sample_input())
            .await
            .unwrap();

        let list = vault_list_metadata_impl(&state).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].company_name, "Acme Corp");

        let json = serde_json::to_string(&list).unwrap();
        assert!(!json.contains("hunter2-super-secret"));
        assert!(!json.contains("jane.doe"));

        let _ = crate::vault::os_keyring::delete_wrapped_dek();
    }

    #[tokio::test]
    async fn upsert_rejects_non_workday_origin() {
        let _guard = KEYRING_TEST_LOCK.lock().unwrap();
        let state = test_state().await;
        crate::commands::auth::auth_sign_up_impl(
            &state,
            "correct horse battery staple".to_string(),
        )
        .await
        .unwrap();

        let mut input = sample_input();
        input.canonical_tenant_origin = "https://not-workday-at-all.com/careers".to_string();

        let result = vault_upsert_credential_impl(&state, input).await;
        assert_eq!(result.err(), Some(CoreError::OriginBlocked));

        let _ = crate::vault::os_keyring::delete_wrapped_dek();
    }

    #[tokio::test]
    async fn delete_credential_works_even_while_locked() {
        let _guard = KEYRING_TEST_LOCK.lock().unwrap();
        let state = test_state().await;
        crate::commands::auth::auth_sign_up_impl(
            &state,
            "correct horse battery staple".to_string(),
        )
        .await
        .unwrap();
        vault_upsert_credential_impl(&state, sample_input())
            .await
            .unwrap();
        let credential_id = vault_list_metadata_impl(&state).await.unwrap()[0]
            .id
            .clone();

        crate::commands::auth::auth_lock_impl(&state).await.unwrap();
        vault_delete_credential_impl(&state, credential_id)
            .await
            .unwrap();

        crate::commands::auth::auth_unlock_impl(&state, "correct horse battery staple".to_string())
            .await
            .unwrap();
        let list = vault_list_metadata_impl(&state).await.unwrap();
        assert!(list.is_empty());

        let _ = crate::vault::os_keyring::delete_wrapped_dek();
    }
}
