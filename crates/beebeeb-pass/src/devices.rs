#![allow(unused_variables, clippy::too_many_arguments)]
//! Sessions, devices and the activity log; the `revoke` secret that lets a locked browser sign itself out.
use serde::{Deserialize, Serialize};

use crate::auth::AuthSession;
use crate::error::PassError;
use crate::http::HttpDriver;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub device_name: String,
    pub client: String,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityEntry {
    pub id: String,
    pub kind: String,
    pub at: i64,
    pub device_name: Option<String>,
    pub ip_region: Option<String>,
}

/// One page of activity plus the cursor for the next (None = end).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityPage {
    pub entries: Vec<ActivityEntry>,
    pub next: Option<String>,
}

pub async fn sessions<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<SessionInfo>, PassError> {
    todo!("pass-web-40")
}
pub async fn revoke_session<D: HttpDriver>(auth: &AuthSession<D>, id: &str) -> Result<(), PassError> {
    todo!("pass-web-40")
}
/// Revokes every session except this one (`logout-all`).
pub async fn revoke_others<D: HttpDriver>(auth: &AuthSession<D>) -> Result<(), PassError> {
    todo!("pass-web-40")
}
pub async fn devices<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<SessionInfo>, PassError> {
    todo!("pass-web-40")
}
pub async fn activity<D: HttpDriver>(auth: &AuthSession<D>, cursor: Option<&str>) -> Result<ActivityPage, PassError> {
    todo!("pass-web-40")
}
/// `POST /v1/pass/devices {device_id, revoke_hash}`; returns the 32-byte revoke secret to store in KV `revoke`.
pub async fn register_device<D: HttpDriver>(auth: &AuthSession<D>, device_id: &str) -> Result<Vec<u8>, PassError> {
    todo!("pass-web-40")
}
/// Unauthenticated: signs a locked browser out with its stored secret (`POST /v1/pass/devices/{id}/revoke`).
pub async fn revoke_with_secret<D: HttpDriver>(driver: &D, device_id: &str, secret: &[u8]) -> Result<(), PassError> {
    todo!("pass-web-40")
}
