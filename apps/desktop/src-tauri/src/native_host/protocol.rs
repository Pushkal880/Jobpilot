use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: &str = "1.0";
pub const MAX_MESSAGE_SIZE: usize = 64 * 1024; // 64 KB
pub const NATIVE_HOST_NAME: &str = "com.jobpilot.host";
pub const PIPE_NAME: &str = r"\\.\pipe\jobpilot";

// ---------------------------------------------------------------------------
// Envelope: every message over the Named Pipe is wrapped in this.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub kind: String,
    #[serde(flatten)]
    pub payload: serde_json::Value,
}

// ---------------------------------------------------------------------------
// Extension → Native Host → Tauri (inbound)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandshakeRequest {
    pub protocol_version: String,
    pub extension_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScannedField {
    pub stable_id: String,
    pub label: String,
    pub field_type: String,
    pub data_automation_id: Option<String>,
    pub aria_role: Option<String>,
    pub current_value: String,
    pub bounding_box: Option<BoundingBox>,
    pub is_sensitive: bool,
    pub is_file_input: bool,
    pub is_submit: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoundingBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanFormResponse {
    pub page_origin: String,
    pub page_url: String,
    pub provider: String,
    pub step_label: Option<String>,
    pub fields: Vec<ScannedField>,
    pub session_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldWriteResult {
    pub stable_id: String,
    pub success: bool,
    pub final_value: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldRevertResult {
    pub stable_id: String,
    pub success: bool,
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------
// Tauri → Native Host → Extension (outbound)
// Every outbound message MUST carry a top-level `kind` discriminator so the
// Chrome background service worker can route it.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandshakeResponse {
    pub kind: String,
    pub accepted: bool,
    pub session_token: Option<String>,
    pub error: Option<String>,
}

impl HandshakeResponse {
    pub fn accepted() -> Self {
        Self {
            kind: "handshake_response".to_string(),
            accepted: true,
            session_token: None,
            error: None,
        }
    }

    pub fn rejected(error: String) -> Self {
        Self {
            kind: "handshake_response".to_string(),
            accepted: false,
            session_token: None,
            error: Some(error),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionReady {
    pub kind: String,
    pub session_token: String,
}

impl SessionReady {
    pub fn new(session_token: String) -> Self {
        Self {
            kind: "session_ready".to_string(),
            session_token,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbortCommand {
    pub kind: String,
    pub reason: String,
}

impl AbortCommand {
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            kind: "abort".to_string(),
            reason: reason.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApproveFieldCommand {
    pub kind: String,
    pub stable_id: String,
    pub proposed_value: String,
    pub session_token: String,
}

impl ApproveFieldCommand {
    pub fn new(stable_id: String, proposed_value: String, session_token: String) -> Self {
        Self {
            kind: "approve_field".to_string(),
            stable_id,
            proposed_value,
            session_token,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevertFieldCommand {
    pub kind: String,
    pub stable_id: String,
    pub original_value: String,
    pub session_token: String,
}

impl RevertFieldCommand {
    pub fn new(stable_id: String, original_value: String, session_token: String) -> Self {
        Self {
            kind: "revert_field".to_string(),
            stable_id,
            original_value,
            session_token,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HighlightOptionCommand {
    pub kind: String,
    pub stable_id: String,
    pub option_text: String,
    pub session_token: String,
}

impl HighlightOptionCommand {
    pub fn new(stable_id: String, option_text: String, session_token: String) -> Self {
        Self {
            kind: "highlight_option".to_string(),
            stable_id,
            option_text,
            session_token,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestScanCommand {
    pub kind: String,
    pub session_token: String,
}

impl RequestScanCommand {
    pub fn new(session_token: String) -> Self {
        Self {
            kind: "request_scan".to_string(),
            session_token,
        }
    }
}

// ---------------------------------------------------------------------------
// Native Messaging wire format helpers (4-byte LE length prefix)
// ---------------------------------------------------------------------------

pub fn encode_native_message(json_bytes: &[u8]) -> Vec<u8> {
    let len = json_bytes.len() as u32;
    let mut buf = Vec::with_capacity(4 + json_bytes.len());
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(json_bytes);
    buf
}

pub fn decode_native_message_length(header: &[u8; 4]) -> usize {
    u32::from_le_bytes(*header) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_roundtrip() {
        let msg = br#"{"kind":"handshake"}"#;
        let encoded = encode_native_message(msg);
        assert_eq!(encoded.len(), 4 + msg.len());
        let decoded_len = decode_native_message_length(encoded[..4].try_into().unwrap());
        assert_eq!(decoded_len, msg.len());
        assert_eq!(&encoded[4..], msg);
    }

    #[test]
    fn max_message_size_is_64kb() {
        assert_eq!(MAX_MESSAGE_SIZE, 65536);
    }

    #[test]
    fn handshake_request_serializes() {
        let req = HandshakeRequest {
            protocol_version: PROTOCOL_VERSION.to_string(),
            extension_id: "abcdefghijklmnopabcdefghijklmnop".to_string(),
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains("protocol_version"));
        assert!(json.contains("extension_id"));
    }

    #[test]
    fn scan_form_response_deserializes_with_optional_fields() {
        let json = r#"{
            "page_origin": "https://visa.wd1.myworkdayjobs.com",
            "page_url": "https://visa.wd1.myworkdayjobs.com/Visa_Careers/job/apply",
            "provider": "workday",
            "step_label": null,
            "fields": [{
                "stable_id": "firstName",
                "label": "First Name",
                "field_type": "text",
                "data_automation_id": "legalNameSection_firstName",
                "aria_role": null,
                "current_value": "",
                "bounding_box": null,
                "is_sensitive": false,
                "is_file_input": false,
                "is_submit": false
            }],
            "session_token": "tok_abc"
        }"#;
        let parsed: ScanFormResponse = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.fields.len(), 1);
        assert_eq!(parsed.fields[0].stable_id, "firstName");
        assert!(parsed.fields[0].bounding_box.is_none());
    }

    #[test]
    fn approve_field_command_serializes_with_kind() {
        let cmd = ApproveFieldCommand::new(
            "firstName".to_string(),
            "Pushkal".to_string(),
            "tok_abc".to_string(),
        );
        let json = serde_json::to_string(&cmd).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["kind"], "approve_field");
        assert_eq!(parsed["stable_id"], "firstName");
        assert_eq!(parsed["proposed_value"], "Pushkal");
    }

    #[test]
    fn envelope_deserializes_with_flattened_payload() {
        let json = r#"{"kind":"handshake","protocol_version":"1.0","extension_id":"abc"}"#;
        let env: Envelope = serde_json::from_str(json).unwrap();
        assert_eq!(env.kind, "handshake");
        assert_eq!(env.payload["protocol_version"], "1.0");
    }

    // --- Regression tests: every outbound message must carry `kind` ---

    #[test]
    fn handshake_response_accepted_has_kind() {
        let resp = HandshakeResponse::accepted();
        let json = serde_json::to_string(&resp).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["kind"], "handshake_response");
        assert_eq!(v["accepted"], true);
        assert!(v["session_token"].is_null());
    }

    #[test]
    fn handshake_response_rejected_has_kind() {
        let resp = HandshakeResponse::rejected("bad version".to_string());
        let json = serde_json::to_string(&resp).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["kind"], "handshake_response");
        assert_eq!(v["accepted"], false);
        assert_eq!(v["error"], "bad version");
    }

    #[test]
    fn session_ready_has_kind() {
        let msg = SessionReady::new("tok_123".to_string());
        let json = serde_json::to_string(&msg).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["kind"], "session_ready");
        assert_eq!(v["session_token"], "tok_123");
    }

    #[test]
    fn abort_command_has_kind() {
        let msg = AbortCommand::new("vault locked");
        let json = serde_json::to_string(&msg).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["kind"], "abort");
        assert_eq!(v["reason"], "vault locked");
    }

    #[test]
    fn pending_handshake_has_null_session_token() {
        let resp = HandshakeResponse::accepted();
        assert!(resp.session_token.is_none());
    }

    #[test]
    fn request_scan_has_kind() {
        let cmd = RequestScanCommand::new("tok".to_string());
        let v: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&cmd).unwrap()).unwrap();
        assert_eq!(v["kind"], "request_scan");
    }

    #[test]
    fn revert_field_has_kind() {
        let cmd = RevertFieldCommand::new("f1".into(), "orig".into(), "tok".into());
        let v: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&cmd).unwrap()).unwrap();
        assert_eq!(v["kind"], "revert_field");
    }

    #[test]
    fn highlight_option_has_kind() {
        let cmd = HighlightOptionCommand::new("f1".into(), "opt".into(), "tok".into());
        let v: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&cmd).unwrap()).unwrap();
        assert_eq!(v["kind"], "highlight_option");
    }
}
