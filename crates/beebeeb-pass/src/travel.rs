#![allow(unused_variables, clippy::too_many_arguments)]
//! Travel mode: with it on, vaults not marked travel-safe vanish from the server's list and item routes.
use uuid::Uuid;

use crate::auth::AuthSession;
use crate::error::PassError;
use crate::http::HttpDriver;

/// `GET /v1/pass/settings`.
pub async fn travel_state<D: HttpDriver>(auth: &AuthSession<D>) -> Result<bool, PassError> {
    todo!("pass-web-50")
}
/// `PUT /v1/pass/settings/travel`; turning it off needs a step-up token.
pub async fn travel_set<D: HttpDriver>(auth: &AuthSession<D>, on: bool, confirm_token: Option<&str>) -> Result<(), PassError> {
    todo!("pass-web-50")
}
/// `PUT /v1/pass/vaults/{id}/travel`.
pub async fn vault_travel_safe<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid, safe: bool) -> Result<(), PassError> {
    todo!("pass-web-50")
}
