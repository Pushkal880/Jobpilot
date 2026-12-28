use job_core::security::redaction::CoreError;
use keyring::Entry;

use super::crypto::{EncryptedBlob, NONCE_LEN};

const SERVICE: &str = "JobPilot";
const ENTRY_NAME: &str = "vault_dek";

#[cfg(not(test))]
fn entry() -> Result<Entry, CoreError> {
    Entry::new(SERVICE, ENTRY_NAME).map_err(|_| CoreError::CryptoFailure)
}

/// Tests must NEVER touch the real `SERVICE`/`ENTRY_NAME` credential: doing so once
/// clobbered (and then deleted) a real user's production wrapped DEK when `cargo test
/// --workspace` ran, locking them out of their own vault. Tests get an isolated entry name.
#[cfg(test)]
fn entry() -> Result<Entry, CoreError> {
    Entry::new(SERVICE, "vault_dek_TEST_ONLY_DO_NOT_USE_IN_PROD")
        .map_err(|_| CoreError::CryptoFailure)
}

/// Serialize a wrapped-DEK blob as `nonce || ciphertext` for storage in a single
/// OS keyring entry. Well under Windows Credential Manager's 2,560-byte blob limit.
fn serialize(blob: &EncryptedBlob) -> Vec<u8> {
    let mut out = Vec::with_capacity(NONCE_LEN + blob.ciphertext.len());
    out.extend_from_slice(&blob.nonce);
    out.extend_from_slice(&blob.ciphertext);
    out
}

fn deserialize(bytes: &[u8]) -> Result<EncryptedBlob, CoreError> {
    if bytes.len() < NONCE_LEN {
        return Err(CoreError::CryptoFailure);
    }
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&bytes[..NONCE_LEN]);
    Ok(EncryptedBlob {
        ciphertext: bytes[NONCE_LEN..].to_vec(),
        nonce,
    })
}

/// Store the wrapped DEK in the OS keyring (Windows Credential Manager via `keyring`'s
/// native backend). No other secret is ever written here.
pub fn store_wrapped_dek(blob: &EncryptedBlob) -> Result<(), CoreError> {
    let entry = entry()?;
    entry
        .set_secret(&serialize(blob))
        .map_err(|_| CoreError::CryptoFailure)
}

/// Retrieve the wrapped DEK from the OS keyring.
pub fn load_wrapped_dek() -> Result<EncryptedBlob, CoreError> {
    let entry = entry()?;
    let bytes = entry.get_secret().map_err(|_| CoreError::CryptoFailure)?;
    deserialize(&bytes)
}

/// Remove the wrapped DEK from the OS keyring (used by recovery/reset flows).
pub fn delete_wrapped_dek() -> Result<(), CoreError> {
    let entry = entry()?;
    entry
        .delete_credential()
        .map_err(|_| CoreError::CryptoFailure)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::crypto;

    // These tests touch the real OS keyring (there is no in-process fake backend for
    // `keyring` on Windows), so they run serially and clean up after themselves.
    #[test]
    fn round_trips_a_wrapped_dek() {
        let dek = crypto::generate_dek();
        let kek = crypto::derive_kek(
            &secrecy::SecretString::from("test-passphrase".to_string()),
            &crypto::generate_salt(),
        )
        .unwrap();
        let wrapped = crypto::wrap_dek(&dek, &kek).unwrap();

        store_wrapped_dek(&wrapped).expect("store should succeed");
        let loaded = load_wrapped_dek().expect("load should succeed");
        assert_eq!(loaded.nonce, wrapped.nonce);
        assert_eq!(loaded.ciphertext, wrapped.ciphertext);

        delete_wrapped_dek().expect("cleanup delete should succeed");
    }
}
