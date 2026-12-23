//! The one sync client (native and wasm): async over [`PassTransport`], same merge and cache.
//! Sync client: pull since a revision, push with `base_revision`, and on 409 refetch and merge.

use std::collections::HashMap;

use uuid::Uuid;

use beebeeb_core::product_keys::ProductKey;

use crate::api::{
    BulkDeleteRequest, BulkDeleteResponse, BulkDeleteResult, BulkEntry, CreateVault, PassTransport,
    PutItem, Role, UpdateVault, VaultRow, b64, unb64,
};
use crate::cache::{CachedItem, PassCache};
use crate::envelope::{
    self, ItemKey, VaultKey, decrypt_item_keyed, decrypt_vault_meta, encrypt_item_with_key,
    encrypt_vault_meta,
};
use crate::error::{PassError, TransportError};
use crate::merge::{MergePolicy, merge_items};
use crate::model::{Item, ItemType, VaultMeta};
use crate::usage::{USAGE_BLOB_ID, UsageMap};

use serde::Serialize;

const USAGE_PUT_TRIES: usize = 4;

const MAX_ATTEMPTS: usize = 4;
/// Server limit per vault.
pub const MAX_ITEMS_PER_VAULT: usize = 10_000;
/// Status of a bulk delete result for an id the client kept back: the Beebeeb Pass entry.
pub const PROTECTED: &str = "protected";
/// Error code of a write the Beebeeb Pass entry refuses (trashing it).
pub const KEY_ENTRY_PROTECTED: &str = "key_entry_protected";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PullReport {
    pub updated: Vec<Uuid>,
    pub deleted: Vec<Uuid>,
    pub revision: u64,
}

/// The outcome of a save: the item as stored and whether a merge was needed.
#[derive(Debug, PartialEq, Eq)]
pub struct Saved {
    pub item: Item,
    pub revision: u64,
    pub merged: bool,
}

/// A vault as listed by the server, with its key unwrapped and its meta opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VaultInfo {
    pub id: Uuid,
    pub role: Role,
    pub revision: u64,
    pub name: String,
    pub icon: String,
    pub color: String,
}

/// One row of a stateless pull: the opened item, or a tombstone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemoteItem {
    pub id: Uuid,
    pub revision: u64,
    pub deleted: bool,
    pub item: Option<Item>,
}

pub struct SyncClient<T: PassTransport, C: PassCache> {
    transport: T,
    cache: C,
    policy: MergePolicy,
    keys: HashMap<Uuid, VaultKey>,
    /// Per-item keys of envelope v2, learned on open and kept across edits. A v1 item has none until
    /// its next save mints one.
    item_keys: HashMap<(Uuid, Uuid), ItemKey>,
    /// Revision of the tombstone the server holds per (vault, item): the base to recreate over it.
    tombstones: HashMap<(Uuid, Uuid), u64>,
    /// Vault rows (wrapped key, encrypted meta) as last listed, for the offline snapshot.
    rows: Vec<VaultRow>,
    /// `rows` is the server's own answer, not a copy the host loaded.
    rows_live: bool,
    /// Unix ms of the last successful sync, set by the host (no clock here: wasm has none); 0 = never.
    last_synced: u64,
    /// Last-use maps as last merged, per vault (see `usage`). Kept so an offline use is not lost.
    usage: HashMap<Uuid, UsageMap>,
}

impl<T: PassTransport, C: PassCache> SyncClient<T, C> {
    pub fn new(transport: T, cache: C, policy: MergePolicy) -> Self {
        Self {
            transport,
            cache,
            policy,
            keys: HashMap::new(),
            item_keys: HashMap::new(),
            tombstones: HashMap::new(),
            rows: Vec::new(),
            rows_live: false,
            last_synced: 0,
            usage: HashMap::new(),
        }
    }

    /// Drops every unwrapped vault key (they zeroize on drop). The cache holds decrypted items: the
    /// caller replaces or clears it on lock.
    pub fn lock(&mut self) {
        self.keys.clear();
        self.item_keys.clear();
    }

    /// Forgets one vault at once (left it, or access revoked): its key (zeroised on drop), item keys,
    /// tombstones and cached items. Later calls for it fail with `UnknownVault` ("no access").
    pub fn drop_vault(&mut self, vault_id: &Uuid) -> Result<(), PassError> {
        self.keys.remove(vault_id);
        self.item_keys.retain(|(v, _), _| v != vault_id);
        self.tombstones.retain(|(v, _), _| v != vault_id);
        self.rows.retain(|r| &r.id != vault_id);
        self.usage.remove(vault_id);
        for (id, _) in self.cache.list_items(vault_id)? {
            self.cache.remove_item(vault_id, &id)?;
        }
        Ok(())
    }

    /// The vault key, if unwrapped.
    pub fn vault_key(&self, vault_id: &Uuid) -> Option<&VaultKey> {
        self.keys.get(vault_id)
    }

    /// The item key this client knows for an item (v2 items it opened or saved).
    pub fn item_key(&self, vault_id: &Uuid, item_id: &Uuid) -> Option<&ItemKey> {
        self.item_keys.get(&(*vault_id, *item_id))
    }

    /// Remember an item key learned through [`Self::open_item_keyed`] (the `&self` open paths cannot).
    pub fn set_item_key(&mut self, vault_id: Uuid, item_id: Uuid, key: ItemKey) {
        self.item_keys.insert((vault_id, item_id), key);
    }

    /// Like `open_item`, also returning the item key of a v2 envelope.
    pub fn open_item_keyed(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        sealed: &[u8],
    ) -> Result<(Item, Option<ItemKey>), PassError> {
        decrypt_item_keyed(self.key(vault_id)?, vault_id, item_id, sealed)
    }

    /// Seal with the item's known key, or a fresh one (not remembered: `&self`).
    fn seal(&self, vault_id: &Uuid, item_id: &Uuid, item: &Item) -> Result<Vec<u8>, PassError> {
        let vk = self.key(vault_id)?;
        match self.item_keys.get(&(*vault_id, *item_id)) {
            Some(ik) => encrypt_item_with_key(vk, ik, vault_id, item_id, item),
            None => encrypt_item_with_key(vk, &ItemKey::generate(), vault_id, item_id, item),
        }
    }

    pub fn cache(&self) -> &C {
        &self.cache
    }
    pub fn cache_mut(&mut self) -> &mut C {
        &mut self.cache
    }
    /// The vault rows as last listed (or loaded from a snapshot).
    pub fn vault_rows(&self) -> &[VaultRow] {
        &self.rows
    }
    pub fn set_vault_rows(&mut self, rows: Vec<VaultRow>) {
        self.rows = rows;
        self.rows_live = false;
    }
    /// True when the last listing came from the server (false: offline, or rows from a loaded copy).
    pub fn vault_rows_live(&self) -> bool {
        self.rows_live
    }
    pub fn last_synced(&self) -> u64 {
        self.last_synced
    }
    pub fn set_last_synced(&mut self, unix_ms: u64) {
        self.last_synced = unix_ms;
    }
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// Make an unwrapped vault key known to the client (after `unwrap_vault_key`).
    pub fn add_vault_key(&mut self, vault_id: Uuid, key: VaultKey) {
        self.keys.insert(vault_id, key);
    }

    fn key(&self, vault_id: &Uuid) -> Result<&VaultKey, PassError> {
        self.keys
            .get(vault_id)
            .ok_or(PassError::UnknownVault(*vault_id))
    }

    fn open_usage(&self, vault_id: &Uuid, b64s: &str) -> Result<UsageMap, PassError> {
        let item =
            decrypt_item_keyed(self.key(vault_id)?, vault_id, &USAGE_BLOB_ID, &unb64(b64s)?)?.0;
        serde_json::from_str(&item.notes).map_err(|e| crate::error::json_err(&e))
    }

    /// Merges the transport's blob into the in-memory map (newest per key wins). A transport without one, or
    /// offline, leaves the memory map as is.
    /// Returns the version to put against (0 when there is no blob or no transport support).
    async fn merge_usage(&mut self, vault_id: &Uuid) -> Result<u64, PassError> {
        self.key(vault_id)?;
        match self.transport.usage_get(vault_id).await {
            Ok(r) => {
                if let Some(s) = r.blob {
                    // An unreadable blob (corrupt, other key) is not a permanent failure: skip it, the
                    // next put (against `r.version`) replaces it with the in-memory map.
                    if let Ok(remote) = self.open_usage(vault_id, &s) {
                        self.usage.entry(*vault_id).or_default().merge(&remote);
                    }
                }
                Ok(r.version)
            }
            Err(TransportError::Network(_)) => Ok(0),
            Err(TransportError::Http {
                status: 404 | 501, ..
            }) => Ok(0),
            Err(e) => Err(e.into()),
        }
    }

    /// Records that `key` was used for the item at `at_ms`: merges what the transport holds, adds the use,
    /// prunes (20 keys per item, 400 days) and writes the sealed map back. Not an item write: no revision, no
    /// history. A failed network write keeps the use in memory and is not an error.
    pub async fn record_use(
        &mut self,
        vault_id: &Uuid,
        item_id: &str,
        key: &str,
        at_ms: i64,
    ) -> Result<(), PassError> {
        let mut version = self.merge_usage(vault_id).await?;
        let map = self.usage.entry(*vault_id).or_default();
        if !map.record(item_id, key, at_ms) {
            return Ok(());
        }
        map.prune(map.newest());
        // A put against a stale version conflicts: re-read, merge (newest wins), seal again, retry.
        for _ in 0..USAGE_PUT_TRIES {
            let map = self.usage.entry(*vault_id).or_default();
            let mut blob = Item::new(ItemType::Custom, "usage", 0);
            blob.notes =
                serde_json::to_string(&*map).map_err(|e| PassError::Format(e.to_string()))?;
            let sealed = encrypt_item_with_key(
                self.key(vault_id)?,
                &ItemKey::generate(),
                vault_id,
                &USAGE_BLOB_ID,
                &blob,
            )?;
            match self
                .transport
                .usage_put(vault_id, &b64(&sealed), version)
                .await
            {
                Ok(_) => return Ok(()),
                Err(TransportError::Conflict { .. }) => {
                    version = self.merge_usage(vault_id).await?;
                    let map = self.usage.entry(*vault_id).or_default();
                    map.prune(map.newest());
                }
                Err(TransportError::Network(_)) => return Ok(()),
                Err(TransportError::Http {
                    status: 404 | 501, ..
                }) => return Ok(()),
                Err(e) => return Err(e.into()),
            }
        }
        // Still losing the race: the use stays in memory and goes out with the next one.
        Ok(())
    }

    /// Item id, then key, then last-used ms, merged with what the transport holds.
    pub async fn last_used(
        &mut self,
        vault_id: &Uuid,
    ) -> Result<
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, i64>>,
        PassError,
    > {
        self.merge_usage(vault_id).await?;
        Ok(self.usage.get(vault_id).cloned().unwrap_or_default().0)
    }

    /// Create a vault: the caller passes the key already wrapped (`wrap_vault_key`). Returns its revision.
    pub async fn create_vault(
        &mut self,
        id: Uuid,
        key: VaultKey,
        wrapped_key: &[u8],
        meta: &VaultMeta,
    ) -> Result<u64, PassError> {
        let encrypted_meta = encrypt_vault_meta(&key, &id, meta)?;
        let rev = self
            .transport
            .create_vault(&CreateVault {
                id,
                wrapped_key: b64(wrapped_key),
                encrypted_meta: b64(&encrypted_meta),
            })
            .await?;
        self.keys.insert(id, key);
        Ok(rev)
    }

    /// Rename or re-icon a vault. A 409 is surfaced: meta has no field merge.
    pub async fn update_vault_meta(
        &self,
        id: &Uuid,
        meta: &VaultMeta,
        base_revision: u64,
    ) -> Result<u64, PassError> {
        let sealed = encrypt_vault_meta(self.key(id)?, id, meta)?;
        Ok(self
            .transport
            .update_vault(
                id,
                &UpdateVault {
                    encrypted_meta: b64(&sealed),
                    base_revision,
                },
            )
            .await?)
    }

    pub fn open_vault_meta(
        &self,
        id: &Uuid,
        encrypted_meta_b64: &str,
    ) -> Result<VaultMeta, PassError> {
        decrypt_vault_meta(self.key(id)?, id, &unb64(encrypted_meta_b64)?)
    }

    /// List the account's vaults, unwrapping each vault key under `pass_root` and opening its meta.
    pub async fn list_vaults(
        &mut self,
        pass_root: &ProductKey,
    ) -> Result<Vec<VaultInfo>, PassError> {
        let (list, live) = match self.transport.list_vaults().await {
            Ok(l) => (l, true),
            // Offline, or the server is down (5xx), with a loaded snapshot: serve the vault rows it brought (their keys
            // are already unwrapped).
            Err(
                TransportError::Network(_)
                | TransportError::Http {
                    status: 500..=599, ..
                },
            ) if !self.rows.is_empty() => (
                crate::api::VaultList {
                    vaults: self.rows.clone(),
                },
                false,
            ),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::with_capacity(list.vaults.len());
        // A vault we knew that the listing no longer has: membership is gone, drop its key now.
        let gone: Vec<Uuid> = self
            .rows
            .iter()
            .map(|r| r.id)
            .filter(|id| !list.vaults.iter().any(|r| r.id == *id))
            .collect();
        for id in gone {
            self.drop_vault(&id)?;
        }
        self.rows = list.vaults.clone();
        self.rows_live = live;
        for row in list.vaults {
            let key = envelope::unwrap_vault_key(pass_root, &row.id, &unb64(&row.wrapped_key)?)?;
            let meta = decrypt_vault_meta(&key, &row.id, &unb64(&row.encrypted_meta)?)?;
            self.keys.insert(row.id, key);
            out.push(VaultInfo {
                id: row.id,
                role: row.role,
                revision: row.revision,
                name: meta.name,
                icon: meta.icon,
                color: meta.color,
            });
        }
        Ok(out)
    }

    /// Create a vault with a fresh key wrapped under `pass_root`. Returns `(id, revision)`.
    pub async fn create_new_vault(
        &mut self,
        pass_root: &ProductKey,
        meta: &VaultMeta,
    ) -> Result<(Uuid, u64), PassError> {
        let id = Uuid::new_v4();
        let key = VaultKey::generate();
        let wrapped = envelope::wrap_vault_key(pass_root, &id, &key)?;
        let rev = self.create_vault(id, key, &wrapped, meta).await?;
        Ok((id, rev))
    }

    /// Register a fresh vault key without network; returns the wrapped key.
    pub fn new_local_vault(
        &mut self,
        pass_root: &ProductKey,
        id: Uuid,
    ) -> Result<Vec<u8>, PassError> {
        let key = VaultKey::generate();
        let wrapped = envelope::wrap_vault_key(pass_root, &id, &key)?;
        self.keys.insert(id, key);
        Ok(wrapped)
    }

    pub fn seal_item(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: &Item,
    ) -> Result<Vec<u8>, PassError> {
        self.seal(vault_id, item_id, item)
    }

    pub fn open_item(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        sealed: &[u8],
    ) -> Result<Item, PassError> {
        Ok(decrypt_item_keyed(self.key(vault_id)?, vault_id, item_id, sealed)?.0)
    }

    /// Stateless fetch of everything since `since`, opened. Touches neither cache nor revision.
    /// Returns `(vault revision, rows)`.
    pub async fn fetch_since(
        &self,
        vault_id: &Uuid,
        since: u64,
    ) -> Result<(u64, Vec<RemoteItem>), PassError> {
        match self.fetch_live(vault_id, since).await {
            // Offline: the cached items for a caller that has seen nothing yet. One that is at a revision already gets
            // "nothing new" there: the cache can be older than what it saw (it keeps no tombstones either), so its rows
            // would put old values and deleted items back.
            Err(PassError::Transport(TransportError::Network(_)))
                if self.keys.contains_key(vault_id) && !self.rows.is_empty() =>
            {
                if since > 0 {
                    return Ok((since, Vec::new()));
                }
                let mut rows = Vec::new();
                for (id, c) in self.cache.list_items(vault_id)? {
                    rows.push(RemoteItem {
                        id,
                        revision: c.revision,
                        deleted: false,
                        item: Some(c.item),
                    });
                }
                Ok((self.cache.vault_revision(vault_id)?, rows))
            }
            r => r,
        }
    }

    /// `fetch_since` with only the server's own answer: no network is an error, never "nothing new".
    pub async fn fetch_live(
        &self,
        vault_id: &Uuid,
        since: u64,
    ) -> Result<(u64, Vec<RemoteItem>), PassError> {
        let resp = self.transport.list_items(vault_id, since).await?;
        let mut rows = Vec::with_capacity(resp.items.len());
        for row in &resp.items {
            let item = match (&row.ciphertext, row.deleted) {
                (Some(ct), false) => {
                    Some(decrypt_item_keyed(self.key(vault_id)?, vault_id, &row.id, &unb64(ct)?)?.0)
                }
                (None, false) => {
                    return Err(PassError::Format("live item without ciphertext".into()));
                }
                _ => None,
            };
            rows.push(RemoteItem {
                id: row.id,
                revision: row.revision,
                deleted: row.deleted,
                item,
            });
        }
        Ok((resp.revision, rows))
    }

    /// Mirrors a full (`since` 0) stateless fetch into the cache, so the offline snapshot has the items. Rows the
    /// fetch did not return are dropped from the cache.
    pub fn record_full_fetch(
        &mut self,
        vault_id: &Uuid,
        revision: u64,
        rows: &[RemoteItem],
    ) -> Result<(), PassError> {
        let live: std::collections::HashSet<Uuid> = rows
            .iter()
            .filter(|r| !r.deleted && r.item.is_some())
            .map(|r| r.id)
            .collect();
        for (id, _) in self.cache.list_items(vault_id)? {
            if !live.contains(&id) {
                self.cache.remove_item(vault_id, &id)?;
            }
        }
        for r in rows {
            if let (false, Some(item)) = (r.deleted, r.item.clone()) {
                self.cache.put_item(
                    vault_id,
                    &r.id,
                    CachedItem {
                        revision: r.revision,
                        item,
                    },
                )?;
            }
        }
        self.cache.set_vault_revision(vault_id, revision)
    }

    /// Drops one item from the cache (a stateless save or delete changed it on the server), so the next use pulls it fresh.
    pub fn forget_cached(&mut self, vault_id: &Uuid, item_id: &Uuid) -> Result<(), PassError> {
        self.cache.remove_item(vault_id, item_id)
    }

    /// One PUT at an explicit base revision (0 creates); a 409 is returned as is, with no merge.
    pub async fn put_at(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: &Item,
        base_revision: u64,
    ) -> Result<u64, PassError> {
        let sealed = self.seal(vault_id, item_id, item)?;
        let body = PutItem {
            ciphertext: b64(&sealed),
            base_revision,
        };
        Ok(self.transport.put_item(vault_id, item_id, &body).await?)
    }

    /// One DELETE at an explicit base revision; a 409 is returned as is.
    pub async fn delete_at(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        base_revision: u64,
    ) -> Result<u64, PassError> {
        Ok(self
            .transport
            .delete_item(vault_id, item_id, base_revision)
            .await?)
    }

    /// Fetch everything changed since the cached revision and apply it. All-or-nothing on the revision:
    /// if any item fails to open, the cached revision does not advance and the error is returned.
    pub async fn pull(&mut self, vault_id: &Uuid) -> Result<PullReport, PassError> {
        let since = self.cache.vault_revision(vault_id)?;
        let resp = self.transport.list_items(vault_id, since).await?;
        let mut report = PullReport {
            revision: resp.revision,
            ..Default::default()
        };
        // Decrypt everything first so a bad item leaves the cache untouched.
        let mut apply = Vec::new();
        let mut new_keys = Vec::new();
        for row in &resp.items {
            if row.deleted {
                apply.push((row.id, None, row.revision));
            } else {
                let ct = row
                    .ciphertext
                    .as_deref()
                    .ok_or_else(|| PassError::Format("live item without ciphertext".into()))?;
                let (item, ik) =
                    decrypt_item_keyed(self.key(vault_id)?, vault_id, &row.id, &unb64(ct)?)?;
                if let Some(ik) = ik {
                    new_keys.push((row.id, ik));
                }
                apply.push((
                    row.id,
                    Some(CachedItem {
                        revision: row.revision,
                        item,
                    }),
                    row.revision,
                ));
            }
        }
        for (id, ik) in new_keys {
            self.item_keys.insert((*vault_id, id), ik);
        }
        for (id, c, rev) in apply {
            match c {
                None => {
                    self.item_keys.remove(&(*vault_id, id));
                    self.cache.remove_item(vault_id, &id)?;
                    self.tombstones.insert((*vault_id, id), rev);
                    report.deleted.push(id);
                }
                Some(c) => {
                    self.tombstones.remove(&(*vault_id, id));
                    self.cache.put_item(vault_id, &id, c)?;
                    report.updated.push(id);
                }
            }
        }
        self.cache
            .set_vault_revision(vault_id, resp.revision.max(since))?;
        Ok(report)
    }

    /// The bulk entry that writes `item` (sealed with its item key, a new one remembered for a new id) at
    /// the base the cache or a known tombstone gives. Nothing is sent.
    pub fn bulk_entry(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: &Item,
    ) -> Result<BulkEntry, PassError> {
        let base_revision = match self.cache.get_item(vault_id, item_id)? {
            Some(c) => c.revision,
            None => self
                .tombstones
                .get(&(*vault_id, *item_id))
                .copied()
                .unwrap_or(0),
        };
        self.item_keys
            .entry((*vault_id, *item_id))
            .or_insert_with(ItemKey::generate);
        Ok(BulkEntry {
            id: *item_id,
            ciphertext: b64(&self.seal(vault_id, item_id, item)?),
            base_revision,
        })
    }

    /// Records an item the server took (bulk `created`/`updated`/`unchanged`) at `revision`, as `save_item` does.
    pub fn bulk_saved(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: Item,
        revision: u64,
    ) -> Result<(), PassError> {
        self.tombstones.remove(&(*vault_id, *item_id));
        self.cache
            .put_item(vault_id, item_id, CachedItem { revision, item })
    }

    /// Create or update an item. `base_revision` comes from the cache (0 if not cached). On 409 it pulls,
    /// merges field by field with the cached base, and retries; under `Surface` a real conflict is an error.
    pub async fn save_item(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: Item,
    ) -> Result<Saved, PassError> {
        let base = self.cache.get_item(vault_id, item_id)?;
        // Not cached: if the server holds a tombstone for this id, its revision is the base that recreates it.
        let base_rev = match base.as_ref() {
            Some(c) => c.revision,
            None => self
                .tombstones
                .get(&(*vault_id, *item_id))
                .copied()
                .unwrap_or(0),
        };
        if base.is_none() && self.cache.list_items(vault_id)?.len() >= MAX_ITEMS_PER_VAULT {
            return Err(PassError::Limit(format!(
                "vault has {MAX_ITEMS_PER_VAULT} items"
            )));
        }
        let base_item = base.map(|c| c.item);
        let policy = self.policy;
        self.save_loop(vault_id, item_id, item, base_item, base_rev, policy)
            .await
    }

    /// `save_item` for an editor: `base_item` / `base_revision` are the copy the user started from (the merge base
    /// and the revision the put is made against), not whatever the cache holds, so an edit of another field on
    /// another device merges and the same field is `Conflict` under `Surface`, whatever the client's own policy.
    /// `base_revision` 0 creates. A stale revision pulls, merges and retries.
    pub async fn save_item_from(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: Item,
        base_item: Option<Item>,
        base_revision: u64,
        policy: MergePolicy,
    ) -> Result<Saved, PassError> {
        self.save_loop(vault_id, item_id, item, base_item, base_revision, policy)
            .await
    }

    async fn save_loop(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: Item,
        base_item: Option<Item>,
        mut base_rev: u64,
        policy: MergePolicy,
    ) -> Result<Saved, PassError> {
        let mut to_write = item;
        let mut merged = false;
        for _ in 0..MAX_ATTEMPTS {
            self.item_keys
                .entry((*vault_id, *item_id))
                .or_insert_with(ItemKey::generate);
            let sealed = self.seal(vault_id, item_id, &to_write)?;
            let body = PutItem {
                ciphertext: b64(&sealed),
                base_revision: base_rev,
            };
            match self.transport.put_item(vault_id, item_id, &body).await {
                Ok(rev) => {
                    self.tombstones.remove(&(*vault_id, *item_id));
                    self.cache.put_item(
                        vault_id,
                        item_id,
                        CachedItem {
                            revision: rev,
                            item: to_write.clone(),
                        },
                    )?;
                    return Ok(Saved {
                        item: to_write,
                        revision: rev,
                        merged,
                    });
                }
                Err(TransportError::Conflict { .. }) => {
                    self.pull(vault_id).await?;
                    merged = true;
                    match self.cache.get_item(vault_id, item_id)? {
                        Some(remote) => {
                            // Moved to the trash since the editor's base: merging would hide the edit there.
                            if policy == MergePolicy::Surface
                                && base_item.as_ref().is_some_and(|b| b.trashed.is_none())
                                && remote.item.trashed.is_some()
                            {
                                return Err(PassError::Conflict {
                                    item_id: *item_id,
                                    fields: vec!["trashed".into()],
                                });
                            }
                            to_write =
                                merge_items(base_item.as_ref(), &to_write, &remote.item, policy)
                                    .map_err(|fields| PassError::Conflict {
                                        item_id: *item_id,
                                        fields,
                                    })?;
                            base_rev = remote.revision;
                        }
                        None => {
                            // Deleted remotely (or never visible): under Surface the caller decides;
                            // otherwise the edit wins and the item is recreated.
                            if policy == MergePolicy::Surface && base_item.is_some() {
                                return Err(PassError::Conflict {
                                    item_id: *item_id,
                                    fields: vec!["deleted".into()],
                                });
                            }
                            // Recreate over the tombstone: its revision is the base (0 would be a 409).
                            base_rev = self.tombstone_revision(vault_id, item_id).await?;
                        }
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(PassError::Transport(TransportError::Conflict {
            current_revision: base_rev,
        }))
    }

    /// The tombstone revision for an item: as seen by this client, else found with a full listing
    /// (e.g. after a restart, when the cached vault revision is already past it). 0 = no tombstone.
    async fn tombstone_revision(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
    ) -> Result<u64, PassError> {
        if let Some(r) = self.tombstones.get(&(*vault_id, *item_id)) {
            return Ok(*r);
        }
        let resp = self.transport.list_items(vault_id, 0).await?;
        let rev = resp
            .items
            .iter()
            .find(|r| r.id == *item_id && r.deleted)
            .map(|r| r.revision)
            .unwrap_or(0);
        if rev != 0 {
            self.tombstones.insert((*vault_id, *item_id), rev);
        }
        Ok(rev)
    }

    /// Hard-delete an item (the server keeps a tombstone). A 409 means someone edited it: pull, and retry
    /// against the new revision only under last-writer-wins (the delete is the later action).
    pub async fn delete_item(&mut self, vault_id: &Uuid, item_id: &Uuid) -> Result<u64, PassError> {
        let mut base_rev = self
            .cache
            .get_item(vault_id, item_id)?
            .map(|c| c.revision)
            .unwrap_or(0);
        for _ in 0..MAX_ATTEMPTS {
            match self
                .transport
                .delete_item(vault_id, item_id, base_rev)
                .await
            {
                Ok(rev) => {
                    self.item_keys.remove(&(*vault_id, *item_id));
                    self.cache.remove_item(vault_id, item_id)?;
                    self.tombstones.insert((*vault_id, *item_id), rev);
                    return Ok(rev);
                }
                Err(TransportError::Conflict { .. })
                    if self.policy == MergePolicy::LastWriterWins =>
                {
                    self.pull(vault_id).await?;
                    match self.cache.get_item(vault_id, item_id)? {
                        Some(c) => base_rev = c.revision,
                        None => return self.cache.vault_revision(vault_id),
                    }
                }
                Err(TransportError::Conflict { .. }) => {
                    self.pull(vault_id).await?;
                    return Err(PassError::Conflict {
                        item_id: *item_id,
                        fields: vec!["edited".into()],
                    });
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(PassError::Transport(TransportError::Conflict {
            current_revision: base_rev,
        }))
    }

    /// Hard-deletes up to [`crate::api::BULK_DELETE_MAX_IDS`] items of one vault in one call, whatever their revision
    /// (an explicit erase). Each `deleted` id leaves the cache and is remembered as a tombstone; a
    /// `not_found` id was already gone on the server and is left to the next pull. The transport's error
    /// comes back as is (a server without the route answers 404 or 405).
    ///
    /// The Beebeeb Pass entry (an [`ItemType::Account`] item the cache holds) is never sent: it comes back
    /// in place with status [`PROTECTED`] and no revision. When every id is the entry, nothing is sent.
    pub async fn delete_items_bulk(
        &mut self,
        vault_id: &Uuid,
        ids: &[Uuid],
    ) -> Result<BulkDeleteResponse, PassError> {
        let mut send = Vec::with_capacity(ids.len());
        let mut kept = std::collections::HashSet::new();
        for id in ids {
            if self.is_account_entry(vault_id, id)? {
                kept.insert(*id);
            } else {
                send.push(*id);
            }
        }
        let mut resp = if send.is_empty() {
            BulkDeleteResponse {
                revision: self.cache.vault_revision(vault_id)?,
                results: Vec::new(),
            }
        } else {
            self.transport
                .delete_items_bulk(vault_id, &BulkDeleteRequest { ids: send })
                .await?
        };
        if !kept.is_empty() {
            // Put the kept ids back in request order, so a caller that lines results up with its ids still can.
            let mut sent = resp.results.into_iter();
            let mut results = Vec::with_capacity(ids.len());
            for id in ids {
                if kept.contains(id) {
                    results.push(BulkDeleteResult {
                        id: *id,
                        status: PROTECTED.into(),
                        revision: None,
                    });
                } else if let Some(r) = sent.next() {
                    results.push(r);
                }
            }
            results.extend(sent);
            resp.results = results;
        }
        for r in &resp.results {
            if let ("deleted", Some(rev)) = (r.status.as_str(), r.revision) {
                self.item_keys.remove(&(*vault_id, r.id));
                self.cache.remove_item(vault_id, &r.id)?;
                self.tombstones.insert((*vault_id, r.id), rev);
            }
        }
        Ok(resp)
    }
}

/// Task 44: vault delete, move between vaults, trash purge, and the raw history fetch.
impl<T: PassTransport, C: PassCache> SyncClient<T, C> {
    /// Deletes a vault (owner only) and forgets its key and cached items.
    pub async fn delete_vault(
        &mut self,
        vault_id: &Uuid,
        base_revision: u64,
    ) -> Result<(), PassError> {
        self.transport.delete_vault(vault_id, base_revision).await?;
        self.keys.remove(vault_id);
        self.item_keys.retain(|(v, _), _| v != vault_id);
        self.tombstones.retain(|(v, _), _| v != vault_id);
        for (id, _) in self.cache.list_items(vault_id)? {
            self.cache.remove_item(vault_id, &id)?;
        }
        Ok(())
    }

    /// Past revisions as the server holds them: `(revision, sealed bytes, created_at)`, newest first.
    pub(crate) async fn fetch_history(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
    ) -> Result<Vec<(u64, Vec<u8>, i64)>, PassError> {
        let resp = self.transport.item_history(vault_id, item_id).await?;
        let mut rows = resp
            .revisions
            .iter()
            .map(|r| Ok((r.revision, unb64(&r.ciphertext)?, r.created_at)))
            .collect::<Result<Vec<_>, PassError>>()?;
        rows.sort_by_key(|r| std::cmp::Reverse(r.0));
        Ok(rows)
    }

    /// Writes `item` as a new revision of an existing item at the revision the server holds now
    /// (pulls first). Keeps the item key. Used by restore, which must not merge.
    pub(crate) async fn put_over_current(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: Item,
        item_key: Option<ItemKey>,
    ) -> Result<Saved, PassError> {
        self.pull(vault_id).await?;
        let cur = self
            .cache
            .get_item(vault_id, item_id)?
            .ok_or_else(|| PassError::Format("item does not exist".into()))?;
        if let Some(k) = item_key {
            self.item_keys.insert((*vault_id, *item_id), k);
        }
        let rev = self.put_at(vault_id, item_id, &item, cur.revision).await?;
        self.cache.put_item(
            vault_id,
            item_id,
            CachedItem {
                revision: rev,
                item: item.clone(),
            },
        )?;
        Ok(Saved {
            item,
            revision: rev,
            merged: false,
        })
    }

    /// Moves an item to another vault: the same item key is re-wrapped under the target vault key
    /// (the target write comes first, so a failure never loses the item), then the source copy is
    /// deleted. Returns the item's revision in the target vault.
    pub async fn move_item(
        &mut self,
        from: &Uuid,
        to: &Uuid,
        item_id: &Uuid,
    ) -> Result<u64, PassError> {
        if from == to {
            return Err(PassError::Format(
                "source and target vault are the same".into(),
            ));
        }
        self.key(to)?;
        self.pull(from).await?;
        self.pull(to).await?;
        let src = self
            .cache
            .get_item(from, item_id)?
            .ok_or_else(|| PassError::Format("item does not exist".into()))?;
        if src.item.is_key_entry() {
            return Err(crate::model::key_entry_protected());
        }
        if self.cache.get_item(to, item_id)?.is_some() {
            return Err(PassError::Format(
                "item already exists in the target vault".into(),
            ));
        }
        if self.cache.list_items(to)?.len() >= MAX_ITEMS_PER_VAULT {
            return Err(PassError::Limit(format!(
                "vault has {MAX_ITEMS_PER_VAULT} items"
            )));
        }
        let ik = self
            .item_keys
            .get(&(*from, *item_id))
            .map(|k| ItemKey::from_bytes(*k.as_bytes()))
            .unwrap_or_else(ItemKey::generate);
        self.item_keys.insert((*to, *item_id), ik);
        let base = self.tombstone_revision(to, item_id).await?;
        let rev = self.put_at(to, item_id, &src.item, base).await?;
        self.tombstones.remove(&(*to, *item_id));
        self.cache.put_item(
            to,
            item_id,
            CachedItem {
                revision: rev,
                item: src.item,
            },
        )?;
        self.delete_item(from, item_id).await?;
        Ok(rev)
    }

    /// Deletes (normal deletes, tombstoned) every item of the vault trashed at or before `cutoff_ms`.
    /// Pulls first. Returns the purged ids; younger trash, live items and the Beebeeb Pass entry
    /// ([`ItemType::Account`], even trashed) are left alone.
    pub async fn purge_trash(
        &mut self,
        vault_id: &Uuid,
        cutoff_ms: i64,
    ) -> Result<Vec<Uuid>, PassError> {
        self.pull(vault_id).await?;
        let due: Vec<Uuid> = self
            .cache
            .list_items(vault_id)?
            .into_iter()
            .filter(|(_, c)| c.item.item_type != ItemType::Account)
            .filter(|(_, c)| c.item.trashed.is_some_and(|t| t <= cutoff_ms))
            .map(|(id, _)| id)
            .collect();
        let mut purged = Vec::with_capacity(due.len());
        for id in due {
            self.delete_item(vault_id, &id).await?;
            purged.push(id);
        }
        Ok(purged)
    }
}

/// Task 71: soft delete. The `trashed` mark web and desktop use for their Trash, written as any edit.
impl<T: PassTransport, C: PassCache> SyncClient<T, C> {
    /// The item is the Beebeeb Pass entry, as the cache knows it (an item not cached is not).
    fn is_account_entry(&self, vault_id: &Uuid, item_id: &Uuid) -> Result<bool, PassError> {
        Ok(self
            .cache
            .get_item(vault_id, item_id)?
            .is_some_and(|c| c.item.item_type == ItemType::Account))
    }

    /// Moves an item to the trash: sets its `trashed` mark to `at_ms` and writes it at `base_revision`
    /// (sealed with its own item key). Nothing else changes, so a restore gives the item back as it was.
    /// Returns the new revision; an item already in the trash is left as is (its revision comes back). A
    /// stale `base_revision` is the transport's `Conflict` with the current one, nothing written. The
    /// Beebeeb Pass entry is refused (`Format(KEY_ENTRY_PROTECTED)`): it is never in the trash.
    pub async fn trash_item(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        base_revision: u64,
        at_ms: i64,
    ) -> Result<u64, PassError> {
        self.set_trashed(vault_id, item_id, base_revision, Some(at_ms))
            .await
    }

    /// Takes an item out of the trash: clears its `trashed` mark and writes it at `base_revision`.
    /// Returns the new revision; an item not in the trash is left as is. Conflicts as `trash_item`.
    pub async fn restore_item(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        base_revision: u64,
    ) -> Result<u64, PassError> {
        self.set_trashed(vault_id, item_id, base_revision, None)
            .await
    }

    async fn set_trashed(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        base_revision: u64,
        mark: Option<i64>,
    ) -> Result<u64, PassError> {
        let mut item = self.item_at(vault_id, item_id, base_revision).await?;
        if mark.is_some() && item.item_type == ItemType::Account {
            return Err(PassError::Format(KEY_ENTRY_PROTECTED.into()));
        }
        if item.trashed.is_some() == mark.is_some() {
            return Ok(base_revision);
        }
        item.trashed = mark;
        self.item_keys
            .entry((*vault_id, *item_id))
            .or_insert_with(ItemKey::generate);
        let rev = self.put_at(vault_id, item_id, &item, base_revision).await?;
        self.tombstones.remove(&(*vault_id, *item_id));
        self.cache.put_item(
            vault_id,
            item_id,
            CachedItem {
                revision: rev,
                item,
            },
        )?;
        Ok(rev)
    }

    /// The item as stored at `base_revision`: the cached copy when it is at that revision, else read from
    /// the transport (its item key is remembered so the write keeps it). The item at a newer revision is
    /// `Conflict` with that revision; a deleted or unknown item is `Format("item does not exist")`.
    async fn item_at(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        base_revision: u64,
    ) -> Result<Item, PassError> {
        let missing = || PassError::Format("item does not exist".into());
        if base_revision == 0 {
            return Err(missing());
        }
        if let Some(c) = self.cache.get_item(vault_id, item_id)?
            && c.revision == base_revision
            && self.item_keys.contains_key(&(*vault_id, *item_id))
        {
            return Ok(c.item);
        }
        // Rows changed after `base_revision - 1`: the item is among them unless it is gone.
        let resp = self
            .transport
            .list_items(vault_id, base_revision - 1)
            .await?;
        let row = resp
            .items
            .iter()
            .find(|r| r.id == *item_id && !r.deleted)
            .ok_or_else(missing)?;
        if row.revision != base_revision {
            return Err(PassError::Transport(TransportError::Conflict {
                current_revision: row.revision,
            }));
        }
        let ct = row
            .ciphertext
            .as_deref()
            .ok_or_else(|| PassError::Format("live item without ciphertext".into()))?;
        let (item, ik) = decrypt_item_keyed(self.key(vault_id)?, vault_id, item_id, &unb64(ct)?)?;
        if let Some(ik) = ik {
            self.item_keys.insert((*vault_id, *item_id), ik);
        }
        Ok(item)
    }
}

pub use envelope::MAX_CIPHERTEXT;

#[cfg(test)]
mod offline_tests {
    use super::*;
    use crate::api::{ItemRow, ItemsResponse, VaultList};
    use crate::cache::MemoryCache;
    use beebeeb_core::kdf::MasterKey;
    use beebeeb_core::product_keys::{Product, derive_product_key};
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::rc::Rc;

    type Items = BTreeMap<Uuid, (u64, Option<String>)>;

    /// One vault on a fake server that can lose the network.
    #[derive(Clone, Default)]
    struct Net {
        down: Rc<Cell<bool>>,
        rows: Rc<RefCell<Vec<VaultRow>>>,
        items: Rc<RefCell<Items>>,
        rev: Rc<Cell<u64>>,
    }

    impl Net {
        fn up(&self) -> Result<(), TransportError> {
            if self.down.get() {
                return Err(TransportError::Network("offline".into()));
            }
            Ok(())
        }
        fn bump(&self) -> u64 {
            self.rev.set(self.rev.get() + 1);
            self.rev.get()
        }
    }

    impl PassTransport for Net {
        async fn list_vaults(&self) -> Result<VaultList, TransportError> {
            self.up()?;
            Ok(VaultList {
                vaults: self.rows.borrow().clone(),
            })
        }
        async fn create_vault(&self, b: &CreateVault) -> Result<u64, TransportError> {
            self.up()?;
            let revision = self.bump();
            self.rows.borrow_mut().push(VaultRow {
                id: b.id,
                role: Role::Owner,
                wrapped_key: b.wrapped_key.clone(),
                encrypted_meta: b.encrypted_meta.clone(),
                revision,
            });
            Ok(revision)
        }
        async fn update_vault(&self, _: &Uuid, _: &UpdateVault) -> Result<u64, TransportError> {
            unreachable!()
        }
        async fn list_items(&self, _: &Uuid, since: u64) -> Result<ItemsResponse, TransportError> {
            self.up()?;
            Ok(ItemsResponse {
                items: self
                    .items
                    .borrow()
                    .iter()
                    .filter(|(_, (r, _))| *r > since)
                    .map(|(id, (r, ct))| ItemRow {
                        id: *id,
                        revision: *r,
                        deleted: ct.is_none(),
                        ciphertext: ct.clone(),
                    })
                    .collect(),
                revision: self.rev.get(),
            })
        }
        async fn put_item(&self, _: &Uuid, i: &Uuid, b: &PutItem) -> Result<u64, TransportError> {
            self.up()?;
            let r = self.bump();
            self.items
                .borrow_mut()
                .insert(*i, (r, Some(b.ciphertext.clone())));
            Ok(r)
        }
        async fn delete_item(&self, _: &Uuid, i: &Uuid, _: u64) -> Result<u64, TransportError> {
            self.up()?;
            let r = self.bump();
            self.items.borrow_mut().insert(*i, (r, None));
            Ok(r)
        }
    }

    fn run<F: std::future::Future>(f: F) -> F::Output {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let mut f = std::pin::pin!(f);
        loop {
            if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    /// The cache holds the vault at revision R (a health report pulled it); another device then changes one item and
    /// deletes another. A caller that already saw that must not get the old rows back when the network goes away.
    #[test]
    fn offline_delta_never_answers_older_rows_or_a_lower_revision() {
        let root = derive_product_key(&MasterKey::from_bytes([7; 32]), Product::Pass).unwrap();
        let net = Net::default();
        let mut c = SyncClient::new(net.clone(), MemoryCache::new(), MergePolicy::LastWriterWins);
        let meta = VaultMeta {
            name: "Personal".into(),
            icon: String::new(),
            color: String::new(),
        };
        let (v, _) = run(c.create_new_vault(&root, &meta)).unwrap();
        run(c.list_vaults(&root)).unwrap();
        let (login, gone) = (Uuid::new_v4(), Uuid::new_v4());
        let old = Item::new(ItemType::Login, "old", 1);
        run(c.put_at(&v, &login, &old, 0)).unwrap();
        run(c.put_at(&v, &gone, &old, 0)).unwrap();
        let r = run(c.pull(&v)).unwrap().revision;

        let newer = run(c.put_at(&v, &login, &Item::new(ItemType::Login, "new", 2), 0)).unwrap();
        assert!(newer > r);
        let deleted = run(c.delete_at(&v, &gone, 0)).unwrap();
        let (seen, rows) = run(c.fetch_since(&v, r)).unwrap();
        assert_eq!((seen, rows.len()), (deleted, 2));

        net.down.set(true);
        assert_eq!(run(c.fetch_since(&v, seen)).unwrap(), (seen, vec![]));
        // With nothing seen yet (a fresh page over a loaded snapshot) the cached items still come.
        let (at, all) = run(c.fetch_since(&v, 0)).unwrap();
        assert_eq!((at, all.len()), (r, 2));
    }
}
