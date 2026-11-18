#![allow(unused_variables)]
//! Passkey sign-in and unlock (WebAuthn PRF). The TS side only calls `navigator.credentials`.
//!
//! `passkey` KV record = core `passkey_seal::PasskeySealedMasterKey` + credential id.
//!
//! All wire shapes come from core (`beebeeb_core::passkey::ceremony`, the server's `/api/v1/auth/passkey/*`
//! routes). This module adds the JSON the browser needs (WebAuthn creation / request options with the PRF
//! extension) and the seal / open of the master key under a PRF output.
//!
//! Blocked on `auth.rs` (not owned by task 39): [`AuthSession`] keeps neither its driver nor the master key
//! reachable from here, so [`passkey_sign_in`], [`passkey_enroll_options`] and [`passkey_seal`] cannot call the
//! server or read the master key yet. They return a stable `PassError::Auth` code; the pure halves
//! ([`sign_in_options_json`], [`sign_in_finish`], [`enroll_options_json`], [`seal_master`], [`open_master`]) are
//! done and tested, so wiring is one line each once `AuthSession` exposes `request()` and `master()`.
use beebeeb_core::kdf::MasterKey;
use beebeeb_core::passkey::ceremony::{self, ExpectedRp, PasskeyError};
use beebeeb_core::passkey_seal::{PasskeySealedMasterKey, open_master_key, seal_master_key};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::auth::AuthSession;
use crate::error::PassError;
use crate::http::HttpDriver;

/// AAD account field of the seal. Pass web seals per browser; the credential id already binds the blob to one
/// account's passkey, so a fixed label keeps the record independent of the account id format.
const SEAL_ACCOUNT: &[u8] = b"beebeeb/pass/web";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasskeyRecord {
    pub credential_id: Vec<u8>,
    /// Serialised core `PasskeySealedMasterKey`.
    pub sealed: Vec<u8>,
}

fn pk(e: PasskeyError) -> PassError {
    PassError::Auth(e.code().to_string())
}

fn expected(rp_id: &str, allow_localhost: bool) -> ExpectedRp {
    if allow_localhost { ExpectedRp::development(rp_id) } else { ExpectedRp::new(rp_id) }
}

/// Seals `master` under the 32-byte PRF output for this credential.
pub fn seal_master(master: &MasterKey, prf_output: &[u8], credential_id: &[u8]) -> Result<PasskeyRecord, PassError> {
    let sealed = seal_master_key(master, prf_output, SEAL_ACCOUNT, credential_id)
        .map_err(|e| PassError::Encrypt(e.to_string()))?;
    Ok(PasskeyRecord { credential_id: credential_id.to_vec(), sealed: sealed.to_bytes() })
}

/// Opens a record with a PRF output. A different PRF output, credential or a changed blob: `PassError::Decrypt`.
pub fn open_master(record: &PasskeyRecord, prf_output: &[u8]) -> Result<MasterKey, PassError> {
    let sealed = PasskeySealedMasterKey::from_bytes(&record.sealed).map_err(|e| PassError::Format(e.to_string()))?;
    open_master_key(&sealed, prf_output, SEAL_ACCOUNT, &record.credential_id).map_err(|_| PassError::Decrypt)
}

/// `register-start`'s answer -> the options JSON for `navigator.credentials.create({publicKey})`, with the PRF
/// extension asked for, plus the server's `reg_id` to hand back at register-finish. Binary fields are base64url.
/// The server's `rp.id` must equal `expected_rp_id` (`passkey_rp_mismatch` otherwise).
pub fn enroll_options_json(answer: &str, expected_rp_id: &str, allow_localhost: bool) -> Result<String, PassError> {
    let v: Value = serde_json::from_str(answer).map_err(|_| PassError::Format("passkey_malformed".into()))?;
    let start = ceremony::parse_registration_start(&v, &expected(expected_rp_id, allow_localhost)).map_err(pk)?;
    let o = &start.options;
    let mut sel = json!({ "userVerification": o.user_verification, "residentKey": o.resident_key });
    if let Some(a) = &o.authenticator_attachment {
        sel["authenticatorAttachment"] = json!(a);
    }
    Ok(json!({
        "reg_id": start.reg_id,
        "publicKey": {
            "rp": { "id": o.rp_id, "name": o.rp_name },
            "user": { "id": ceremony::b64url(&o.user_id), "name": o.user_name, "displayName": o.user_display_name },
            "challenge": ceremony::b64url(&o.challenge),
            "pubKeyCredParams": o.algorithms.iter().map(|a| json!({ "type": "public-key", "alg": a })).collect::<Vec<_>>(),
            "excludeCredentials": o.exclude_credentials.iter()
                .map(|c| json!({ "type": "public-key", "id": ceremony::b64url(c) })).collect::<Vec<_>>(),
            "timeout": o.timeout_ms,
            "authenticatorSelection": sel,
            "attestation": o.attestation,
            "extensions": { "prf": { "eval": { "first": ceremony::b64url(&o.prf.prf_eval_input) } } },
        }
    })
    .to_string())
}

/// `login-start`'s answer -> options JSON for `navigator.credentials.get({publicKey})` with PRF, plus the
/// `auth_state` and `user_id` the finish call echoes (see [`sign_in_finish`]).
pub fn sign_in_options_json(answer: &str, expected_rp_id: &str, allow_localhost: bool) -> Result<String, PassError> {
    let v: Value = serde_json::from_str(answer).map_err(|_| PassError::Format("passkey_malformed".into()))?;
    let start = ceremony::parse_assertion_start(&v, &expected(expected_rp_id, allow_localhost)).map_err(pk)?;
    let o = &start.options;
    Ok(json!({
        "auth_state": start.auth_state,
        "user_id": start.user_id,
        "publicKey": {
            "rpId": o.rp_id,
            "challenge": ceremony::b64url(&o.challenge),
            "allowCredentials": o.allow_credentials.iter()
                .map(|c| json!({ "type": "public-key", "id": ceremony::b64url(c) })).collect::<Vec<_>>(),
            "timeout": o.timeout_ms,
            "userVerification": o.user_verification,
            "extensions": { "prf": { "eval": { "first": ceremony::b64url(&o.prf.prf_eval_input) } } },
        }
    })
    .to_string())
}

/// Checks the assertion JSON the TS side built (`{credential, auth_state, user_id}`, the body of
/// `POST /v1/auth/passkey/login-finish`) and returns `(path, body)` to send.
pub fn sign_in_finish(assertion_json: &str) -> Result<(&'static str, Value), PassError> {
    let v: Value = serde_json::from_str(assertion_json).map_err(|_| PassError::Format("passkey_malformed".into()))?;
    let ok = v.get("credential").is_some_and(Value::is_object)
        && v.get("auth_state").is_some_and(Value::is_string)
        && v.get("user_id").is_some_and(Value::is_string);
    if !ok {
        return Err(PassError::Format("passkey_malformed".into()));
    }
    Ok(("/v1/auth/passkey/login-finish", v))
}

/// The session token from `login-finish`'s answer.
pub fn sign_in_token(answer: &str) -> Result<String, PassError> {
    let v: Value = serde_json::from_str(answer).map_err(|_| PassError::Format("passkey_malformed".into()))?;
    let f = ceremony::parse_login_finish(&v).map_err(pk)?;
    Ok(f.session_token.to_string())
}

const BLOCKED: &str = "passkey_needs_auth_access";

/// Sign in with the assertion JSON the browser produced for the options from the server. A passkey without PRF
/// signs in but unlocks nothing: the password is still needed (PM-A30).
pub async fn passkey_sign_in<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    email: &str,
    assertion_json: &str,
) -> Result<(), PassError> {
    let _ = sign_in_finish(assertion_json)?;
    Err(PassError::Auth(BLOCKED.into()))
}

/// WebAuthn creation options (JSON) for enrolling a passkey with PRF.
pub async fn passkey_enroll_options<D: HttpDriver>(auth: &AuthSession<D>) -> Result<String, PassError> {
    Err(PassError::Auth(BLOCKED.into()))
}

/// Seals the unlocked master key under the PRF output.
pub fn passkey_seal<D: HttpDriver>(
    auth: &AuthSession<D>,
    prf_output: &[u8],
    credential_id: &[u8],
) -> Result<PasskeyRecord, PassError> {
    if !auth.is_unlocked() {
        return Err(PassError::Locked);
    }
    Err(PassError::Auth(BLOCKED.into()))
}

/// Unlocks with the PRF output and resumes the sealed session. The passkey counts as `platform_verified`
/// (screen level only), like the PIN.
pub async fn passkey_unlock<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    record: &PasskeyRecord,
    prf_output: &[u8],
    sealed_session: &[u8],
    device_id: &str,
) -> Result<(), PassError> {
    let master = open_master(record, prf_output)?;
    let token = crate::persist::open_session(&master, device_id, sealed_session)?;
    auth.adopt_session(&token);
    auth.unlock(&master)
}

/// SHA-256 of `data` (clientDataHash for the extension passkey provider).
pub fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(data).into()
}
