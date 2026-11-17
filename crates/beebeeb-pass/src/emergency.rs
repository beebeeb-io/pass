#![allow(unused_variables, clippy::too_many_arguments)]
//! Emergency access: `pass_root` wrapped to the grantee; the server releases it after the wait or approval.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::PassTransport;
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::error::PassError;
use crate::http::HttpDriver;
use crate::model::Item;
use crate::sync::SyncClient;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Grant {
    pub id: String,
    pub email: String,
    /// True when this account is the grantor.
    pub mine: bool,
    pub wait_days: u32,
    /// "invited" | "accepted" | "active" | "requested" | "released".
    pub status: String,
    pub requested_at: Option<i64>,
}

/// A read-only vault opened through a released grant.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmergencyVault {
    pub vault_id: Uuid,
    pub name: String,
    pub items: Vec<(Uuid, Item)>,
}

pub async fn emergency_list<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<Grant>, PassError> {
    todo!("pass-web-49")
}
pub async fn emergency_invite<D: HttpDriver>(auth: &AuthSession<D>, email: &str, wait_days: u32) -> Result<(), PassError> {
    todo!("pass-web-49")
}
/// Grantor confirms an accepted grantee: wraps `pass_root` to them.
pub async fn emergency_confirm<D: HttpDriver>(auth: &AuthSession<D>, id: &str) -> Result<(), PassError> {
    todo!("pass-web-49")
}
pub async fn emergency_request<D: HttpDriver>(auth: &AuthSession<D>, id: &str) -> Result<(), PassError> {
    todo!("pass-web-49")
}
pub async fn emergency_decide<D: HttpDriver>(auth: &AuthSession<D>, id: &str, approve: bool) -> Result<(), PassError> {
    todo!("pass-web-49")
}
/// Grantee: opens the released grant and reads the grantor's vaults (never writes).
pub async fn emergency_open<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    id: &str,
) -> Result<Vec<EmergencyVault>, PassError> {
    todo!("pass-web-49")
}
