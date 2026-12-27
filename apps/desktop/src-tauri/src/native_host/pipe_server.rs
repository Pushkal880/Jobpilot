use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{PipeMode, ServerOptions};
use tokio::sync::{broadcast, RwLock};

use super::protocol::*;

/// Shared state for the pipe server, accessible from Tauri commands.
#[derive(Clone)]
pub struct PipeServerState {
    /// The allowed Chrome Extension ID. Set after the user loads the extension and
    /// provides the ID. Until set, all handshakes are rejected.
    pub allowed_extension_id: Arc<RwLock<Option<String>>>,
    /// Active session token issued after a successful handshake. Only one companion
    /// session at a time.
    pub active_session_token: Arc<RwLock<Option<String>>>,
    /// Channel for sending commands from Tauri to the connected companion.
    pub outbound_tx: broadcast::Sender<String>,
    /// Channel for receiving messages from the companion in Tauri commands.
    pub inbound_tx: tokio::sync::mpsc::Sender<String>,
    pub inbound_rx: Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<String>>>,
    /// Whether user has confirmed the companion connection in the Tauri UI.
    pub user_confirmed: Arc<RwLock<bool>>,
}

impl PipeServerState {
    pub fn new() -> Self {
        let (outbound_tx, _) = broadcast::channel(64);
        let (inbound_tx, inbound_rx) = tokio::sync::mpsc::channel(64);
        Self {
            allowed_extension_id: Arc::new(RwLock::new(None)),
            active_session_token: Arc::new(RwLock::new(None)),
            outbound_tx,
            inbound_tx,
            inbound_rx: Arc::new(tokio::sync::Mutex::new(inbound_rx)),
            user_confirmed: Arc::new(RwLock::new(false)),
        }
    }
}

async fn read_frame(pipe: &mut tokio::net::windows::named_pipe::NamedPipeServer) -> Result<Vec<u8>, std::io::Error> {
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

fn validate_handshake(
    req: &HandshakeRequest,
    allowed_id: &str,
) -> HandshakeResponse {
    if req.protocol_version != PROTOCOL_VERSION {
        return HandshakeResponse {
            accepted: false,
            session_token: None,
            error: Some(format!(
                "unsupported protocol version: expected {}, got {}",
                PROTOCOL_VERSION, req.protocol_version
            )),
        };
    }
    if req.extension_id != allowed_id {
        return HandshakeResponse {
            accepted: false,
            session_token: None,
            error: Some("extension ID mismatch".to_string()),
        };
    }
    let token = uuid::Uuid::new_v4().to_string();
    HandshakeResponse {
        accepted: true,
        session_token: Some(token),
        error: None,
    }
}

async fn handle_connection(
    mut pipe: tokio::net::windows::named_pipe::NamedPipeServer,
    state: PipeServerState,
) {
    eprintln!("[pipe_server] handle_connection started, waiting for handshake frame");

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
        let resp = HandshakeResponse {
            accepted: false,
            session_token: None,
            error: Some("expected handshake as first message".to_string()),
        };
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

    eprintln!("[pipe_server] handshake from extension_id={}", handshake.extension_id);

    let allowed_id = {
        let guard = state.allowed_extension_id.read().await;
        guard.clone()
    };
    let Some(allowed_id) = allowed_id else {
        eprintln!("[pipe_server] rejecting: no extension ID configured yet");
        let resp = HandshakeResponse {
            accepted: false,
            session_token: None,
            error: Some("no extension ID configured yet — load the extension first".to_string()),
        };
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

    let session_token = resp.session_token.unwrap();

    let confirmed = {
        let guard = state.user_confirmed.read().await;
        *guard
    };
    if !confirmed {
        {
            let mut guard = state.active_session_token.write().await;
            *guard = Some(session_token.clone());
        }
        eprintln!("[pipe_server] waiting for user confirmation (up to 60s)");
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if tokio::time::Instant::now() > deadline {
                let abort = serde_json::to_vec(&AbortCommand {
                    reason: "connection confirmation timed out".to_string(),
                })
                .unwrap();
                let _ = write_frame(&mut pipe, &abort).await;
                let mut guard = state.active_session_token.write().await;
                *guard = None;
                eprintln!("[pipe_server] user confirmation timed out");
                return;
            }
            let guard = state.user_confirmed.read().await;
            if *guard {
                break;
            }
        }
    }

    {
        let mut guard = state.active_session_token.write().await;
        *guard = Some(session_token.clone());
    }
    eprintln!("[pipe_server] session active, entering relay loop");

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

    {
        let mut guard = state.active_session_token.write().await;
        *guard = None;
    }
    {
        let mut guard = state.user_confirmed.write().await;
        *guard = false;
    }
    eprintln!("[pipe_server] companion disconnected");
}

/// Start the Named Pipe server as a background task. Handles one connection at a
/// time (the blueprint specifies only one companion session). Uses
/// `tauri::async_runtime::spawn` (not `tokio::spawn`) because this is called from
/// `run()` outside any `block_on` context.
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
        assert!(resp.error.unwrap().contains("extension ID mismatch"));
    }

    #[test]
    fn handshake_accepts_correct_credentials() {
        let ext_id = "abcdefghijklmnopabcdefghijklmnop";
        let req = HandshakeRequest {
            protocol_version: PROTOCOL_VERSION.to_string(),
            extension_id: ext_id.to_string(),
        };
        let resp = validate_handshake(&req, ext_id);
        assert!(resp.accepted);
        assert!(resp.session_token.is_some());
        assert!(resp.error.is_none());
    }

    #[test]
    fn pipe_server_state_initializes() {
        let state = PipeServerState::new();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            assert!(state.allowed_extension_id.read().await.is_none());
            assert!(state.active_session_token.read().await.is_none());
            assert!(!*state.user_confirmed.read().await);
        });
    }
}
