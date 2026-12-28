use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng as AesOsRng, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use job_core::security::redaction::CoreError;
use rand::RngCore;
use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

pub const DEK_LEN: usize = 32;
pub const NONCE_LEN: usize = 12;

/// A ciphertext/nonce pair produced by AES-256-GCM. The ciphertext includes the
/// authentication tag (RustCrypto's convention); neither field is secret on its own.
#[derive(Debug, Clone)]
pub struct EncryptedBlob {
    pub ciphertext: Vec<u8>,
    pub nonce: [u8; NONCE_LEN],
}

/// Generate a random salt for Argon2id KEK derivation.
pub fn generate_salt() -> [u8; 16] {
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    salt
}

/// Hash a passphrase into a self-contained PHC string (used only for the local
/// sign-up/login record; the vault's real authentication gate is the DEK unwrap below).
pub fn hash_passphrase(passphrase: &SecretString) -> Result<String, CoreError> {
    let salt = SaltString::generate(&mut rand::rngs::OsRng);
    let argon2 = Argon2::default();
    let hash = argon2
        .hash_password(passphrase.expose_secret().as_bytes(), &salt)
        .map_err(|_| CoreError::CryptoFailure)?;
    Ok(hash.to_string())
}

/// Verify a passphrase against a stored PHC hash. Never panics or leaks timing-sensitive
/// details beyond what `argon2`'s constant-time comparison already provides.
pub fn verify_passphrase(passphrase: &SecretString, stored_hash: &str) -> Result<bool, CoreError> {
    let parsed_hash = PasswordHash::new(stored_hash).map_err(|_| CoreError::CryptoFailure)?;
    Ok(Argon2::default()
        .verify_password(passphrase.expose_secret().as_bytes(), &parsed_hash)
        .is_ok())
}

/// Derive a 32-byte Key-Encryption-Key from the master passphrase and a per-vault salt
/// using Argon2id. The result never leaves process memory except inside `Zeroizing`.
pub fn derive_kek(
    passphrase: &SecretString,
    salt: &[u8],
) -> Result<Zeroizing<[u8; DEK_LEN]>, CoreError> {
    let argon2 = Argon2::default();
    let mut output = Zeroizing::new([0u8; DEK_LEN]);
    argon2
        .hash_password_into(passphrase.expose_secret().as_bytes(), salt, output.as_mut())
        .map_err(|_| CoreError::CryptoFailure)?;
    Ok(output)
}

/// Generate a fresh, cryptographically random 32-byte Data-Encryption-Key.
pub fn generate_dek() -> Zeroizing<[u8; DEK_LEN]> {
    let mut dek = Zeroizing::new([0u8; DEK_LEN]);
    rand::thread_rng().fill_bytes(dek.as_mut());
    dek
}

fn encrypt_raw(
    key: &[u8; DEK_LEN],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<EncryptedBlob, CoreError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| CoreError::CryptoFailure)?;
    let nonce = Aes256Gcm::generate_nonce(&mut AesOsRng);
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CoreError::CryptoFailure)?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    nonce_bytes.copy_from_slice(nonce.as_slice());
    Ok(EncryptedBlob {
        ciphertext,
        nonce: nonce_bytes,
    })
}

fn decrypt_raw(
    key: &[u8; DEK_LEN],
    blob: &EncryptedBlob,
    aad: &[u8],
) -> Result<Zeroizing<Vec<u8>>, CoreError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| CoreError::CryptoFailure)?;
    let nonce = Nonce::from_slice(&blob.nonce);
    let plaintext = cipher
        .decrypt(
            nonce,
            Payload {
                msg: &blob.ciphertext,
                aad,
            },
        )
        .map_err(|_| CoreError::CryptoFailure)?;
    Ok(Zeroizing::new(plaintext))
}

/// Encrypt the DEK under the KEK, binding it to a fixed, non-secret context string.
pub fn wrap_dek(dek: &[u8; DEK_LEN], kek: &[u8; DEK_LEN]) -> Result<EncryptedBlob, CoreError> {
    encrypt_raw(kek, dek, b"jobpilot-dek-wrap-v1")
}

/// Decrypt the DEK. Fails closed (no fallback path) on wrong KEK or tampered ciphertext.
pub fn unwrap_dek(
    blob: &EncryptedBlob,
    kek: &[u8; DEK_LEN],
) -> Result<Zeroizing<[u8; DEK_LEN]>, CoreError> {
    let plaintext = decrypt_raw(kek, blob, b"jobpilot-dek-wrap-v1")?;
    if plaintext.len() != DEK_LEN {
        return Err(CoreError::CryptoFailure);
    }
    let mut dek = Zeroizing::new([0u8; DEK_LEN]);
    dek.copy_from_slice(&plaintext);
    Ok(dek)
}

/// Encrypt with a caller-supplied nonce instead of a freshly generated one. Used when a
/// single stored nonce must deterministically yield more than one nonce for the same key
/// (see [`derive_secondary_nonce`]) — callers remain responsible for never reusing a
/// (key, nonce) pair across two different plaintexts.
pub fn encrypt_with_explicit_nonce(
    key: &[u8; DEK_LEN],
    plaintext: &[u8],
    aad: &[u8],
    nonce: &[u8; NONCE_LEN],
) -> Result<EncryptedBlob, CoreError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| CoreError::CryptoFailure)?;
    let nonce_ga = Nonce::from_slice(nonce);
    let ciphertext = cipher
        .encrypt(
            nonce_ga,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CoreError::CryptoFailure)?;
    Ok(EncryptedBlob {
        ciphertext,
        nonce: *nonce,
    })
}

/// Deterministically derive a second, distinct nonce from a stored primary nonce, so a
/// single stored `nonce` column can safely back two ciphertexts under the same key
/// (e.g. a credential's username and password) without ever reusing a (key, nonce) pair.
pub fn derive_secondary_nonce(primary_nonce: &[u8; NONCE_LEN], context: &[u8]) -> [u8; NONCE_LEN] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(primary_nonce);
    hasher.update(context);
    let mut out = [0u8; NONCE_LEN];
    out.copy_from_slice(&hasher.finalize().as_bytes()[..NONCE_LEN]);
    out
}

/// Encrypt arbitrary bytes under `key` with the given AAD (used by the recovery
/// backup envelope, which encrypts a JSON payload rather than a single credential).
pub fn encrypt_bytes(
    key: &[u8; DEK_LEN],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<EncryptedBlob, CoreError> {
    encrypt_raw(key, plaintext, aad)
}

/// Decrypt arbitrary bytes under `key` with the given AAD.
pub fn decrypt_bytes(
    key: &[u8; DEK_LEN],
    blob: &EncryptedBlob,
    aad: &[u8],
) -> Result<Zeroizing<Vec<u8>>, CoreError> {
    decrypt_raw(key, blob, aad)
}

/// Build the AAD for a stored credential: binds the ciphertext to `credential_id`,
/// `company_id`, and the canonical tenant origin so swapping any of these invalidates it.
pub fn build_credential_aad(
    credential_id: &str,
    company_id: &str,
    canonical_tenant_origin: &str,
) -> Vec<u8> {
    format!("{credential_id}|{company_id}|{canonical_tenant_origin}").into_bytes()
}

pub fn encrypt_credential(
    dek: &[u8; DEK_LEN],
    plaintext: &SecretString,
    aad: &[u8],
) -> Result<EncryptedBlob, CoreError> {
    encrypt_raw(dek, plaintext.expose_secret().as_bytes(), aad)
}

pub fn decrypt_credential(
    dek: &[u8; DEK_LEN],
    blob: &EncryptedBlob,
    aad: &[u8],
) -> Result<SecretString, CoreError> {
    let plaintext = decrypt_raw(dek, blob, aad)?;
    let s = String::from_utf8(plaintext.to_vec()).map_err(|_| CoreError::CryptoFailure)?;
    Ok(SecretString::from(s))
}

/// A non-secret integrity fingerprint of the AAD, stored alongside ciphertext so a
/// mismatched/corrupted AAD can be detected before even attempting decryption.
pub fn aad_hash(aad: &[u8]) -> String {
    blake3::hash(aad).to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_passphrase_fails_unlock() {
        let salt = generate_salt();
        let correct = SecretString::from("correct horse battery staple".to_string());
        let wrong = SecretString::from("wrong passphrase entirely".to_string());

        let kek = derive_kek(&correct, &salt).unwrap();
        let dek = generate_dek();
        let wrapped = wrap_dek(&dek, &kek).unwrap();

        let wrong_kek = derive_kek(&wrong, &salt).unwrap();
        let result = unwrap_dek(&wrapped, &wrong_kek);
        assert_eq!(result.err(), Some(CoreError::CryptoFailure));
    }

    #[test]
    fn correct_passphrase_unlocks() {
        let salt = generate_salt();
        let passphrase = SecretString::from("correct horse battery staple".to_string());

        let kek = derive_kek(&passphrase, &salt).unwrap();
        let dek = generate_dek();
        let wrapped = wrap_dek(&dek, &kek).unwrap();

        let kek_again = derive_kek(&passphrase, &salt).unwrap();
        let unwrapped = unwrap_dek(&wrapped, &kek_again).unwrap();
        assert_eq!(*unwrapped, *dek);
    }

    #[test]
    fn tampered_ciphertext_fails_decryption() {
        let dek = generate_dek();
        let aad = build_credential_aad("cred-1", "company-1", "https://acme.myworkdayjobs.com");
        let secret = SecretString::from("hunter2".to_string());
        let mut blob = encrypt_credential(&dek, &secret, &aad).unwrap();

        blob.ciphertext[0] ^= 0xFF;

        let result = decrypt_credential(&dek, &blob, &aad);
        assert_eq!(result.err(), Some(CoreError::CryptoFailure));
    }

    #[test]
    fn mismatched_aad_fails_decryption() {
        let dek = generate_dek();
        let aad = build_credential_aad("cred-1", "company-1", "https://acme.myworkdayjobs.com");
        let secret = SecretString::from("hunter2".to_string());
        let blob = encrypt_credential(&dek, &secret, &aad).unwrap();

        let wrong_aad =
            build_credential_aad("cred-1", "company-2", "https://acme.myworkdayjobs.com");
        let result = decrypt_credential(&dek, &blob, &wrong_aad);
        assert_eq!(result.err(), Some(CoreError::CryptoFailure));
    }

    #[test]
    fn credential_round_trips_with_matching_aad() {
        let dek = generate_dek();
        let aad = build_credential_aad("cred-1", "company-1", "https://acme.myworkdayjobs.com");
        let secret = SecretString::from("hunter2".to_string());
        let blob = encrypt_credential(&dek, &secret, &aad).unwrap();

        let decrypted = decrypt_credential(&dek, &blob, &aad).unwrap();
        assert_eq!(decrypted.expose_secret(), "hunter2");
    }

    #[test]
    fn secondary_nonce_differs_from_primary_and_round_trips() {
        let dek = generate_dek();
        let aad = build_credential_aad("cred-1", "company-1", "https://acme.myworkdayjobs.com");

        let primary_nonce = Aes256Gcm::generate_nonce(&mut AesOsRng);
        let mut primary = [0u8; NONCE_LEN];
        primary.copy_from_slice(primary_nonce.as_slice());
        let secondary = derive_secondary_nonce(&primary, b"password");
        assert_ne!(primary, secondary);

        let username_blob = encrypt_with_explicit_nonce(&dek, b"jane", &aad, &primary).unwrap();
        let password_blob =
            encrypt_with_explicit_nonce(&dek, b"hunter2", &aad, &secondary).unwrap();

        assert_eq!(
            decrypt_raw(&dek, &username_blob, &aad).unwrap().as_slice(),
            b"jane"
        );
        assert_eq!(
            decrypt_raw(&dek, &password_blob, &aad).unwrap().as_slice(),
            b"hunter2"
        );
    }

    #[test]
    fn passphrase_hash_round_trips() {
        let passphrase = SecretString::from("correct horse battery staple".to_string());
        let hash = hash_passphrase(&passphrase).unwrap();
        assert!(verify_passphrase(&passphrase, &hash).unwrap());

        let wrong = SecretString::from("nope".to_string());
        assert!(!verify_passphrase(&wrong, &hash).unwrap());
    }
}
