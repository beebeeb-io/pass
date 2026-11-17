#![allow(unused_variables, clippy::too_many_arguments)]
//! Passkey sign-in and unlock (WebAuthn PRF). The TS side only calls `navigator.credentials`.
//!
//! `passkey` KV record = core `passkey_seal::PasskeySealedMasterKey` + credential id.
use serde::{Deserialize, Serialize};

use crate::auth::AuthSession;
use crate::error::PassError;
use crate::http::HttpDriver;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasskeyRecord {
    pub credential_id: Vec<u8>,
    /// Serialised core `PasskeySealedMasterKey`.
    pub sealed: Vec<u8>,
}

/// Sign in with the assertion JSON the browser produced for the options from the server.
pub async fn passkey_sign_in<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    email: &str,
    assertion_json: &str,
) -> Result<(), PassError> {
    todo!("pass-web-39")
}

/// WebAuthn creation options (JSON) for enrolling a passkey with PRF.
pub async fn passkey_enroll_options<D: HttpDriver>(auth: &AuthSession<D>) -> Result<String, PassError> {
    todo!("pass-web-39")
}

/// Seals the unlocked master key under the PRF output.
pub fn passkey_seal<D: HttpDriver>(
    auth: &AuthSession<D>,
    prf_output: &[u8],
    credential_id: &[u8],
) -> Result<PasskeyRecord, PassError> {
    todo!("pass-web-39")
}

/// Unlocks with the PRF output and resumes the sealed session.
pub async fn passkey_unlock<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    record: &PasskeyRecord,
    prf_output: &[u8],
    sealed_session: &[u8],
    device_id: &str,
) -> Result<(), PassError> {
    todo!("pass-web-39")
}
