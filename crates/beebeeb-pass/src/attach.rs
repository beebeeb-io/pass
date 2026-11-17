#![allow(unused_variables, clippy::too_many_arguments)]
//! Attachments: 4 MiB chunks encrypted under the per-attachment key (core `file_encrypt` / `chunk_stream`),
//! uploaded as octet-stream via [`HttpDriver::request_bytes`]. The key and chunk count live in the item JSON.
use uuid::Uuid;

use crate::api::PassTransport;
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::error::PassError;
use crate::http::HttpDriver;
use crate::sync::SyncClient;

/// The attachment entry stored in the item JSON (mirrors `Item.attachments[]`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub chunks: u32,
    /// base64 attachment key.
    pub key: String,
}

/// Plaintext chunk size.
pub const CHUNK_SIZE: usize = 4 * 1024 * 1024;

/// Encrypts and uploads `bytes`, then saves the item with the new attachment entry.
/// `on_progress(done_chunks, total_chunks)` is called after each chunk.
pub async fn attach_upload<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    name: &str,
    mime: &str,
    bytes: &[u8],
    on_progress: &mut dyn FnMut(u32, u32),
) -> Result<Attachment, PassError> {
    todo!("pass-web-44")
}

pub async fn attach_download<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    attachment_id: &str,
) -> Result<Vec<u8>, PassError> {
    todo!("pass-web-44")
}

pub async fn attach_delete<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    attachment_id: &str,
) -> Result<(), PassError> {
    todo!("pass-web-44")
}

/// `GET /v1/pass/usage`: `(used_bytes, quota_bytes)`.
pub async fn usage<D: HttpDriver>(auth: &AuthSession<D>) -> Result<(u64, u64), PassError> {
    todo!("pass-web-44")
}
