use std::sync::Arc;
use std::time::{Duration, Instant};

use job_core::security::redaction::CoreError;
use tokio::sync::RwLock;
use zeroize::Zeroizing;

use super::crypto::DEK_LEN;

pub const INACTIVITY_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// The vault's lifecycle state machine: `FIRST_RUN -> SIGN_UP -> LOCKED -> UNLOCKED`,
/// with `UNLOCKED -> LOCKED` on explicit lock or inactivity timeout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultState {
    FirstRun,
    SignUp,
    Locked,
    Unlocked,
}

/// Holds the unwrapped DEK only while the vault is unlocked. The DEK is zeroized the
/// instant the session locks, and it is never exposed outside this struct's methods.
pub struct VaultSession {
    state: VaultState,
    dek: Option<Zeroizing<[u8; DEK_LEN]>>,
    last_activity: Instant,
}

impl VaultSession {
    pub fn new(state: VaultState) -> Self {
        Self {
            state,
            dek: None,
            last_activity: Instant::now(),
        }
    }

    pub fn state(&self) -> VaultState {
        self.state
    }

    fn zeroize_dek(&mut self) {
        self.dek = None;
    }

    /// Transition `SIGN_UP -> UNLOCKED` or `LOCKED -> UNLOCKED`, storing the freshly
    /// unwrapped DEK in memory for the duration of the session.
    pub fn unlock(&mut self, dek: Zeroizing<[u8; DEK_LEN]>) {
        self.dek = Some(dek);
        self.state = VaultState::Unlocked;
        self.last_activity = Instant::now();
    }

    /// Transition to `LOCKED`, immediately dropping (and thus zeroizing) the in-memory DEK.
    pub fn lock(&mut self) {
        self.zeroize_dek();
        self.state = VaultState::Locked;
    }

    pub fn touch(&mut self) {
        self.last_activity = Instant::now();
    }

    pub fn is_idle_timed_out(&self) -> bool {
        self.state == VaultState::Unlocked && self.last_activity.elapsed() >= INACTIVITY_TIMEOUT
    }

    /// Auto-lock the session if it has been idle for longer than [`INACTIVITY_TIMEOUT`].
    /// Call periodically from a watchdog task.
    pub fn enforce_idle_timeout(&mut self) {
        if self.is_idle_timed_out() {
            self.lock();
        }
    }

    /// Borrow the unwrapped DEK, failing closed with `locked` if the vault isn't unlocked.
    /// The returned reference never escapes this call's scope into a Tauri response.
    pub fn with_dek<T>(&self, f: impl FnOnce(&[u8; DEK_LEN]) -> T) -> Result<T, CoreError> {
        match (&self.state, &self.dek) {
            (VaultState::Unlocked, Some(dek)) => Ok(f(dek)),
            _ => Err(CoreError::Locked),
        }
    }
}

pub type SharedVaultSession = Arc<RwLock<VaultSession>>;

pub fn new_shared_session(state: VaultState) -> SharedVaultSession {
    Arc::new(RwLock::new(VaultSession::new(state)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locking_clears_in_memory_dek() {
        let mut session = VaultSession::new(VaultState::Locked);
        session.unlock(Zeroizing::new([42u8; DEK_LEN]));
        assert!(session.with_dek(|_| ()).is_ok());

        session.lock();
        assert_eq!(session.state(), VaultState::Locked);
        assert_eq!(session.with_dek(|_| ()).err(), Some(CoreError::Locked));
    }

    #[test]
    fn locked_session_rejects_dek_access() {
        let session = VaultSession::new(VaultState::Locked);
        assert_eq!(session.with_dek(|_| ()).err(), Some(CoreError::Locked));
    }

    #[test]
    fn unlock_transitions_state_and_allows_dek_access() {
        let mut session = VaultSession::new(VaultState::Locked);
        session.unlock(Zeroizing::new([1u8; DEK_LEN]));
        assert_eq!(session.state(), VaultState::Unlocked);
        let value = session.with_dek(|dek| dek[0]).unwrap();
        assert_eq!(value, 1);
    }

    #[test]
    fn idle_timeout_locks_the_session() {
        let mut session = VaultSession::new(VaultState::Locked);
        session.unlock(Zeroizing::new([1u8; DEK_LEN]));
        session.last_activity = Instant::now() - INACTIVITY_TIMEOUT - Duration::from_secs(1);

        session.enforce_idle_timeout();
        assert_eq!(session.state(), VaultState::Locked);
    }

    #[test]
    fn touch_resets_idle_timer() {
        let mut session = VaultSession::new(VaultState::Locked);
        session.unlock(Zeroizing::new([1u8; DEK_LEN]));
        session.last_activity = Instant::now() - INACTIVITY_TIMEOUT - Duration::from_secs(1);

        session.touch();
        assert!(!session.is_idle_timed_out());
    }
}
