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
    let rows = client.fetch_history(vault_id, item_id).await?;
    let mut out = Vec::with_capacity(rows.len());
    for (revision, sealed, created_at) in rows {
        // An old version can have another key than the item has now, so its key is not kept.
        let item = match client.open_item_keyed(vault_id, item_id, &sealed) {
            Ok((item, _)) => item,
            // A version of a later Pass: the others are still shown.
            Err(PassError::Format(_)) => continue,
            Err(e) => return Err(e),
        };
        out.push(Revision {
            revision,
            created_at,
            item,
        });
    }
    Ok(out)
}

/// Saves the old revision as a new one (history is never rewritten). The item stays where it is now, in the trash,
/// in the archive or in neither, whatever the old revision was. The Beebeeb Pass entry is refused (`key_entry_protected`).
pub async fn restore_revision<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    revision: u64,
) -> Result<Saved, PassError> {
    let rows = client.fetch_history(vault_id, item_id).await?;
    let (_, sealed, _) = rows
        .into_iter()
        .find(|r| r.0 == revision)
        .ok_or_else(|| PassError::Format(format!("no revision {revision}")))?;
    let (mut item, ik) = client.open_item_keyed(vault_id, item_id, &sealed)?;
    // Sync's pull inside `put_over_current` sees the live item; bump `updated` past it so the restore sorts newest.
    let live = client
        .cache()
        .get_item(vault_id, item_id)?
        .map(|c| c.item.updated)
        .unwrap_or(0);
    item.updated = item.updated.max(live + 1);
    client.put_over_current(vault_id, item_id, item, ik).await
}
