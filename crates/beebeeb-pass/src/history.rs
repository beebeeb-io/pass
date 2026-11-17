#![allow(unused_variables, clippy::too_many_arguments)]
//! Item history: the server keeps the last 30 ciphertexts per item (365 days); this opens them.
use uuid::Uuid;

use crate::api::PassTransport;
use crate::cache::PassCache;
use crate::error::PassError;
use crate::model::Item;
use crate::sync::{Saved, SyncClient};

/// One past revision, decrypted.
#[derive(Debug, Clone)]
pub struct Revision {
    pub revision: u64,
    pub created_at: i64,
    pub item: Item,
}

/// Newest first.
pub async fn item_history<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
) -> Result<Vec<Revision>, PassError> {
    todo!("pass-web-45")
}

/// Saves the old revision as a new one (history is never rewritten).
pub async fn restore_revision<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    revision: u64,
) -> Result<Saved, PassError> {
    todo!("pass-web-45")
}
