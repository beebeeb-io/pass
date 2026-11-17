#![allow(unused_variables, clippy::too_many_arguments)]
//! Sharing vaults (roles, transfer) and single items, with sealed key wrap to the recipient
//! (core `share_flow::seal_file_key_for_member`).
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::{PassTransport, Role};
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::error::PassError;
use crate::http::HttpDriver;
use crate::sync::SyncClient;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Member {
    pub user_id: String,
    pub email: String,
    pub role: Role,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Invite {
    pub id: String,
    pub vault_id: Uuid,
    pub vault_name: Option<String>,
    pub role: Role,
    pub inviter_email: String,
    /// "pending" (awaiting accept), "accepted" (awaiting the owner's key wrap), "ready" (finish).
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedItem {
    pub share_id: String,
    pub vault_id: Uuid,
    pub item_id: Uuid,
    pub role: Role,
    pub from_email: String,
}

pub async fn members<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid) -> Result<Vec<Member>, PassError> {
    todo!("pass-web-41")
}
pub async fn invite<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid, email: &str, role: Role) -> Result<(), PassError> {
    todo!("pass-web-41")
}
pub async fn invites<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<Invite>, PassError> {
    todo!("pass-web-41")
}
pub async fn accept_invite<D: HttpDriver>(auth: &AuthSession<D>, invite_id: &str) -> Result<(), PassError> {
    todo!("pass-web-41")
}
/// Owner/manager: wraps the vault key for the invitee's public key and posts it.
pub async fn approve_invite<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    invite_id: &str,
) -> Result<(), PassError> {
    todo!("pass-web-41")
}
/// Invitee: opens the wrapped key and stores it re-wrapped under their own `pass_root`.
pub async fn finish_invite<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    invite_id: &str,
) -> Result<(), PassError> {
    todo!("pass-web-41")
}
/// Safety number of both public keys (core `share_flow::safety`).
pub async fn fingerprint<D: HttpDriver>(auth: &AuthSession<D>, user_id: &str) -> Result<String, PassError> {
    todo!("pass-web-41")
}
pub async fn set_role<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid, user_id: &str, role: Role) -> Result<(), PassError> {
    todo!("pass-web-41")
}
pub async fn remove_member<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid, user_id: &str) -> Result<(), PassError> {
    todo!("pass-web-41")
}
pub async fn transfer_ownership<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid, user_id: &str) -> Result<(), PassError> {
    todo!("pass-web-41")
}
pub async fn leave_vault<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid) -> Result<(), PassError> {
    todo!("pass-web-41")
}
/// Shares one item (wraps its item key for the recipient).
pub async fn share_item<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    email: &str,
    role: Role,
) -> Result<(), PassError> {
    todo!("pass-web-42")
}
pub async fn shared_items<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<SharedItem>, PassError> {
    todo!("pass-web-42")
}
