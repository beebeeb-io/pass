//! HTTP wire types (JSON, bytes as standard base64) and the transport the sync client talks through.
//! The HTTP implementation is `http::HttpTransport`; tests use a fake server.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{PassError, TransportError};

pub fn b64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}
pub fn unb64(s: &str) -> Result<Vec<u8>, PassError> {
    STANDARD
        .decode(s)
        .map_err(|_| PassError::Format("bad base64".into()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Manager,
    Editor,
    Viewer,
}

/// `GET /v1/pass/vaults` row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultRow {
    pub id: Uuid,
    pub role: Role,
    pub wrapped_key: String,
    pub encrypted_meta: String,
    pub revision: u64,
    /// RFC 3339 time the vault was made (`2026-12-23T22:15:04Z`); absent on an older server.
    #[serde(default)]
    pub created_at: Option<String>,
    /// The owner marked it safe for travel; absent on an older server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub travel_safe: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultList {
    pub vaults: Vec<VaultRow>,
}

/// `POST /v1/pass/vaults` body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateVault {
    pub id: Uuid,
    pub wrapped_key: String,
    pub encrypted_meta: String,
}

/// `PUT /v1/pass/vaults/{id}` body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateVault {
    pub encrypted_meta: String,
    pub base_revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevisionResponse {
    pub revision: u64,
}

/// A tombstone has `deleted: true` and no `ciphertext`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemRow {
    pub id: Uuid,
    pub revision: u64,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ciphertext: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemsResponse {
    pub items: Vec<ItemRow>,
    pub revision: u64,
}

/// `PUT .../items/{item_id}` body; `base_revision` 0 = create.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutItem {
    pub ciphertext: String,
    pub base_revision: u64,
}

/// One entry of `POST .../items/bulk`: the single write's body plus the item id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkEntry {
    pub id: Uuid,
    pub ciphertext: String,
    pub base_revision: u64,
}

/// `POST /v1/pass/vaults/{id}/items/bulk` body: 1 to [`BULK_MAX_ITEMS`] entries, under [`BULK_MAX_BYTES`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkRequest {
    pub items: Vec<BulkEntry>,
}

pub const BULK_MAX_ITEMS: usize = 200;
/// The server takes 1 MiB of body; chunks stay under this.
pub const BULK_MAX_BYTES: usize = 900 * 1024;

/// One result of a bulk write, in request order. `status`: created, updated, unchanged or rejected
/// (`error`: revision_conflict + `current_revision`, payload_too_large, invalid_ciphertext, duplicate_id,
/// limit_reached).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkResult {
    pub id: Uuid,
    pub status: String,
    #[serde(default)]
    pub revision: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub current_revision: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkResponse {
    pub revision: u64,
    pub results: Vec<BulkResult>,
}

/// `POST /v1/pass/vaults/{id}/items/bulk-delete` body: 1 to [`BULK_DELETE_MAX_IDS`] item ids of one vault.
/// No `base_revision`: the call is an explicit erase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkDeleteRequest {
    pub ids: Vec<Uuid>,
}

pub const BULK_DELETE_MAX_IDS: usize = 200;

/// One result of a bulk delete, in request order. `status`: `deleted` (with the tombstone's `revision`) or
/// `not_found` (no live item with this id in the vault: already gone; nothing changed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkDeleteResult {
    pub id: Uuid,
    pub status: String,
    #[serde(default)]
    pub revision: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkDeleteResponse {
    pub revision: u64,
    pub results: Vec<BulkDeleteResult>,
}

/// `GET /v1/pass/vaults/{id}/usage`: the sealed last-use blob (null until first put) and its version.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageBlob {
    pub blob: Option<String>,
    pub version: u64,
}

/// `PUT .../usage` body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutUsage {
    pub blob: String,
    pub expected_version: u64,
}

/// 409 body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictBody {
    pub current_revision: u64,
}

/// One kept past revision of an item (`GET .../items/{id}/history`), newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryRow {
    pub revision: u64,
    pub ciphertext: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryResponse {
    pub revisions: Vec<HistoryRow>,
}

/// Async so the wasm fetch driver and a blocking native driver share one sync client.
/// Futures are not required to be `Send` (JS futures are not).
#[allow(async_fn_in_trait)]
pub trait PassTransport {
    async fn list_vaults(&self) -> Result<VaultList, TransportError>;
    /// 201 `{id, revision}`; returns the revision.
    async fn create_vault(&self, body: &CreateVault) -> Result<u64, TransportError>;
    async fn update_vault(
        &self,
        vault_id: &Uuid,
        body: &UpdateVault,
    ) -> Result<u64, TransportError>;
    async fn list_items(
        &self,
        vault_id: &Uuid,
        since: u64,
    ) -> Result<ItemsResponse, TransportError>;
    async fn put_item(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        body: &PutItem,
    ) -> Result<u64, TransportError>;
    async fn delete_item(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        base_revision: u64,
    ) -> Result<u64, TransportError>;
    /// Past revisions of an item. Defaults to unsupported so existing fakes keep compiling.
    async fn item_history(
        &self,
        _vault_id: &Uuid,
        _item_id: &Uuid,
    ) -> Result<HistoryResponse, TransportError> {
        Err(TransportError::Network(
            "item history is not supported by this transport".into(),
        ))
    }
    /// Deletes a vault (owner only). Defaults to unsupported.
    async fn delete_vault(
        &self,
        _vault_id: &Uuid,
        _base_revision: u64,
    ) -> Result<(), TransportError> {
        Err(TransportError::Network(
            "vault delete is not supported by this transport".into(),
        ))
    }

    /// Writes up to [`BULK_MAX_ITEMS`] items in one call (one transaction, one rate-limit token).
    /// Defaults to unsupported (501); an older server answers 404 or 405.
    async fn put_items_bulk(
        &self,
        _vault_id: &Uuid,
        _body: &BulkRequest,
    ) -> Result<BulkResponse, TransportError> {
        Err(unsupported())
    }

    /// Deletes up to [`BULK_DELETE_MAX_IDS`] items of one vault in one call (one transaction, one
    /// rate-limit token). Defaults to unsupported (501); an older server answers 404 or 405.
    async fn delete_items_bulk(
        &self,
        _vault_id: &Uuid,
        _body: &BulkDeleteRequest,
    ) -> Result<BulkDeleteResponse, TransportError> {
        Err(unsupported())
    }

    /// The vault's sealed last-use blob (standard base64) and its version. Defaults to none, version 0.
    async fn usage_get(&self, _vault_id: &Uuid) -> Result<UsageBlob, TransportError> {
        Ok(UsageBlob::default())
    }
    /// Replaces the vault's sealed last-use blob; returns the new version. A stale `expected_version` is
    /// `TransportError::Conflict { current_revision: <current version> }`. Not an item: no item revision.
    async fn usage_put(
        &self,
        _vault_id: &Uuid,
        _sealed_b64: &str,
        _expected_version: u64,
    ) -> Result<u64, TransportError> {
        Err(unsupported())
    }

    // Attachments. Defaults are 501 (never `Network`: that would trigger the snapshot fallbacks in sync).
    async fn attachment_create(
        &self,
        _vault_id: &Uuid,
        _item_id: &Uuid,
        _attachment_id: &str,
        _stored_size: u64,
        _chunks: u32,
    ) -> Result<(), TransportError> {
        Err(unsupported())
    }
    async fn attachment_put_chunk(
        &self,
        _vault_id: &Uuid,
        _item_id: &Uuid,
        _attachment_id: &str,
        _index: u32,
        _frame: &[u8],
    ) -> Result<(), TransportError> {
        Err(unsupported())
    }
    async fn attachment_complete(
        &self,
        _vault_id: &Uuid,
        _item_id: &Uuid,
        _attachment_id: &str,
    ) -> Result<(), TransportError> {
        Err(unsupported())
    }
    async fn attachment_get_chunk(
        &self,
        _vault_id: &Uuid,
        _item_id: &Uuid,
        _attachment_id: &str,
        _index: u32,
    ) -> Result<Vec<u8>, TransportError> {
        Err(unsupported())
    }
    /// An absent attachment is `Ok`.
    async fn attachment_delete(
        &self,
        _vault_id: &Uuid,
        _item_id: &Uuid,
        _attachment_id: &str,
    ) -> Result<(), TransportError> {
        Err(unsupported())
    }
}

fn unsupported() -> TransportError {
    TransportError::Http {
        status: 501,
        body: "unsupported".into(),
    }
}
