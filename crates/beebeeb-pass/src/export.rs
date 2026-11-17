#![allow(unused_variables, clippy::too_many_arguments)]
//! Export: encrypted Pass file (ZIP, AES-256 entries, 7-Zip compatible) and unencrypted CSV.
//!
//! The ZIP holds `beebeeb-pass.json` (all chosen vaults, items v2) plus attachments; re-importable (format `beebeeb`).
use uuid::Uuid;

use crate::api::PassTransport;
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::error::PassError;
use crate::http::HttpDriver;
use crate::sync::SyncClient;

pub async fn export_encrypted<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    file_password: &str,
) -> Result<Vec<u8>, PassError> {
    todo!("pass-web-47")
}

/// Header `title,type,username,password,url,totp,notes,tags,vault`; needs a step-up token.
pub async fn export_csv<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    confirm_token: &str,
) -> Result<Vec<u8>, PassError> {
    todo!("pass-web-47")
}
