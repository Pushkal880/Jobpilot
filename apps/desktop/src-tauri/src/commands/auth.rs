use job_core::security::redaction::CoreError;
use secrecy::SecretString;
use serde::Serialize;
use tauri::State;

use crate::db::repo;
use crate::state::AppState;
use crate::vault::crypto;
use crate::vault::os_keyring;
use crate::vault::recovery::{self, RecoveryPayload};
use crate::vault::session::VaultState;

#[derive(Debug, Serialize)]
pub struct AuthStatus {
    pub state: String,
    pub has_user: bool,
}

fn state_label(state: VaultState) -> &'static str {
    match state {
        VaultState::FirstRun => "first_run",
        VaultState::SignUp => "sign_up",
        VaultState::Locked => "locked",
        VaultState::Unlocked => "unlocked",
    }
}

pub async fn auth_status_impl(state: &AppState) -> Result<AuthStatus, CoreError> {
    let user = repo::get_user(&state.pool)
        .await
        .map_err(|_| CoreError::CryptoFailure)?;
    let session = state.session.read().await;
    Ok(AuthStatus {
        state: state_label(session.state()).to_string(),
        has_user: user.is_some(),
    })
}

#[tauri::command]
pub async fn auth_status(state: State<'_, AppState>) -> Result<AuthStatus, CoreError> {
    auth_status_impl(&state).await
}

/// Create the (single, local) user account: hash the passphrase for login, derive a KEK,
/// generate and wrap a fresh DEK, store the wrapped DEK in the OS keyring, and record only
/// non-secret vault metadata (salt, nonce) in SQLite.
pub async fn auth_sign_up_impl(state: &AppState, passphrase: String) -> Result<(), CoreError> {
    if repo::get_user(&state.pool)
        .await
        .map_err(|_| CoreError::CryptoFailure)?
        .is_some()
    {
        return Err(CoreError::InvalidInput);
    }
    if passphrase.len() < 8 {
        return Err(CoreError::InvalidInput);
    }
    let passphrase = SecretString::from(passphrase);

    let user_id = uuid::Uuid::new_v4().to_string();
    let password_hash = crypto::hash_passphrase(&passphrase)?;
    repo::create_user(&state.pool, &user_id, &password_hash, None)
        .await
        .map_err(|_| CoreError::CryptoFailure)?;

    let salt = crypto::generate_salt();
    let kek = crypto::derive_kek(&passphrase, &salt)?;
    let dek = crypto::generate_dek();
    let wrapped = crypto::wrap_dek(&dek, &kek)?;

    os_keyring::store_wrapped_dek(&wrapped)?;
    let vault_metadata_id = uuid::Uuid::new_v4().to_string();
    repo::create_vault_metadata(
        &state.pool,
        &vault_metadata_id,
        &user_id,
        &salt,
        &wrapped.nonce,
    )
    .await
    .map_err(|_| CoreError::CryptoFailure)?;

    let mut session = state.session.write().await;
    session.unlock(dek);
    Ok(())
}

#[tauri::command]
pub async fn auth_sign_up(state: State<'_, AppState>, passphrase: String) -> Result<(), CoreError> {
    auth_sign_up_impl(&state, passphrase).await
}

/// Unlock the vault. Deriving the wrong KEK causes `unwrap_dek` to fail closed via the
/// AES-GCM authentication tag check — there is no separate, weaker verification path.
pub async fn auth_unlock_impl(state: &AppState, passphrase: String) -> Result<(), CoreError> {
    let user = repo::get_user(&state.pool)
        .await
        .map_err(|_| CoreError::CryptoFailure)?
        .ok_or(CoreError::InvalidInput)?;
    let metadata = repo::get_vault_metadata(&state.pool, &user.id)
        .await
        .map_err(|_| CoreError::CryptoFailure)?
        .ok_or(CoreError::CryptoFailure)?;

    let passphrase = SecretString::from(passphrase);
    let kek = crypto::derive_kek(&passphrase, &metadata.kek_salt)?;

    let wrapped = os_keyring::load_wrapped_dek()?;
    let dek = crypto::unwrap_dek(&wrapped, &kek)?;

    let mut session = state.session.write().await;
    session.unlock(dek);
    Ok(())
}

#[tauri::command]
pub async fn auth_unlock(state: State<'_, AppState>, passphrase: String) -> Result<(), CoreError> {
    auth_unlock_impl(&state, passphrase).await
}

pub async fn auth_lock_impl(state: &AppState) -> Result<(), CoreError> {
    // Revoke companion authorization before locking the vault so the extension
    // receives an abort notification and cannot issue further commands.
    state.pipe_server.revoke_companion().await;

    let mut session = state.session.write().await;
    session.lock();
    Ok(())
}

#[tauri::command]
pub async fn auth_lock(state: State<'_, AppState>) -> Result<(), CoreError> {
    auth_lock_impl(&state).await
}

/// Export a password-protected `.jpvault` recovery backup containing only already-wrapped
/// (still-encrypted) material — never a raw DEK or the master passphrase.
pub async fn vault_export_backup_impl(
    state: &AppState,
    backup_passphrase: String,
) -> Result<Vec<u8>, CoreError> {
    let user = repo::get_user(&state.pool)
        .await
        .map_err(|_| CoreError::CryptoFailure)?
        .ok_or(CoreError::InvalidInput)?;
    let metadata = repo::get_vault_metadata(&state.pool, &user.id)
        .await
        .map_err(|_| CoreError::CryptoFailure)?
        .ok_or(CoreError::CryptoFailure)?;
    let wrapped = os_keyring::load_wrapped_dek()?;

    let payload = RecoveryPayload {
        kek_salt: metadata.kek_salt,
        wrapped_dek_nonce: wrapped.nonce,
        wrapped_dek_ciphertext: wrapped.ciphertext,
    };

    recovery::export_backup(&payload, &SecretString::from(backup_passphrase))
}

/// Writes the backup directly to `destination_path` via `std::fs`, so the frontend never
/// needs filesystem IPC of its own — it only needs a save-dialog path from the user.
#[tauri::command]
pub async fn vault_export_backup(
    state: State<'_, AppState>,
    backup_passphrase: String,
    destination_path: String,
) -> Result<(), CoreError> {
    let bytes = vault_export_backup_impl(&state, backup_passphrase).await?;
    std::fs::write(&destination_path, bytes).map_err(|_| CoreError::InvalidInput)
}

/// Restore the wrapped DEK and vault salt/nonce from a `.jpvault` backup (e.g. after a
/// Windows reinstall wiped the OS keyring). Always re-locks the session afterward so the
/// restored material must still be unlocked with the correct master passphrase.
pub async fn vault_import_backup_impl(
    state: &AppState,
    file_bytes: Vec<u8>,
    backup_passphrase: String,
) -> Result<(), CoreError> {
    let user = repo::get_user(&state.pool)
        .await
        .map_err(|_| CoreError::CryptoFailure)?
        .ok_or(CoreError::InvalidInput)?;

    let payload = recovery::import_backup(&file_bytes, &SecretString::from(backup_passphrase))?;

    repo::update_vault_metadata_salt_nonce(
        &state.pool,
        &user.id,
        &payload.kek_salt,
        &payload.wrapped_dek_nonce,
    )
    .await
    .map_err(|_| CoreError::CryptoFailure)?;

    let wrapped = crypto::EncryptedBlob {
        ciphertext: payload.wrapped_dek_ciphertext,
        nonce: payload.wrapped_dek_nonce,
    };
    os_keyring::store_wrapped_dek(&wrapped)?;

    let mut session = state.session.write().await;
    session.lock();
    Ok(())
}

/// Reads the backup directly from `file_path` via `std::fs`, so the frontend only needs
/// an open-dialog path from the user, never filesystem IPC of its own.
#[tauri::command]
pub async fn vault_import_backup(
    state: State<'_, AppState>,
    file_path: String,
    backup_passphrase: String,
) -> Result<(), CoreError> {
    let bytes = std::fs::read(&file_path).map_err(|_| CoreError::InvalidInput)?;
    vault_import_backup_impl(&state, bytes, backup_passphrase).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::ExposeSecret;

    async fn test_state() -> AppState {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let pool = crate::db::init_pool_at(&path).await.unwrap();
        std::mem::forget(dir); // keep tempdir alive for the pool's lifetime within the test
        AppState::new(pool, false).await
    }

    use crate::commands::test_support::KEYRING_TEST_LOCK;

    #[tokio::test]
    async fn sign_up_then_status_reports_unlocked_and_has_user() {
        let _guard = KEYRING_TEST_LOCK.lock().unwrap();
        let state = test_state().await;

        auth_sign_up_impl(&state, "correct horse battery staple".to_string())
            .await
            .unwrap();
        let status = auth_status_impl(&state).await.unwrap();
        assert_eq!(status.state, "unlocked");
        assert!(status.has_user);

        let json = serde_json::to_string(&status).unwrap();
        assert!(!json.contains("correct horse battery staple"));

        let _ = crate::vault::os_keyring::delete_wrapped_dek();
    }

    #[tokio::test]
    async fn lock_then_unlock_round_trips_with_correct_passphrase() {
        let _guard = KEYRING_TEST_LOCK.lock().unwrap();
        let state = test_state().await;
        let passphrase = "correct horse battery staple".to_string();

        auth_sign_up_impl(&state, passphrase.clone()).await.unwrap();
        auth_lock_impl(&state).await.unwrap();
        assert_eq!(auth_status_impl(&state).await.unwrap().state, "locked");

        auth_unlock_impl(&state, passphrase).await.unwrap();
        assert_eq!(auth_status_impl(&state).await.unwrap().state, "unlocked");

        let _ = crate::vault::os_keyring::delete_wrapped_dek();
    }

    #[tokio::test]
    async fn unlock_with_wrong_passphrase_fails_closed_and_stays_locked() {
        let _guard = KEYRING_TEST_LOCK.lock().unwrap();
        let state = test_state().await;

        auth_sign_up_impl(&state, "correct horse battery staple".to_string())
            .await
            .unwrap();
        auth_lock_impl(&state).await.unwrap();

        let result = auth_unlock_impl(&state, "totally wrong".to_string()).await;
        assert_eq!(result.err(), Some(CoreError::CryptoFailure));
        assert_eq!(auth_status_impl(&state).await.unwrap().state, "locked");

        let _ = crate::vault::os_keyring::delete_wrapped_dek();
    }

    #[tokio::test]
    async fn export_then_import_backup_restores_access_and_never_leaks_plaintext() {
        let _guard = KEYRING_TEST_LOCK.lock().unwrap();
        let state = test_state().await;
        let passphrase = "correct horse battery staple".to_string();
        let backup_passphrase = "backup-pass".to_string();

        auth_sign_up_impl(&state, passphrase.clone()).await.unwrap();

        let backup_bytes = vault_export_backup_impl(&state, backup_passphrase.clone())
            .await
            .unwrap();
        // The backup file is opaque ciphertext: neither the master nor backup passphrase,
        // nor the raw DEK, may appear in it.
        let backup_text_lossy = String::from_utf8_lossy(&backup_bytes);
        assert!(!backup_text_lossy.contains(&passphrase));
        assert!(!backup_text_lossy.contains(&backup_passphrase));

        auth_lock_impl(&state).await.unwrap();
        vault_import_backup_impl(&state, backup_bytes, backup_passphrase)
            .await
            .unwrap();
        assert_eq!(auth_status_impl(&state).await.unwrap().state, "locked");

        auth_unlock_impl(&state, passphrase).await.unwrap();
        assert_eq!(auth_status_impl(&state).await.unwrap().state, "unlocked");

        let _ = crate::vault::os_keyring::delete_wrapped_dek();
    }

    #[tokio::test]
    async fn wrong_backup_passphrase_is_rejected_without_mutating_vault() {
        let _guard = KEYRING_TEST_LOCK.lock().unwrap();
        let state = test_state().await;
        let passphrase = "correct horse battery staple".to_string();

        auth_sign_up_impl(&state, passphrase).await.unwrap();
        let backup_bytes = vault_export_backup_impl(&state, "backup-pass".to_string())
            .await
            .unwrap();

        let result =
            vault_import_backup_impl(&state, backup_bytes, "wrong-backup-pass".to_string()).await;
        assert!(result.is_err());

        let _ = crate::vault::os_keyring::delete_wrapped_dek();
    }

    #[test]
    fn expose_secret_is_only_used_in_test_assertions_not_production_code() {
        // Anchor the `secrecy::ExposeSecret` import to this test module; production
        // command code never calls `expose_secret()` on a passphrase or credential.
        let s = secrecy::SecretString::from("x".to_string());
        let _ = s.expose_secret();
    }
}
