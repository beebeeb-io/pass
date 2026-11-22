//! Unlock with a passkey (WebAuthn PRF). The TS side only calls `navigator.credentials`.
//!
//! The credential is local to Pass (no server registration). The PRF output seals the master key on this
//! device (core `passkey_seal`), like the PIN. The `passkey` KV record = sealed master key + credential id.
use beebeeb_core::kdf::MasterKey;
use beebeeb_core::passkey::{ceremony, prf_eval_input};
use beebeeb_core::passkey_seal::{PasskeySealedMasterKey, open_master_key, seal_master_key};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::auth::AuthSession;
use crate::error::PassError;
use crate::http::HttpDriver;
use crate::lock::{self, Proof};

/// AAD account field of the seal. Pass seals per device; the credential id already binds the blob to one
/// passkey, so a fixed label keeps the record independent of the account id format.
const SEAL_ACCOUNT: &[u8] = b"beebeeb/pass/web";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasskeyRecord {
    pub credential_id: Vec<u8>,
    /// Serialised core `PasskeySealedMasterKey`.
    pub sealed: Vec<u8>,
}

/// Seals `master` under the 32-byte PRF output for this credential.
pub fn seal_master(
    master: &MasterKey,
    prf_output: &[u8],
    credential_id: &[u8],
) -> Result<PasskeyRecord, PassError> {
    let sealed = seal_master_key(master, prf_output, SEAL_ACCOUNT, credential_id)
        .map_err(|e| PassError::Encrypt(e.to_string()))?;
    Ok(PasskeyRecord {
        credential_id: credential_id.to_vec(),
        sealed: sealed.to_bytes(),
    })
}

/// Opens a record with a PRF output. A different PRF output, credential or a changed blob: `PassError::Decrypt`.
pub fn open_master(record: &PasskeyRecord, prf_output: &[u8]) -> Result<MasterKey, PassError> {
    let sealed = PasskeySealedMasterKey::from_bytes(&record.sealed)
        .map_err(|e| PassError::Format(e.to_string()))?;
    open_master_key(&sealed, prf_output, SEAL_ACCOUNT, &record.credential_id)
        .map_err(|_| PassError::Decrypt)
}

/// Decodes a base64url credential id (padding tolerated).
pub fn credential_id_bytes(id: &str) -> Result<Vec<u8>, PassError> {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(id.trim_end_matches('='))
        .map_err(|_| PassError::Format("bad_credential_id".into()))
}

fn prf_ext() -> serde_json::Value {
    json!({ "prf": { "eval": { "first": ceremony::b64url(&prf_eval_input()) } } })
}

/// `navigator.credentials.create({publicKey})` options for a local passkey: no `rp.id` (the browser takes the
/// page's host or the extension id), random user id and challenge, ES256 + RS256, UV required, not discoverable.
pub fn enroll_options_json() -> String {
    let mut user_id = [0u8; 16];
    let mut challenge = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut user_id);
    rand::rngs::OsRng.fill_bytes(&mut challenge);
    json!({
        "publicKey": {
            "rp": { "name": "Beebeeb Pass" },
            "user": { "id": ceremony::b64url(&user_id), "name": "Beebeeb Pass", "displayName": "Beebeeb Pass" },
            "challenge": ceremony::b64url(&challenge),
            "pubKeyCredParams": [
                { "type": "public-key", "alg": -7 },
                { "type": "public-key", "alg": -257 },
            ],
            "timeout": 60000,
            "authenticatorSelection": { "userVerification": "required", "residentKey": "discouraged" },
            "attestation": "none",
            "extensions": prf_ext(),
        }
    })
    .to_string()
}

/// `navigator.credentials.get({publicKey})` options to unlock with the credential (base64url id).
pub fn unlock_options_json(credential_id: &str) -> String {
    let mut challenge = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut challenge);
    json!({
        "publicKey": {
            "challenge": ceremony::b64url(&challenge),
            "allowCredentials": [{ "type": "public-key", "id": credential_id }],
            "timeout": 60000,
            "userVerification": "required",
            "extensions": prf_ext(),
        }
    })
    .to_string()
}

/// Seals the unlocked session's master key under the PRF output. `Locked` when the session holds no key.
pub fn passkey_seal<D: HttpDriver>(
    auth: &AuthSession<D>,
    prf_output: &[u8],
    credential_id: &[u8],
) -> Result<PasskeyRecord, PassError> {
    let master = auth.master_key().ok_or(PassError::Locked)?;
    seal_master(master, prf_output, credential_id)
}

/// Opens the record with the PRF output, opens the sealed session, and resumes it. The passkey counts as
/// `platform_verified` (screen level only), like the PIN. A 401 ends the session; offline resumes.
pub async fn passkey_unlock<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    record: &PasskeyRecord,
    prf_output: &[u8],
    sealed_session: &[u8],
    device_id: &str,
) -> Result<(), PassError> {
    let master = open_master(record, prf_output)?;
    let token = crate::persist::open_session(&master, device_id, sealed_session)?;
    lock::resume(auth, &master, &token, Proof::Platform).await
}

/// SHA-256 of `data` (clientDataHash for the extension passkey provider).
pub fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(data).into()
}
