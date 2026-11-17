#![allow(unused_variables, clippy::too_many_arguments)]
//! Password health: weak (zxcvbn), reused, http, missing 2FA, old and breached (k-anonymity via our own
//! `GET /v1/pass/breach/{prefix}`; the password never leaves the device).
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::PassTransport;
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::error::PassError;
use crate::http::HttpDriver;
use crate::sync::SyncClient;

/// A flagged item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flag {
    pub vault_id: Uuid,
    pub item_id: Uuid,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HealthReport {
    pub weak: Vec<Flag>,
    /// Groups of items that share a password.
    pub reused: Vec<Vec<Flag>>,
    pub http: Vec<Flag>,
    pub missing_2fa: Vec<Flag>,
    pub old: Vec<Flag>,
    pub breached: Vec<Flag>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Strength {
    /// zxcvbn score 0..=4.
    pub score: u8,
    pub bits: f64,
}

pub async fn health_report<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    now_ms: i64,
) -> Result<HealthReport, PassError> {
    todo!("pass-web-46")
}

/// Number of times `password` appears in the breach corpus (0 = not found).
pub async fn breach_check<D: HttpDriver>(auth: &AuthSession<D>, password: &str) -> Result<u32, PassError> {
    todo!("pass-web-46")
}

pub fn strength(password: &str) -> Strength {
    todo!("pass-web-46")
}
