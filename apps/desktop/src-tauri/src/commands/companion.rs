use job_core::security::redaction::CoreError;
use serde::Serialize;
use tauri::State;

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
    let token = state.pipe_server.active_session_token.read().await.clone();
    let confirmed = *state.pipe_server.user_confirmed.read().await;

    Ok(CompanionStatus {
        configured: ext_id.is_some(),
        connected: token.is_some() && confirmed,
        extension_id: ext_id,
        pending_confirmation: token.is_some() && !confirmed,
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
    let token = state.pipe_server.active_session_token.read().await.clone();
    if token.is_none() {
        return Err(CoreError::InvalidInput);
    }
    let mut guard = state.pipe_server.user_confirmed.write().await;
    *guard = true;
    Ok(())
}

#[tauri::command]
pub async fn companion_disconnect(state: State<'_, AppState>) -> Result<(), CoreError> {
    {
        let mut guard = state.pipe_server.active_session_token.write().await;
        *guard = None;
    }
    {
        let mut guard = state.pipe_server.user_confirmed.write().await;
        *guard = false;
    }
    let _ = state.pipe_server.outbound_tx.send(
        serde_json::to_string(&crate::native_host::protocol::AbortCommand {
            reason: "user disconnected".to_string(),
        })
        .unwrap(),
    );
    Ok(())
}

#[tauri::command]
pub async fn companion_send_command(
    state: State<'_, AppState>,
    command_json: String,
) -> Result<(), CoreError> {
    let connected = {
        let token = state.pipe_server.active_session_token.read().await;
        let confirmed = *state.pipe_server.user_confirmed.read().await;
        token.is_some() && confirmed
    };
    if !connected {
        return Err(CoreError::InvalidInput);
    }
    state
        .pipe_server
        .outbound_tx
        .send(command_json)
        .map_err(|_| CoreError::InvalidInput)?;
    Ok(())
}

#[tauri::command]
pub async fn companion_receive_message(state: State<'_, AppState>) -> Result<Option<String>, CoreError> {
    let mut rx = state.pipe_server.inbound_rx.lock().await;
    match tokio::time::timeout(std::time::Duration::from_millis(100), rx.recv()).await {
        Ok(Some(msg)) => Ok(Some(msg)),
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
}
