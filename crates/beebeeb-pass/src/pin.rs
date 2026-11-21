//! PIN unlock: 6 digits, with a server-held share so the local blob is useless alone.
//!
//! `a = derive_master_key(pin, salt)`, `verifier = HKDF(a, "beebeeb/pass/pin/verifier/v1")`,
//! `k = HKDF(a || server_share, "beebeeb/pass/pin/key/v1")`, `blob = encrypt_blob(k, master_key)`.
//! The server keeps `sha256(verifier)` and counts failures (3 wrong = row deleted, session revoked).
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use beebeeb_core::kdf::MasterKey;
use hkdf::Hkdf;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::{Zeroize, Zeroizing};

use crate::error::PassError;
use crate::error::TransportError;
use crate::http::HttpDriver;

/// The record stored under KV `pin`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinRecord {
    pub v: u8,
    pub salt: Vec<u8>,
    pub blob: Vec<u8>,
}

/// Why a PIN unlock failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinFailure {
    /// Wrong PIN; `attempts_left` of 3 remain.
    Wrong { attempts_left: u8 },
    /// Third failure (HTTP 410): the server deleted the PIN and revoked the session; wipe `pin` + `session`.
    Exhausted,
}

const SALT_LEN: usize = 16;
const INFO_VERIFIER: &[u8] = b"beebeeb/pass/pin/verifier/v1";
const INFO_KEY: &[u8] = b"beebeeb/pass/pin/key/v1";

/// True for exactly six ASCII digits.
pub fn pin_valid(pin: &str) -> bool {
    pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit())
}

fn fmt<E: std::fmt::Display>(e: E) -> PassError {
    PassError::Format(e.to_string())
}

/// The device id goes into a URL path: refuse anything but a UUID-like token.
fn check_device_id(device_id: &str) -> Result<(), PassError> {
    let ok = !device_id.is_empty()
        && device_id.len() <= 64
        && device_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(PassError::Format("bad device id".into()))
    }
}

fn hkdf32(ikm: &[u8], info: &[u8]) -> Result<Zeroizing<[u8; 32]>, PassError> {
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(None, ikm)
        .expand(info, &mut out[..])
        .map_err(fmt)?;
    Ok(out)
}

/// `a = Argon2id(pin, salt)` (core's `derive_master_key`).
fn derive_a(pin: &str, salt: &[u8]) -> Result<Zeroizing<[u8; 32]>, PassError> {
    let a = beebeeb_core::kdf::derive_master_key(pin, salt).map_err(fmt)?;
    Ok(a.to_bytes())
}

/// The verifier sent to the server (base64), derived from `a` alone.
fn verifier_b64(a: &[u8; 32]) -> Result<Zeroizing<String>, PassError> {
    let v = hkdf32(a, INFO_VERIFIER)?;
    Ok(Zeroizing::new(STANDARD.encode(&v[..])))
}

/// `k = HKDF(a || server_share, "beebeeb/pass/pin/key/v1")`.
fn blob_key(a: &[u8; 32], share: &[u8]) -> Result<Zeroizing<[u8; 32]>, PassError> {
    let mut ikm = Zeroizing::new(Vec::with_capacity(32 + share.len()));
    ikm.extend_from_slice(a);
    ikm.extend_from_slice(share);
    hkdf32(&ikm, INFO_KEY)
}

fn parse_share(text: &str) -> Result<Zeroizing<Vec<u8>>, PassError> {
    #[derive(Deserialize)]
    struct Share {
        server_share: String,
    }
    let mut r: Share =
        serde_json::from_str(text).map_err(|_| PassError::Format("bad pin response".into()))?;
    let share = STANDARD
        .decode(&r.server_share)
        .map_err(|_| PassError::Format("bad server share".into()));
    r.server_share.zeroize();
    let share = Zeroizing::new(share?);
    if share.len() != 32 {
        return Err(PassError::Format("bad server share".into()));
    }
    Ok(share)
}

fn body(device_id: &str, verifier: &str) -> Result<String, PassError> {
    serde_json::to_string(&serde_json::json!({ "device_id": device_id, "verifier": verifier }))
        .map_err(fmt)
}

fn http_err(status: u16) -> PassError {
    // The body is dropped on purpose: it could carry a share.
    TransportError::Http {
        status,
        body: String::new(),
    }
    .into()
}

/// Sets a PIN while unlocked and online: `POST /v1/pass/pin {device_id, verifier}` -> `server_share`.
pub async fn pin_set<D: HttpDriver>(
    driver: &D,
    master: &MasterKey,
    pin: &str,
    device_id: &str,
) -> Result<PinRecord, PassError> {
    if !pin_valid(pin) {
        return Err(PassError::Format("pin must be 6 digits".into()));
    }
    check_device_id(device_id)?;
    let mut salt = [0u8; SALT_LEN];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    let a = derive_a(pin, &salt)?;
    let verifier = verifier_b64(&a)?;
    let req = body(device_id, &verifier)?;
    let (status, text) = driver.request("POST", "/v1/pass/pin", Some(req)).await?;
    let text = Zeroizing::new(text);
    if !(200..300).contains(&status) {
        return Err(http_err(status));
    }
    let share = parse_share(&text)?;
    let k = blob_key(&a, &share)?;
    let blob = beebeeb_core::blob::encrypt_blob(&k, &master.to_bytes()[..])
        .map_err(|e| PassError::Encrypt(e.to_string()))?;
    Ok(PinRecord {
        v: 1,
        salt: salt.to_vec(),
        blob,
    })
}

/// Unlocks with the PIN: public `POST /v1/pass/pin/unlock`. `Ok(Err(PinFailure))` = a wrong PIN or the
/// third failure (the caller wipes `pin` + `session`); `Err` = network or format errors.
pub async fn pin_unlock<D: HttpDriver>(
    driver: &D,
    record: &PinRecord,
    pin: &str,
    device_id: &str,
) -> Result<Result<MasterKey, PinFailure>, PassError> {
    if !pin_valid(pin) {
        return Err(PassError::Format("pin must be 6 digits".into()));
    }
    check_device_id(device_id)?;
    if record.v != 1 || record.salt.len() != SALT_LEN {
        return Err(PassError::Format("unknown pin record".into()));
    }
    let a = derive_a(pin, &record.salt)?;
    let verifier = verifier_b64(&a)?;
    let req = body(device_id, &verifier)?;
    let (status, text) = driver
        .request_public("POST", "/v1/pass/pin/unlock", Some(req))
        .await?;
    let text = Zeroizing::new(text);
    match status {
        200..=299 => {
            let share = parse_share(&text)?;
            let k = blob_key(&a, &share)?;
            let plain = beebeeb_core::blob::decrypt_blob(&k, &record.blob)
                .map_err(|_| PassError::Decrypt)?;
            let plain = Zeroizing::new(plain);
            let bytes: [u8; 32] = plain[..].try_into().map_err(|_| PassError::Decrypt)?;
            // `from_bytes` zeroizes its copy of the source array.
            Ok(Ok(MasterKey::from_bytes(bytes)))
        }
        401 => {
            #[derive(Deserialize)]
            struct Left {
                attempts_left: u8,
            }
            let attempts_left = serde_json::from_str::<Left>(&text)
                .map(|l| l.attempts_left)
                .unwrap_or(0);
            Ok(Err(PinFailure::Wrong { attempts_left }))
        }
        410 => Ok(Err(PinFailure::Exhausted)),
        status => Err(http_err(status)),
    }
}

/// `DELETE /v1/pass/pin/{device_id}`.
pub async fn pin_remove<D: HttpDriver>(driver: &D, device_id: &str) -> Result<(), PassError> {
    check_device_id(device_id)?;
    let (status, _) = driver
        .request("DELETE", &format!("/v1/pass/pin/{device_id}"), None)
        .await?;
    // 404: already gone.
    if (200..300).contains(&status) || status == 404 {
        Ok(())
    } else {
        Err(http_err(status))
    }
}
