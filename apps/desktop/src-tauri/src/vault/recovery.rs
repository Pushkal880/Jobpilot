use job_core::security::redaction::CoreError;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};

use super::crypto::{self, DEK_LEN, EncryptedBlob, NONCE_LEN};

const FORMAT_VERSION: u8 = 1;
const SALT_LEN: usize = 16;

/// Everything needed to restore the vault's wrapped DEK after a Windows reinstall
/// wipes the OS keyring. Contains only already-encrypted material — never a raw DEK.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryPayload {
    pub kek_salt: Vec<u8>,
    pub wrapped_dek_nonce: [u8; NONCE_LEN],
    pub wrapped_dek_ciphertext: Vec<u8>,
}

/// Encode `payload` as a password-protected `.jpvault` file: a fresh salt and nonce,
/// an Argon2id-derived backup key, and an AES-256-GCM envelope around the JSON payload.
/// `[version:1][salt:16][nonce:12][ciphertext:..]`.
pub fn export_backup(
    payload: &RecoveryPayload,
    backup_passphrase: &SecretString,
) -> Result<Vec<u8>, CoreError> {
    let plaintext = serde_json::to_vec(payload).map_err(|_| CoreError::InvalidInput)?;

    let salt = crypto::generate_salt();
    let backup_key = crypto::derive_kek(backup_passphrase, &salt)?;
    let blob = encrypt_payload(&backup_key, &plaintext)?;

    let mut out = Vec::with_capacity(1 + SALT_LEN + NONCE_LEN + blob.ciphertext.len());
    out.push(FORMAT_VERSION);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&blob.nonce);
    out.extend_from_slice(&blob.ciphertext);
    Ok(out)
}

/// Decode a `.jpvault` file produced by [`export_backup`]. Fails closed on a wrong
/// backup passphrase, truncated file, or tampered ciphertext.
pub fn import_backup(
    bytes: &[u8],
    backup_passphrase: &SecretString,
) -> Result<RecoveryPayload, CoreError> {
    if bytes.len() < 1 + SALT_LEN + NONCE_LEN {
        return Err(CoreError::InvalidInput);
    }
    if bytes[0] != FORMAT_VERSION {
        return Err(CoreError::InvalidInput);
    }

    let salt = &bytes[1..1 + SALT_LEN];
    let nonce_start = 1 + SALT_LEN;
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&bytes[nonce_start..nonce_start + NONCE_LEN]);
    let ciphertext = bytes[nonce_start + NONCE_LEN..].to_vec();

    let backup_key = crypto::derive_kek(backup_passphrase, salt)?;
    let plaintext = decrypt_payload(&backup_key, &EncryptedBlob { ciphertext, nonce })?;

    serde_json::from_slice(&plaintext).map_err(|_| CoreError::CryptoFailure)
}

fn encrypt_payload(key: &[u8; DEK_LEN], plaintext: &[u8]) -> Result<EncryptedBlob, CoreError> {
    crypto::encrypt_bytes(key, plaintext, b"jobpilot-recovery-backup-v1")
}

fn decrypt_payload(key: &[u8; DEK_LEN], blob: &EncryptedBlob) -> Result<Vec<u8>, CoreError> {
    let plaintext = crypto::decrypt_bytes(key, blob, b"jobpilot-recovery-backup-v1")?;
    Ok(plaintext.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_payload() -> RecoveryPayload {
        RecoveryPayload {
            kek_salt: crypto::generate_salt().to_vec(),
            wrapped_dek_nonce: [7u8; NONCE_LEN],
            wrapped_dek_ciphertext: vec![1, 2, 3, 4, 5, 6, 7, 8],
        }
    }

    #[test]
    fn export_then_import_round_trips() {
        let payload = sample_payload();
        let passphrase = SecretString::from("backup-passphrase".to_string());

        let file_bytes = export_backup(&payload, &passphrase).unwrap();
        let restored = import_backup(&file_bytes, &passphrase).unwrap();

        assert_eq!(restored.kek_salt, payload.kek_salt);
        assert_eq!(restored.wrapped_dek_nonce, payload.wrapped_dek_nonce);
        assert_eq!(
            restored.wrapped_dek_ciphertext,
            payload.wrapped_dek_ciphertext
        );
    }

    #[test]
    fn wrong_backup_passphrase_fails_closed() {
        let payload = sample_payload();
        let passphrase = SecretString::from("backup-passphrase".to_string());
        let wrong = SecretString::from("wrong-passphrase".to_string());

        let file_bytes = export_backup(&payload, &passphrase).unwrap();
        let result = import_backup(&file_bytes, &wrong);
        assert_eq!(result.err(), Some(CoreError::CryptoFailure));
    }

    #[test]
    fn tampered_backup_file_fails_closed() {
        let payload = sample_payload();
        let passphrase = SecretString::from("backup-passphrase".to_string());

        let mut file_bytes = export_backup(&payload, &passphrase).unwrap();
        let last = file_bytes.len() - 1;
        file_bytes[last] ^= 0xFF;

        let result = import_backup(&file_bytes, &passphrase);
        assert!(result.is_err());
    }

    #[test]
    fn truncated_file_is_rejected() {
        let passphrase = SecretString::from("backup-passphrase".to_string());
        let result = import_backup(&[1, 2, 3], &passphrase);
        assert_eq!(result.err(), Some(CoreError::InvalidInput));
    }
}
