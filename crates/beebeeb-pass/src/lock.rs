//! Lock state on top of core's two-level lock (`core-flows` `flows::lock`, `screen_lock::AttemptState`).
//!
//! "Lock" in Pass drops the master key, pass_root, vault keys and the token from memory (stricter than
//! core's screen level). Unlock by password opens `sealed`; PIN and passkey count as `platform_verified`.
use std::sync::Mutex;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::screen_lock::{next_try, wait_after_ms, AttemptState, TryDecision};
use core_flows::flows::LockState as CoreLockState;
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

static ATTEMPTS: Mutex<AttemptState> = Mutex::new(AttemptState::new());

fn attempt_guard() -> std::sync::MutexGuard<'static, AttemptState> {
    ATTEMPTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Clears the back-off (a full sign-in, tests).
pub fn reset_attempts() {
    *attempt_guard() = AttemptState::new();
}

/// Where the session is now.
pub fn lock_state<D: HttpDriver>(auth: &AuthSession<D>) -> LockState {
    match auth.core_state() {
        CoreLockState::SignedOut => LockState::SignedOut,
        CoreLockState::Open => LockState::Open,
        CoreLockState::ScreenLocked => LockState::ScreenLocked,
        CoreLockState::VaultClosed => LockState::VaultClosed,
    }
}

/// Drops every key and the token from memory; keeps the sealed values in KV.
pub fn lock<D: HttpDriver>(auth: &mut AuthSession<D>) {
    // A running health report holds decrypted items: stop it. The breach cache (public range answers keyed by
    // prefixes the server already saw) stays for the app session, so unlocking does not repeat every lookup.
    crate::health::end_running_reports();
    auth.apply_ended();
    auth.lock();
}

/// How a locked session was proven by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    /// The account password opened `sealed` (core `password_checked`).
    Password,
    /// PIN or passkey (core `platform_verified`).
    Platform,
}

/// Loads `master` and `token` into a locked session and reports `proof` to core's lock flow. From a state
/// with no screen to open (a fresh page after reload: signed out, or a closed vault) the sealed session
/// itself is the proof of the strong level, as `known_device_unlocked`. A refused token (401) ends the session.
pub async fn resume<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    master: &MasterKey,
    token: &str,
    proof: Proof,
) -> Result<(), PassError> {
    auth.apply_ended();
    if lock_state(auth) == LockState::Open {
        return Ok(());
    }
    if !auth.is_signed_in() {
        auth.adopt_session(token);
    } else {
        auth.adopt_token_only(token);
    }
    // Probe the token: 401 = the server ended the session. Offline or a server error resumes read-only.
    match auth.driver().request("GET", "/v1/pass/vaults", None).await {
        Ok((401, _)) => {
            auth.session_ended();
            return Err(PassError::Transport(crate::TransportError::Http {
                status: 401,
                body: String::new(),
            }));
        }
        Err(crate::TransportError::Http { status: 401, body }) => {
            auth.session_ended();
            return Err(PassError::Transport(crate::TransportError::Http {
                status: 401,
                body,
            }));
        }
        _ => {}
    }
    if let Err(e) = auth.install_keys(master) {
        auth.lock();
        return Err(e);
    }
    let flow = auth.flow_mut();
    let _ = match (flow.state(), proof) {
        (CoreLockState::ScreenLocked, Proof::Password) => flow.password_checked(),
        (CoreLockState::ScreenLocked, Proof::Platform) => flow.platform_verified(),
        _ => flow.known_device_unlocked(),
    };
    Ok(())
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
    auth.apply_ended();
    {
        let mut st = attempt_guard();
        let rebased = st.rebased(now_ms);
        match next_try(&rebased, now_ms) {
            TryDecision::WaitUntil(until) => {
                *st = rebased;
                return Err(PassError::Auth(format!("rate_limited:{until}")));
            }
            TryDecision::LocalCheckOff => {
                *st = rebased;
                return Err(PassError::Auth("local_check_off".into()));
            }
            TryDecision::Allowed => {}
        }
        // Counted BEFORE the check: a page closed mid-Argon2 does not buy a free try.
        *st = rebased.counting_try(now_ms);
    }
    let master = crate::persist::open_master(sealed, password)?;
    reset_attempts();
    let token = crate::persist::open_session(&master, device_id, sealed_session)?;
    resume(auth, &master, &token, Proof::Password).await
}

/// Opens a secret-sealed blob (`persist::seal_master_secret`, HKDF, no Argon2id) with the 32-byte device
/// secret and resumes the sealed session as [`unlock_password`] does. Not a password try: the back-off is
/// untouched. `wrong_format` means the blob is a password blob: the host falls back to `unlock_password`
/// and reseals. A refused token (401) leaves the vault closed.
pub async fn unlock_secret<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    sealed: &[u8],
    secret: &[u8],
    sealed_session: &[u8],
    device_id: &str,
) -> Result<(), PassError> {
    auth.apply_ended();
    let master = crate::persist::open_master_secret(sealed, secret)?;
    let token = crate::persist::open_session(&master, device_id, sealed_session)?;
    resume(auth, &master, &token, Proof::Platform).await
}

/// Current back-off state.
pub fn attempts() -> Attempts {
    let st = *attempt_guard();
    let wait = wait_after_ms(st.failures());
    Attempts {
        failures: st.failures(),
        wait_until_ms: if wait > 0 {
            st.last_failure_ms().saturating_add(wait)
        } else {
            0
        },
    }
}
