use std::sync::Arc;

use sqlx::SqlitePool;
use tokio::sync::RwLock;

use crate::commands::dock::DockSessionInfo;
use crate::native_host::pipe_server::PipeServerState;
use crate::vault::session::{SharedVaultSession, VaultState, new_shared_session};

/// The in-memory binding of the currently open Review Dock to one job, one application,
/// one selected resume variant, and one Context Pack. Cleared on `close_review_dock` and
/// `global_abort_session`; never persisted beyond what `applications` already stores.
pub type SharedDockSession = Arc<RwLock<Option<DockSessionInfo>>>;

/// Shared application state registered with Tauri's managed state.
pub struct AppState {
    pub pool: SqlitePool,
    pub session: SharedVaultSession,
    pub dock_session: SharedDockSession,
    pub pipe_server: PipeServerState,
}

impl AppState {
    pub async fn new(pool: SqlitePool, has_user: bool) -> Self {
        let initial_state = if has_user {
            VaultState::Locked
        } else {
            VaultState::FirstRun
        };
        Self {
            pool,
            session: new_shared_session(initial_state),
            dock_session: Arc::new(RwLock::new(None)),
            pipe_server: PipeServerState::new(),
        }
    }
}
