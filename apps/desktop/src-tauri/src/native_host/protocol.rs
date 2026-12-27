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
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandshakeResponse {
    pub accepted: bool,
    pub session_token: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApproveFieldCommand {
    pub stable_id: String,
    pub proposed_value: String,
    pub session_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevertFieldCommand {
    pub stable_id: String,
    pub original_value: String,
    pub session_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HighlightOptionCommand {
    pub stable_id: String,
    pub option_text: String,
    pub session_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbortCommand {
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestScanCommand {
    pub session_token: String,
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
    fn approve_field_command_serializes() {
        let cmd = ApproveFieldCommand {
            stable_id: "firstName".to_string(),
            proposed_value: "Pushkal".to_string(),
            session_token: "tok_abc".to_string(),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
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
}
