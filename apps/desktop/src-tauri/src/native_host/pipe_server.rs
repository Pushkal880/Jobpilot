use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{PipeMode, ServerOptions};
use tokio::sync::{RwLock, broadcast};

use super::protocol::*;

#[derive(Clone)]
pub struct PipeServerState {
    pub allowed_extension_id: Arc<RwLock<Option<String>>>,
    pub pending_request_id: Arc<RwLock<Option<String>>>,
    pub active_session_token: Arc<RwLock<Option<String>>>,
    pub outbound_tx: broadcast::Sender<String>,
    pub inbound_tx: tokio::sync::mpsc::Sender<String>,
    pub inbound_rx: Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<String>>>,
    pub user_confirmed: Arc<RwLock<bool>>,
    pub connection_cancelled: Arc<RwLock<bool>>,
}

impl PipeServerState {
    pub fn new() -> Self {
        let (outbound_tx, _) = broadcast::channel(64);
        let (inbound_tx, inbound_rx) = tokio::sync::mpsc::channel(64);
        Self {
            allowed_extension_id: Arc::new(RwLock::new(None)),
            pending_request_id: Arc::new(RwLock::new(None)),
            active_session_token: Arc::new(RwLock::new(None)),
            outbound_tx,
            inbound_tx,
            inbound_rx: Arc::new(tokio::sync::Mutex::new(inbound_rx)),
            user_confirmed: Arc::new(RwLock::new(false)),
            connection_cancelled: Arc::new(RwLock::new(false)),
        }
    }

    pub async fn revoke_companion(&self) {
        let abort = AbortCommand::new("session revoked");
        let _ = self
            .outbound_tx
            .send(serde_json::to_string(&abort).unwrap());

        // Consistent lock order: pending → active → confirmed → cancelled
        *self.pending_request_id.write().await = None;
        *self.active_session_token.write().await = None;
        *self.user_confirmed.write().await = false;
        *self.connection_cancelled.write().await = true;
    }
}

async fn read_frame(
    pipe: &mut tokio::net::windows::named_pipe::NamedPipeServer,
) -> Result<Vec<u8>, std::io::Error> {
    let mut header = [0u8; 4];
    pipe.read_exact(&mut header).await?;
    let len = decode_native_message_length(&header);
    if len > MAX_MESSAGE_SIZE {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("message too large: {len} > {MAX_MESSAGE_SIZE}"),
        ));
    }
    let mut body = vec![0u8; len];
    pipe.read_exact(&mut body).await?;
    Ok(body)
}

async fn write_frame(
    pipe: &mut tokio::net::windows::named_pipe::NamedPipeServer,
    data: &[u8],
) -> Result<(), std::io::Error> {
    let encoded = encode_native_message(data);
    pipe.write_all(&encoded).await?;
    pipe.flush().await?;
    Ok(())
}

fn validate_handshake(req: &HandshakeRequest, allowed_id: &str) -> HandshakeResponse {
    if req.protocol_version != PROTOCOL_VERSION {
        return HandshakeResponse::rejected(format!(
            "unsupported protocol version: expected {}, got {}",
            PROTOCOL_VERSION, req.protocol_version
        ));
    }
    if req.extension_id != allowed_id {
        return HandshakeResponse::rejected("extension ID mismatch".to_string());
    }
    HandshakeResponse::accepted()
}

async fn cleanup_state(state: &PipeServerState) {
    *state.pending_request_id.write().await = None;
    *state.active_session_token.write().await = None;
    *state.user_confirmed.write().await = false;
    *state.connection_cancelled.write().await = false;
}

async fn handle_connection(
    mut pipe: tokio::net::windows::named_pipe::NamedPipeServer,
    state: PipeServerState,
) {
    eprintln!("[pipe_server] handle_connection started, waiting for handshake frame");

    // Reset connection_cancelled for this new connection
    *state.connection_cancelled.write().await = false;

    // --- Stage 1: Read and validate handshake ---

    let body = match read_frame(&mut pipe).await {
        Ok(b) => {
            eprintln!("[pipe_server] received handshake frame ({} bytes)", b.len());
            b
        }
        Err(e) => {
            eprintln!("[pipe_server] failed to read handshake: {e}");
            return;
        }
    };

    let envelope: Envelope = match serde_json::from_slice(&body) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("[pipe_server] invalid handshake JSON: {e}");
            return;
        }
    };

    if envelope.kind != "handshake" {
        eprintln!("[pipe_server] expected handshake, got: {}", envelope.kind);
        let resp = HandshakeResponse::rejected("expected handshake as first message".to_string());
        let _ = write_frame(&mut pipe, &serde_json::to_vec(&resp).unwrap()).await;
        return;
    }

    let handshake: HandshakeRequest = match serde_json::from_value(envelope.payload) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("[pipe_server] malformed handshake payload: {e}");
            return;
        }
    };

    eprintln!(
        "[pipe_server] handshake from extension_id={}",
        handshake.extension_id
    );

    let allowed_id = {
        let guard = state.allowed_extension_id.read().await;
        guard.clone()
    };
    let Some(allowed_id) = allowed_id else {
        eprintln!("[pipe_server] rejecting: no extension ID configured yet");
        let resp = HandshakeResponse::rejected("no extension ID configured yet".to_string());
        let _ = write_frame(&mut pipe, &serde_json::to_vec(&resp).unwrap()).await;
        return;
    };

    let resp = validate_handshake(&handshake, &allowed_id);
    eprintln!("[pipe_server] handshake result: accepted={}", resp.accepted);
    let resp_bytes = serde_json::to_vec(&resp).unwrap();
    if write_frame(&mut pipe, &resp_bytes).await.is_err() {
        eprintln!("[pipe_server] failed to write handshake response");
        return;
    }

    if !resp.accepted {
        return;
    }

    // --- Stage 2: Pending approval ---
    // Handshake accepted with null session_token. Create a pending request and
    // wait for the Tauri UI to approve.

    let pending_id = uuid::Uuid::new_v4().to_string();
    {
        // Clear any stale state before setting up the new pending request
        *state.active_session_token.write().await = None;
        *state.user_confirmed.write().await = false;
        *state.pending_request_id.write().await = Some(pending_id.clone());
    }

    eprintln!("[pipe_server] waiting for user confirmation (up to 60s)");
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    let approved = loop {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;

        if *state.connection_cancelled.read().await {
            eprintln!("[pipe_server] connection cancelled by revoke");
            let abort = AbortCommand::new("connection rejected");
            let _ = write_frame(&mut pipe, &serde_json::to_vec(&abort).unwrap()).await;
            cleanup_state(&state).await;
            return;
        }

        if tokio::time::Instant::now() > deadline {
            eprintln!("[pipe_server] user confirmation timed out");
            let abort = AbortCommand::new("connection confirmation timed out");
            let _ = write_frame(&mut pipe, &serde_json::to_vec(&abort).unwrap()).await;
            cleanup_state(&state).await;
            return;
        }

        if *state.user_confirmed.read().await {
            // Verify pending request is still current (no stale approval)
            let current_pending = state.pending_request_id.read().await.clone();
            if current_pending.as_deref() != Some(&pending_id) {
                eprintln!("[pipe_server] stale approval detected, aborting");
                let abort = AbortCommand::new("stale approval");
                let _ = write_frame(&mut pipe, &serde_json::to_vec(&abort).unwrap()).await;
                cleanup_state(&state).await;
                return;
            }
            break true;
        }
    };

    if !approved {
        cleanup_state(&state).await;
        return;
    }

    // --- Stage 3: Issue session capability ---

    let session_token = uuid::Uuid::new_v4().to_string();
    {
        *state.pending_request_id.write().await = None; // consume pending
        *state.active_session_token.write().await = Some(session_token.clone());
    }

    let ready = SessionReady::new(session_token.clone());
    let ready_bytes = serde_json::to_vec(&ready).unwrap();
    if write_frame(&mut pipe, &ready_bytes).await.is_err() {
        eprintln!("[pipe_server] failed to write session_ready");
        cleanup_state(&state).await;
        return;
    }
    eprintln!("[pipe_server] session active, entering relay loop");

    // --- Stage 4: Message relay loop ---

    let mut outbound_rx = state.outbound_tx.subscribe();

    loop {
        tokio::select! {
            frame = read_frame(&mut pipe) => {
                match frame {
                    Ok(body) => {
                        let msg_str = match String::from_utf8(body) {
                            Ok(s) => s,
                            Err(_) => {
                                eprintln!("[pipe_server] non-UTF8 message, dropping");
                                continue;
                            }
                        };
                        if let Ok(env) = serde_json::from_str::<serde_json::Value>(&msg_str) {
                            if let Some(tok) = env.get("session_token").and_then(|v| v.as_str()) {
                                if tok != session_token {
                                    eprintln!("[pipe_server] session token mismatch, dropping message");
                                    continue;
                                }
                            }
                        }
                        if state.inbound_tx.send(msg_str).await.is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        eprintln!("[pipe_server] read error: {e}");
                        break;
                    }
                }
            }
            msg = outbound_rx.recv() => {
                match msg {
                    Ok(json_str) => {
                        if write_frame(&mut pipe, json_str.as_bytes()).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        eprintln!("[pipe_server] outbound lagged by {n} messages");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }

    // --- Stage 5: Cleanup ---
    cleanup_state(&state).await;
    eprintln!("[pipe_server] companion disconnected");
}

pub fn start_pipe_server(state: PipeServerState) {
    tauri::async_runtime::spawn(async move {
        eprintln!("[pipe_server] starting, will listen on {PIPE_NAME}");
        loop {
            let server = match ServerOptions::new()
                .first_pipe_instance(false)
                .pipe_mode(PipeMode::Byte)
                .create(PIPE_NAME)
            {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("[pipe_server] failed to create pipe: {e}");
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    continue;
                }
            };

            eprintln!("[pipe_server] pipe instance created, waiting for client connection");
            match server.connect().await {
                Ok(()) => {
                    eprintln!("[pipe_server] client connected, handling in-line");
                    handle_connection(server, state.clone()).await;
                    eprintln!("[pipe_server] connection handler returned, looping for next client");
                }
                Err(e) => {
                    eprintln!("[pipe_server] connect error: {e}");
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_rejects_wrong_version() {
        let req = HandshakeRequest {
            protocol_version: "99.0".to_string(),
            extension_id: "abc".to_string(),
        };
        let resp = validate_handshake(&req, "abc");
        assert!(!resp.accepted);
        assert_eq!(resp.kind, "handshake_response");
        assert!(resp.error.unwrap().contains("unsupported protocol version"));
    }

    #[test]
    fn handshake_rejects_wrong_extension_id() {
        let req = HandshakeRequest {
            protocol_version: PROTOCOL_VERSION.to_string(),
            extension_id: "wrong_id".to_string(),
        };
        let resp = validate_handshake(&req, "correct_id");
        assert!(!resp.accepted);
        assert_eq!(resp.kind, "handshake_response");
        assert!(resp.error.unwrap().contains("extension ID mismatch"));
    }

    #[test]
    fn handshake_accepts_correct_credentials_without_token() {
        let ext_id = "abcdefghijklmnopabcdefghijklmnop";
        let req = HandshakeRequest {
            protocol_version: PROTOCOL_VERSION.to_string(),
            extension_id: ext_id.to_string(),
        };
        let resp = validate_handshake(&req, ext_id);
        assert!(resp.accepted);
        assert_eq!(resp.kind, "handshake_response");
        assert!(
            resp.session_token.is_none(),
            "session token must NOT be issued before user approval"
        );
        assert!(resp.error.is_none());
    }

    #[test]
    fn pipe_server_state_initializes() {
        let state = PipeServerState::new();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            assert!(state.allowed_extension_id.read().await.is_none());
            assert!(state.pending_request_id.read().await.is_none());
            assert!(state.active_session_token.read().await.is_none());
            assert!(!*state.user_confirmed.read().await);
            assert!(!*state.connection_cancelled.read().await);
        });
    }

    #[test]
    fn revoke_companion_clears_all_state() {
        let state = PipeServerState::new();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            *state.pending_request_id.write().await = Some("req1".to_string());
            *state.active_session_token.write().await = Some("tok1".to_string());
            *state.user_confirmed.write().await = true;

            state.revoke_companion().await;

            assert!(state.pending_request_id.read().await.is_none());
            assert!(state.active_session_token.read().await.is_none());
            assert!(!*state.user_confirmed.read().await);
            assert!(*state.connection_cancelled.read().await);
        });
    }
}
