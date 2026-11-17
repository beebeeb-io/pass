#![allow(unused_variables, clippy::too_many_arguments)]
//! PIN unlock: 6 digits, with a server-held share so the local blob is useless alone.
//!
//! `a = derive_master_key(pin, salt)`, `verifier = HKDF(a, "beebeeb/pass/pin/verifier/v1")`,
//! `k = HKDF(a || server_share, "beebeeb/pass/pin/key/v1")`, `blob = encrypt_blob(k, master_key)`.
//! The server keeps `sha256(verifier)` and counts failures (3 wrong = row deleted, session revoked).
use beebeeb_core::kdf::MasterKey;
use serde::{Deserialize, Serialize};

use crate::error::PassError;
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

/// True for exactly six ASCII digits.
pub fn pin_valid(pin: &str) -> bool {
    todo!("pass-web-35")
}

/// Sets a PIN while unlocked and online: `POST /v1/pass/pin {device_id, verifier}` -> `server_share`.
pub async fn pin_set<D: HttpDriver>(
    driver: &D,
    master: &MasterKey,
    pin: &str,
    device_id: &str,
) -> Result<PinRecord, PassError> {
    todo!("pass-web-35")
}

/// Unlocks with the PIN: public `POST /v1/pass/pin/unlock`. `Ok(Err(PinFailure))` = a wrong PIN or the
/// third failure (the caller wipes `pin` + `session`); `Err` = network or format errors.
pub async fn pin_unlock<D: HttpDriver>(
    driver: &D,
    record: &PinRecord,
    pin: &str,
    device_id: &str,
) -> Result<Result<MasterKey, PinFailure>, PassError> {
    todo!("pass-web-35")
}

/// `DELETE /v1/pass/pin/{device_id}`.
pub async fn pin_remove<D: HttpDriver>(driver: &D, device_id: &str) -> Result<(), PassError> {
    todo!("pass-web-35")
}
