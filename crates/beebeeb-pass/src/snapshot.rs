//! Offline snapshot: ciphertext only (vault rows with wrapped keys + encrypted meta, item envelopes), so the
//! password unlock can show items read-only without the network. Items are re-sealed with their own keys on
//! export, the vault keys stay wrapped under `pass_root`: the blob holds no key and no plaintext.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use beebeeb_core::product_keys::ProductKey;

use crate::api::{PassTransport, VaultRow, b64, unb64};
use crate::cache::{CachedItem, PassCache};
use crate::envelope::unwrap_vault_key;
use crate::error::PassError;
use crate::sync::{Seen, SyncClient};

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct SnapItem {
    id: Uuid,
    revision: u64,
    ciphertext: String,
    /// The Beebeeb Pass entry, and the server has it with its secrets in their own envelope too. This copy is sealed again
    /// from memory, so without the word it would look so after a restart.
    #[serde(default, skip_serializing_if = "is_false")]
    entry_sealed: bool,
    /// This copy holds the item's own key. A copy whose key was dropped has not.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    own_key: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_true(b: &bool) -> bool {
    *b
}
fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
struct SnapVault {
    row: VaultRow,
    revision: u64,
    items: Vec<SnapItem>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    v: u32,
    last_synced: u64,
    vaults: Vec<SnapVault>,
    /// Every export that knows whether each row holds its own key writes true here.
    #[serde(default)]
    marked: bool,
}

/// Whether a snapshot was written with the mark of which rows hold their own keys. False when it does not parse.
pub fn snapshot_marked(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Snapshot>(bytes).is_ok_and(|s| s.marked)
}

/// Serialises the client's ciphertext (no plaintext, no keys). A Beebeeb Pass entry that cannot be sealed is left out, and its
/// vault gets revision 0: the next pull reads all of it.
pub fn snapshot_export<T: PassTransport, C: PassCache>(
    client: &SyncClient<T, C>,
) -> Result<Vec<u8>, PassError> {
    let mut vaults = Vec::new();
    for row in client.vault_rows() {
        let mut items = Vec::new();
        let mut whole = true;
        for (id, c) in client.cache().list_items(&row.id)? {
            let entry = c.item.is_key_entry();
            let sealed = match client.seal_item(&row.id, &id, &c.item) {
                Ok(sealed) => sealed,
                Err(_) if entry => {
                    whole = false;
                    continue;
                }
                Err(e) => return Err(e),
            };
            items.push(SnapItem {
                id,
                revision: c.revision,
                ciphertext: b64(&sealed),
                entry_sealed: entry && client.seen(&row.id, &id).is_none(),
                own_key: client.item_key(&row.id, &id).is_some(),
            });
        }
        items.sort_by_key(|i| i.id);
        vaults.push(SnapVault {
            row: row.clone(),
            revision: match whole {
                true => client.cache().vault_revision(&row.id)?,
                false => 0,
            },
            items,
        });
    }
    serde_json::to_vec(&Snapshot {
        v: VERSION,
        last_synced: client.last_synced(),
        vaults,
        marked: true,
    })
    .map_err(|e| PassError::Format(e.to_string()))
}

/// Loads a snapshot into the client: unwraps the vault keys under `pass_root` and fills the cache (a later
/// pull only fetches what changed since). Nothing is applied if any part fails.
pub fn snapshot_load<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    pass_root: &ProductKey,
    bytes: &[u8],
) -> Result<(), PassError> {
    let snap: Snapshot =
        serde_json::from_slice(bytes).map_err(|_| PassError::Format("bad snapshot".into()))?;
    if snap.v != VERSION {
        return Err(PassError::Format("unsupported snapshot version".into()));
    }
    let mut opened = Vec::new();
    let mut unknown = Vec::new();
    for v in &snap.vaults {
        let id = v.row.id;
        let key = unwrap_vault_key(pass_root, &id, &unb64(&v.row.wrapped_key)?)?;
        client.add_vault_key(id, key);
        let mut items = Vec::new();
        for it in &v.items {
            let (item, ik) = client.open_item_keyed(&id, &it.id, &unb64(&it.ciphertext)?)?;
            if item.is_key_entry() && !it.entry_sealed {
                unknown.push((id, it.id, it.revision));
            }
            items.push((
                it.id,
                ik.filter(|_| it.own_key),
                CachedItem {
                    revision: it.revision,
                    item,
                },
            ));
        }
        opened.push((id, v.revision, items));
    }
    for (id, revision, items) in opened {
        for (item_id, ik, c) in items {
            if let Some(ik) = ik {
                client.set_item_key(id, item_id, ik);
            }
            client.cache_mut().put_item(&id, &item_id, c)?;
        }
        client.cache_mut().set_vault_revision(&id, revision)?;
    }
    for (vault, id, revision) in unknown {
        client.mark(&vault, &id, Some((Seen::Unknown, revision)));
    }
    client.set_vault_rows(snap.vaults.into_iter().map(|v| v.row).collect());
    client.set_last_synced(snap.last_synced);
    Ok(())
}

/// Unix ms of the last successful sync recorded in the snapshot; 0 = never.
pub fn last_synced<T: PassTransport, C: PassCache>(client: &SyncClient<T, C>) -> u64 {
    client.last_synced()
}
