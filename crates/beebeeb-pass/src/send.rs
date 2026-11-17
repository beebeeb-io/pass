#![allow(unused_variables, clippy::too_many_arguments)]
//! Send links: one item snapshot sealed under a random link key that never reaches the server.
//!
//! URL `https://pass.beebeeb.io/s/<send_id>#<b64url(link_key)>`; `AEAD(link_key, json(item), aad = "beebeeb/pass/send/v1" || send_id)`.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::api::PassTransport;
use crate::error::PassError;
use crate::http::HttpDriver;
use crate::model::Item;
use crate::sync::SyncClient;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendCreated {
    pub id: String,
    /// The full link including the `#key` fragment.
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendInfo {
    pub id: String,
    pub expires_at: i64,
    pub max_views: Option<u32>,
    pub views: u32,
    pub has_password: bool,
}

/// `expires_secs` 3600..=2_592_000, `max_views` 1..=100.
pub async fn send_create<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    expires_secs: u64,
    max_views: Option<u32>,
    password: Option<&str>,
) -> Result<SendCreated, PassError> {
    todo!("pass-web-43")
}
pub async fn send_list<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<SendInfo>, PassError> {
    todo!("pass-web-43")
}
pub async fn send_revoke<D: HttpDriver>(auth: &AuthSession<D>, id: &str) -> Result<(), PassError> {
    todo!("pass-web-43")
}
/// Recipient, no sign-in: fetches (public routes) and opens a Send; `key_b64url` is the URL fragment.
pub async fn send_open<D: HttpDriver>(
    driver: &D,
    id: &str,
    key_b64url: &str,
    password: Option<&str>,
) -> Result<Item, PassError> {
    todo!("pass-web-43")
}
