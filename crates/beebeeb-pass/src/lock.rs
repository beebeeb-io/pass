#![allow(unused_variables, clippy::too_many_arguments)]
//! Lock state on top of core's two-level lock (`core-flows` `flows::lock`, `screen_lock::AttemptState`).
//!
//! "Lock" in Pass drops the master key, pass_root, vault keys and the token from memory (stricter than
//! core's screen level). Unlock by password opens `sealed`; PIN and passkey count as `platform_verified`.
use serde::{Deserialize, Serialize};

use crate::auth::AuthSession;
use crate::error::PassError;
use crate::http::HttpDriver;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockState {
    SignedOut,
    Open,
    ScreenLocked,
    VaultClosed,
}

/// Wrong-password back-off for the current lock screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempts {
    pub failures: u32,
    /// Unix ms before which the next password try is refused; 0 = none.
    pub wait_until_ms: u64,
}

/// Where the session is now.
pub fn lock_state<D: HttpDriver>(auth: &AuthSession<D>) -> LockState {
    todo!("pass-web-36")
}

/// Drops every key and the token from memory; keeps the sealed values in KV.
pub fn lock<D: HttpDriver>(auth: &mut AuthSession<D>) {
    todo!("pass-web-36")
}

/// Opens `sealed` with the password and resumes the sealed session. Honours the back-off
/// ([`Attempts`]); a refused token (401, `TransportError::Http`) means the session ended: full sign-in, the sealed key stays.
pub async fn unlock_password<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    sealed: &[u8],
    password: &str,
    sealed_session: &[u8],
    device_id: &str,
    now_ms: u64,
) -> Result<(), PassError> {
    todo!("pass-web-36")
}

/// Current back-off state.
pub fn attempts() -> Attempts {
    todo!("pass-web-36")
}
