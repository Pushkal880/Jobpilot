use serde::Serialize;
use thiserror::Error;

/// Non-leaking error type for `job-core`. Every variant carries only a stable,
/// redacted code or message — never a secret value, credential, or raw exception text.
/// Serializes as its snake_case variant name, so it crosses a Tauri IPC boundary as the
/// same stable code string used in `Display`/`to_string()`.
#[derive(Debug, Error, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreError {
    #[error("invalid_input")]
    InvalidInput,
    #[error("origin_blocked")]
    OriginBlocked,
    #[error("crypto_failure")]
    CryptoFailure,
    #[error("locked")]
    Locked,
}

/// A small set of regexes for common PII shapes. Used to scrub free text (e.g. AI output
/// or logs) before it is persisted or displayed outside the vault boundary.
fn pii_patterns() -> &'static [(&'static str, &'static str)] {
    &[
        (
            r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}",
            "[REDACTED_EMAIL]",
        ),
        (r"\b\d{3}[-.\s]?\d{3}[-.\s]?\d{4}\b", "[REDACTED_PHONE]"),
        (r"\b\d{3}-\d{2}-\d{4}\b", "[REDACTED_SSN]"),
    ]
}

/// Replace common PII shapes (emails, phone numbers, SSNs) in `input` with redacted markers.
/// This is a best-effort scrubber for text that must never carry raw PII outside the vault
/// boundary (e.g. audit events); it is not a substitute for `SecretString` wrapping.
pub fn redact_pii(input: &str) -> String {
    let mut output = input.to_string();
    for (pattern, replacement) in pii_patterns() {
        let re = regex::Regex::new(pattern).expect("static PII pattern must compile");
        output = re.replace_all(&output, *replacement).into_owned();
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::SecretString;

    #[test]
    fn secret_string_debug_is_redacted() {
        let secret = SecretString::from("super-secret-value".to_string());
        let debug_output = format!("{secret:?}");
        assert!(!debug_output.contains("super-secret-value"));
        assert!(debug_output.contains("REDACTED"));
    }

    #[test]
    fn redact_pii_scrubs_email() {
        let input = "Contact me at jane.doe@example.com for details.";
        let redacted = redact_pii(input);
        assert!(!redacted.contains("jane.doe@example.com"));
        assert!(redacted.contains("[REDACTED_EMAIL]"));
    }

    #[test]
    fn redact_pii_scrubs_phone() {
        let input = "Call 555-123-4567 anytime.";
        let redacted = redact_pii(input);
        assert!(!redacted.contains("555-123-4567"));
        assert!(redacted.contains("[REDACTED_PHONE]"));
    }

    #[test]
    fn redact_pii_scrubs_ssn() {
        let input = "SSN: 123-45-6789 on file.";
        let redacted = redact_pii(input);
        assert!(!redacted.contains("123-45-6789"));
        assert!(redacted.contains("[REDACTED_SSN]"));
    }

    #[test]
    fn core_error_serializes_to_its_stable_code() {
        let json = serde_json::to_string(&CoreError::OriginBlocked).unwrap();
        assert_eq!(json, "\"origin_blocked\"");
    }

    #[test]
    fn core_error_messages_are_stable_and_redacted() {
        assert_eq!(CoreError::Locked.to_string(), "locked");
        assert_eq!(CoreError::OriginBlocked.to_string(), "origin_blocked");
        assert_eq!(CoreError::CryptoFailure.to_string(), "crypto_failure");
        assert_eq!(CoreError::InvalidInput.to_string(), "invalid_input");
    }
}
