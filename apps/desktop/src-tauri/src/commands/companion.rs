use job_core::security::redaction::CoreError;
use serde::Serialize;
use tauri::State;

use crate::native_host::protocol::{AbortCommand, RequestScanCommand};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
pub struct CompanionStatus {
    pub configured: bool,
    pub connected: bool,
    pub extension_id: Option<String>,
    pub pending_confirmation: bool,
}

#[tauri::command]
pub async fn companion_status(state: State<'_, AppState>) -> Result<CompanionStatus, CoreError> {
    let ext_id = state.pipe_server.allowed_extension_id.read().await.clone();
    let pending = state.pipe_server.pending_request_id.read().await.is_some();
    let token = state.pipe_server.active_session_token.read().await.clone();
    let confirmed = *state.pipe_server.user_confirmed.read().await;

    Ok(CompanionStatus {
        configured: ext_id.is_some(),
        connected: token.is_some() && confirmed,
        extension_id: ext_id,
        pending_confirmation: pending && !confirmed,
    })
}

#[tauri::command]
pub async fn companion_set_extension_id(
    state: State<'_, AppState>,
    extension_id: String,
) -> Result<(), CoreError> {
    if extension_id.len() != 32 || !extension_id.chars().all(|c| c.is_ascii_lowercase()) {
        return Err(CoreError::InvalidInput);
    }
    let mut guard = state.pipe_server.allowed_extension_id.write().await;
    *guard = Some(extension_id);
    Ok(())
}

#[tauri::command]
pub async fn companion_confirm_connection(state: State<'_, AppState>) -> Result<(), CoreError> {
    let pending = state.pipe_server.pending_request_id.read().await.clone();
    if pending.is_none() {
        return Err(CoreError::InvalidInput);
    }
    let mut guard = state.pipe_server.user_confirmed.write().await;
    *guard = true;
    Ok(())
}

#[tauri::command]
pub async fn companion_disconnect(state: State<'_, AppState>) -> Result<(), CoreError> {
    state.pipe_server.revoke_companion().await;
    Ok(())
}

const ALLOWED_OUTBOUND_KINDS: &[&str] = &[
    "request_scan",
    "approve_field",
    "revert_field",
    "highlight_option",
];

#[tauri::command]
pub async fn companion_send_command(
    state: State<'_, AppState>,
    command_json: String,
) -> Result<(), CoreError> {
    let session_token = {
        let token = state.pipe_server.active_session_token.read().await;
        let confirmed = *state.pipe_server.user_confirmed.read().await;
        if !confirmed {
            return Err(CoreError::InvalidInput);
        }
        token.clone().ok_or(CoreError::InvalidInput)?
    };

    let mut parsed: serde_json::Value =
        serde_json::from_str(&command_json).map_err(|_| CoreError::InvalidInput)?;

    let kind = parsed
        .get("kind")
        .and_then(|v| v.as_str())
        .ok_or(CoreError::InvalidInput)?
        .to_string();

    if !ALLOWED_OUTBOUND_KINDS.contains(&kind.as_str()) {
        return Err(CoreError::InvalidInput);
    }

    // Inject the session token server-side — React never supplies it
    parsed
        .as_object_mut()
        .ok_or(CoreError::InvalidInput)?
        .insert(
            "session_token".to_string(),
            serde_json::Value::String(session_token),
        );

    // For request_scan, inject a unique scan_request_id
    if kind == "request_scan" {
        parsed.as_object_mut().unwrap().insert(
            "scan_request_id".to_string(),
            serde_json::Value::String(uuid::Uuid::new_v4().to_string()),
        );
    }

    let final_json = serde_json::to_string(&parsed).map_err(|_| CoreError::InvalidInput)?;
    state
        .pipe_server
        .outbound_tx
        .send(final_json)
        .map_err(|_| CoreError::InvalidInput)?;

    Ok(())
}

const SENSITIVE_FIELD_PATTERN: &str =
    "password|ssn|social.security|tax.id|bank|routing|account.number|credit.card";

fn is_sensitive_label(label: &str) -> bool {
    let lower = label.to_lowercase();
    for pat in SENSITIVE_FIELD_PATTERN.split('|') {
        let parts: Vec<&str> = pat.split('.').collect();
        if parts.len() == 1 {
            if lower.contains(parts[0]) {
                return true;
            }
        } else {
            // "social.security" matches "social security", "social-security", "socialsecurity"
            let all_found = parts.iter().all(|p| lower.contains(p));
            if all_found {
                return true;
            }
        }
    }
    false
}

fn sanitize_inbound_message(raw: &str) -> Option<String> {
    let mut val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let obj = val.as_object_mut()?;

    // Strip session token — never forward to React
    obj.remove("session_token");

    // For scan_result, redact sensitive field current_values
    if obj.get("kind").and_then(|v| v.as_str()) == Some("scan_result") {
        if let Some(fields) = obj.get_mut("fields").and_then(|f| f.as_array_mut()) {
            for field in fields.iter_mut() {
                let is_sens = field
                    .get("is_sensitive")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let label_sens = field
                    .get("label")
                    .and_then(|v| v.as_str())
                    .map(is_sensitive_label)
                    .unwrap_or(false);
                if is_sens || label_sens {
                    if let Some(obj) = field.as_object_mut() {
                        obj.insert(
                            "current_value".to_string(),
                            serde_json::Value::String("[redacted]".to_string()),
                        );
                        obj.insert("is_sensitive".to_string(), serde_json::Value::Bool(true));
                    }
                }
            }
        }
    }

    serde_json::to_string(&val).ok()
}

#[tauri::command]
pub async fn companion_receive_message(
    state: State<'_, AppState>,
) -> Result<Option<String>, CoreError> {
    let mut rx = state.pipe_server.inbound_rx.lock().await;
    match tokio::time::timeout(std::time::Duration::from_millis(100), rx.recv()).await {
        Ok(Some(msg)) => Ok(sanitize_inbound_message(&msg)),
        Ok(None) => Ok(None),
        Err(_) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_id_validation() {
        let valid = "abcdefghijklmnopabcdefghijklmnop";
        assert_eq!(valid.len(), 32);
        assert!(valid.chars().all(|c| c.is_ascii_lowercase()));

        let invalid_upper = "Abcdefghijklmnopabcdefghijklmnop";
        assert!(!invalid_upper.chars().all(|c| c.is_ascii_lowercase()));

        let invalid_short = "abcdef";
        assert_ne!(invalid_short.len(), 32);
    }

    #[test]
    fn companion_status_does_not_expose_session_token() {
        let status = CompanionStatus {
            configured: true,
            connected: true,
            extension_id: Some("abcdefghijklmnopabcdefghijklmnop".to_string()),
            pending_confirmation: false,
        };
        let json = serde_json::to_string(&status).unwrap();
        assert!(!json.contains("session_token"));
        assert!(!json.contains("pending_request_id"));
    }

    #[test]
    fn allowed_outbound_kinds_contains_expected() {
        assert!(ALLOWED_OUTBOUND_KINDS.contains(&"request_scan"));
        assert!(ALLOWED_OUTBOUND_KINDS.contains(&"approve_field"));
        assert!(ALLOWED_OUTBOUND_KINDS.contains(&"revert_field"));
        assert!(ALLOWED_OUTBOUND_KINDS.contains(&"highlight_option"));
        assert!(!ALLOWED_OUTBOUND_KINDS.contains(&"session_ready"));
        assert!(!ALLOWED_OUTBOUND_KINDS.contains(&"abort"));
        assert!(!ALLOWED_OUTBOUND_KINDS.contains(&"handshake"));
    }

    #[test]
    fn sanitize_strips_session_token() {
        let raw = r#"{"kind":"scan_result","session_token":"tok_secret","scan_request_id":"r1","page_origin":"https://example.com","page_url":"https://example.com/apply","provider":"workday","step_label":null,"fields":[]}"#;
        let sanitized = sanitize_inbound_message(raw).unwrap();
        assert!(!sanitized.contains("tok_secret"));
        assert!(!sanitized.contains("session_token"));
        assert!(sanitized.contains("scan_result"));
    }

    #[test]
    fn sanitize_redacts_sensitive_field_values() {
        let raw = r#"{"kind":"scan_result","session_token":"tok","scan_request_id":"r1","page_origin":"https://x.com","page_url":"https://x.com","provider":"workday","step_label":null,"fields":[{"stable_id":"f1","label":"Password","field_type":"password","data_automation_id":null,"aria_role":null,"current_value":"hunter2","bounding_box":null,"is_sensitive":true,"is_file_input":false,"is_submit":false}]}"#;
        let sanitized = sanitize_inbound_message(raw).unwrap();
        assert!(!sanitized.contains("hunter2"));
        assert!(sanitized.contains("[redacted]"));
    }

    #[test]
    fn sanitize_preserves_non_sensitive_values() {
        let raw = r#"{"kind":"scan_result","session_token":"tok","scan_request_id":"r1","page_origin":"https://x.com","page_url":"https://x.com","provider":"workday","step_label":null,"fields":[{"stable_id":"f1","label":"First Name","field_type":"text","data_automation_id":null,"aria_role":null,"current_value":"Alice","bounding_box":null,"is_sensitive":false,"is_file_input":false,"is_submit":false}]}"#;
        let sanitized = sanitize_inbound_message(raw).unwrap();
        assert!(sanitized.contains("Alice"));
    }

    #[test]
    fn sanitize_rejects_invalid_json() {
        assert!(sanitize_inbound_message("not json").is_none());
        assert!(sanitize_inbound_message("42").is_none());
    }

    #[test]
    fn is_sensitive_label_matches() {
        assert!(is_sensitive_label("Password"));
        assert!(is_sensitive_label("SSN"));
        assert!(is_sensitive_label("Social Security Number"));
        assert!(is_sensitive_label("Tax ID"));
        assert!(is_sensitive_label("Bank Account"));
        assert!(is_sensitive_label("Credit Card Number"));
        assert!(!is_sensitive_label("First Name"));
        assert!(!is_sensitive_label("Email Address"));
    }
}
