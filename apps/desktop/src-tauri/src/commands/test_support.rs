//! Test-only helpers shared across `commands::*` test modules.

/// The OS keyring entry used for the wrapped DEK ("JobPilot"/"vault_dek") is a single,
/// unnamespaced global resource. Tests that sign up/unlock/lock must not run concurrently
/// with each other or they'll clobber one another's wrapped DEK.
pub static KEYRING_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
