//! The one sync client (native and wasm): async over [`PassTransport`], same merge and cache.
//! Sync client: pull since a revision, push with `base_revision`, and on 409 refetch and merge.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};

use uuid::Uuid;

use beebeeb_core::product_keys::ProductKey;

use crate::api::{
    BulkDeleteRequest, BulkDeleteResponse, BulkDeleteResult, BulkEntry, CreateVault, ItemsResponse,
    PassTransport, PutItem, Role, UpdateVault, VaultRow, b64, unb64,
};
use crate::cache::{CachedItem, PassCache};
use crate::entry_seal::{self, EntryForm, EntryKeySlot};
use crate::envelope::{
    self, ItemKey, VaultKey, decrypt_item_keyed, decrypt_vault_meta, encrypt_item_with_key,
    encrypt_vault_meta, open_vault_meta_raw, seal_vault_meta_raw,
};
use crate::error::{PassError, TransportError};
use crate::merge::{MergePolicy, merge_items};
use crate::model::{
    Item, ItemType, VaultMeta, key_entry_not_yours, key_entry_open, key_entry_protected,
};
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
    /// RFC 3339 time the vault was made; absent on a server that does not say.
    #[serde(default)]
    pub created_at: Option<String>,
}

/// Status of a bulk delete result for an id the client kept back: an item this version can't read.
pub const UNREADABLE: &str = "unreadable";

/// One row of a stateless pull: the opened item, or a tombstone. Neither (`deleted` false, no `item`): a live item this
/// version can't read ([`RemoteItem::is_unread`]), so that nobody who counts or copies a vault takes it for empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemoteItem {
    pub id: Uuid,
    pub revision: u64,
    pub deleted: bool,
    pub item: Option<Item>,
}

impl RemoteItem {
    /// A live item that this version can't read. A list leaves it out and says how many there are ([`SyncClient::unread`]).
    pub fn is_unread(&self) -> bool {
        !self.deleted && self.item.is_none()
    }
}

/// One row of a host's sealed copy. `revision` 0: not known. `keyed`: it is sealed with the item's own key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRow {
    pub id: Uuid,
    pub revision: u64,
    pub keyed: bool,
    pub envelope: Vec<u8>,
}

/// Why an entry has a mark: something is to be done, or it was looked at and stays as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seen {
    /// Its secrets stand in the item's own envelope.
    Open,
    /// Not so, but it is in the Trash.
    Trashed,
    /// It comes from a loaded copy that does not say.
    Unknown,
    /// Tested: it is not this account's.
    NotOurs,
}

type Marks = BTreeMap<(Uuid, Uuid), (Seen, u64)>;
/// Items (vault, item) that this version can't read, with the newest revision seen of them.
type Unread = BTreeMap<(Uuid, Uuid), u64>;

/// Opens the envelope of one row. `None`: its content is of a newer version (a kind of field or an envelope this one does
/// not know). A wrong key stays the error it is.
type Opened = Option<(Item, Option<ItemKey>)>;

fn open_known(key: &VaultKey, vault: &Uuid, id: &Uuid, sealed: &[u8]) -> Result<Opened, PassError> {
    match decrypt_item_keyed(key, vault, id, sealed) {
        Ok(opened) => Ok(Some(opened)),
        Err(PassError::Format(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// What a write of an item answers that nobody here can read.
pub(crate) fn not_readable() -> PassError {
    PassError::Format("this item needs a newer version of the app".into())
}

pub struct SyncClient<T: PassTransport, C: PassCache> {
    transport: T,
    cache: C,
    policy: MergePolicy,
    keys: HashMap<Uuid, VaultKey>,
    /// Per-item keys of envelope v2, learned on open and kept across edits. A v1 item has none until
    /// its next save mints one.
    item_keys: HashMap<(Uuid, Uuid), ItemKey>,
    /// The vault revision up to which item keys were learned, per vault.
    learned: HashMap<Uuid, u64>,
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
    /// What the account may do with Pass, as last told (`None` = nobody said).
    pass_state: Option<crate::access::PassState>,
    /// The session's key for the block of the Beebeeb Pass entry; empty while it is locked.
    entry_key: EntryKeySlot,
    /// Entries (vault, item) with why, and the item revision they were seen at.
    entry_seen: Mutex<Marks>,
    /// The live items left out of every list here, because this version can't read them.
    unread: Mutex<Unread>,
    /// How far this client pulled, per vault. The cache's own revision stays below the first unread item, for whoever
    /// keeps it on disk; a pull of the same session does not ask for those rows again.
    reached: HashMap<Uuid, u64>,
}

impl<T: PassTransport, C: PassCache> SyncClient<T, C> {
    pub fn new(transport: T, cache: C, policy: MergePolicy) -> Self {
        Self {
            transport,
            cache,
            policy,
            keys: HashMap::new(),
            item_keys: HashMap::new(),
            learned: HashMap::new(),
            tombstones: HashMap::new(),
            rows: Vec::new(),
            rows_live: false,
            last_synced: 0,
            usage: HashMap::new(),
            pass_state: None,
            entry_key: EntryKeySlot::default(),
            entry_seen: Mutex::default(),
            unread: Mutex::default(),
            reached: HashMap::new(),
        }
    }

    /// The key slot of the session this client belongs to (`AuthSession::entry_key`, `LocalRoot::entry_key`). Without it
    /// the secrets of the Beebeeb Pass entry stay closed, and an entry that holds some is not written (`Locked`).
    pub fn with_entry_key(mut self, slot: EntryKeySlot) -> Self {
        self.entry_key = slot;
        self
    }

    pub(crate) fn has_entry_key(&self) -> bool {
        self.entry_key.is_set()
    }

    fn marks(&self) -> MutexGuard<'_, Marks> {
        self.entry_seen.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn unread_marks(&self) -> MutexGuard<'_, Unread> {
        self.unread.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How many live items of `vault` this version can't read. They are in no list; what was held of them before stays.
    pub fn unread(&self, vault: &Uuid) -> usize {
        self.unread_marks()
            .keys()
            .filter(|(v, _)| v == vault)
            .count()
    }

    /// This item has content that this version can't read, so nothing here writes, moves or deletes it.
    pub fn is_unread(&self, vault: &Uuid, id: &Uuid) -> bool {
        self.unread_marks().contains_key(&(*vault, *id))
    }

    fn refuse_unread(&self, vault: &Uuid, id: &Uuid) -> Result<(), PassError> {
        if self.is_unread(vault, id) {
            return Err(not_readable());
        }
        Ok(())
    }

    /// Takes in what a listing said of its rows: (item, revision, not readable). A row older than what is known changes
    /// nothing.
    fn note_unread(&self, vault: &Uuid, rows: &[(Uuid, u64, bool)]) {
        let mut marks = self.unread_marks();
        for (id, revision, unread) in rows {
            let at = (*vault, *id);
            let known = marks.get(&at).copied();
            if known.is_some_and(|k| k > *revision) {
                continue;
            }
            if *unread {
                marks.insert(at, *revision);
            } else {
                marks.remove(&at);
            }
        }
    }

    /// After a whole listing (since 0): an item that is not in it any more is gone.
    fn forget_unlisted(&self, vault: &Uuid, resp: &ItemsResponse) {
        self.unread_marks()
            .retain(|(v, id), _| v != vault || resp.items.iter().any(|r| r.id == *id));
    }

    /// The revision that may be kept for `vault` when everything up to `revision` was read: below the first unread item,
    /// so that a version that can read it asks for it by itself.
    fn kept_revision(&self, vault: &Uuid, revision: u64) -> u64 {
        let marks = self.unread_marks();
        let first = marks.iter().filter(|((v, _), _)| v == vault);
        match first.map(|(_, r)| *r).min() {
            Some(r) => revision.min(r.saturating_sub(1)),
            None => revision,
        }
    }

    /// Where the next pull starts: the cache's revision, or how far this client pulled when only an unread item holds
    /// the cache's revision back. A revision that a caller put back (0: read everything again) counts as it is.
    fn pull_from(&self, vault: &Uuid) -> Result<u64, PassError> {
        let kept = self.cache.vault_revision(vault)?;
        Ok(match self.reached.get(vault) {
            Some(r) if kept > 0 && *r > kept && self.kept_revision(vault, *r) == kept => *r,
            _ => kept,
        })
    }

    /// Every item this client opens goes through here: the entry gets its secrets back in their places. `live`: the row is
    /// the server's (or the store's) own answer, so an entry that is to be written again gets a mark. Not live: `revision` 0.
    fn read(&self, vault: &Uuid, id: &Uuid, revision: u64, mut item: Item, live: bool) -> Item {
        if !item.is_key_entry() {
            if live {
                self.mark(vault, id, None);
            }
            return item;
        }
        let form = self
            .entry_key
            .with(|k| entry_seal::open_in_place(&mut item, k));
        if live && self.marks().get(&(*vault, *id)) != Some(&(Seen::NotOurs, revision)) {
            let seen = match form {
                EntryForm::Open => Some(Seen::Open),
                EntryForm::Clean => item.trashed.map(|_| Seen::Trashed),
            };
            self.mark(vault, id, seen.map(|s| (s, revision)));
        }
        item
    }

    /// For a host that decrypted an envelope itself: what this client does with every item it opens.
    pub fn opened_entry(&self, item: &mut Item) {
        self.entry_key.with(|k| entry_seal::open_in_place(item, k));
    }

    pub(crate) fn mark(&self, vault: &Uuid, id: &Uuid, seen: Option<(Seen, u64)>) {
        match seen {
            Some(s) => self.marks().insert((*vault, *id), s),
            None => self.marks().remove(&(*vault, *id)),
        };
    }

    pub(crate) fn seen(&self, vault: &Uuid, id: &Uuid) -> Option<Seen> {
        self.marks().get(&(*vault, *id)).map(|(s, _)| *s)
    }

    /// The entries of `vault` that are to be written again, or looked at first.
    pub(crate) fn to_seal(&self, vault: &Uuid) -> Vec<(Uuid, Seen)> {
        self.marks()
            .iter()
            .filter(|((v, _), (s, _))| v == vault && *s != Seen::NotOurs)
            .map(|((_, id), (s, _))| (*id, *s))
            .collect()
    }

    /// The vault is somebody else's, as last listed. One without a row counts as an own vault.
    pub(crate) fn is_received(&self, vault: &Uuid) -> bool {
        let received = |r: &VaultRow| r.id == *vault && r.role != Role::Owner;
        self.rows.iter().any(received)
    }

    /// Nothing is known yet of whose this entry is and what its words open: [`crate::entry_move`] looks first.
    pub(crate) fn is_untested(&self, vault: &Uuid, id: &Uuid) -> bool {
        matches!(self.seen(vault, id), Some(Seen::Open | Seen::Unknown))
    }

    /// An entry is written only when it is this account's: this account's key would seal the words of somebody else. So not
    /// in a vault that somebody else owns, nor one that was found to be another person's (`key_entry_not_yours`), nor, unless
    /// `tested`, one that still is to be looked at (`key_entry_open`). Another person's entry that is all locked may be written:
    /// its blocks go along as they are.
    fn refuse_entry(
        &self,
        vault: &Uuid,
        id: &Uuid,
        item: &Item,
        tested: bool,
    ) -> Result<(), PassError> {
        let received = item.is_key_entry() && self.is_received(vault);
        let theirs = self.seen(vault, id) == Some(Seen::NotOurs);
        if received || (theirs && !self.all_locked(vault, id, item)?) {
            return Err(key_entry_not_yours());
        }
        if !tested && self.is_untested(vault, id) {
            return Err(if self.has_entry_key() {
                key_entry_open()
            } else {
                PassError::Locked
            });
        }
        Ok(())
    }

    /// No secret that this client can read stands in `item`, nor in the entry as it was last read.
    fn all_locked(&self, vault: &Uuid, id: &Uuid, item: &Item) -> Result<bool, PassError> {
        let locked = |i: &Item| i.is_key_entry() && !entry_seal::has_secrets(i);
        let held = self.cache.get_item(vault, id)?;
        Ok(locked(item) && held.is_some_and(|h| locked(&h.item)))
    }

    /// The entry as this client keeps it: opened, with the blocks its last version had, whatever the caller dropped.
    fn whole_entry(&self, vault: &Uuid, id: &Uuid, item: &mut Item) -> Result<(), PassError> {
        if !item.is_key_entry() {
            return Ok(());
        }
        if let Some(held) = self.cache.get_item(vault, id)?
            && held.item.is_key_entry()
        {
            entry_seal::keep_blocks(item, &entry_seal::blocks(&held.item));
        }
        self.opened_entry(item);
        Ok(())
    }

    /// What the account may do with Pass, as last told.
    pub fn set_pass_state(&mut self, state: Option<crate::access::PassState>) {
        self.pass_state = state;
    }

    pub fn pass_state(&self) -> Option<crate::access::PassState> {
        self.pass_state
    }

    /// Drops every unwrapped vault key (they zeroize on drop). The cache holds decrypted items: the
    /// caller replaces or clears it on lock.
    pub fn lock(&mut self) {
        self.keys.clear();
        self.item_keys.clear();
        self.learned.clear();
        // A slot of its own: the shared one belongs to the session, which may stay open.
        self.entry_key = EntryKeySlot::default();
        self.marks().clear();
        self.unread_marks().clear();
        self.reached.clear();
    }

    /// Forgets one vault at once (left it, or access revoked): its key (zeroised on drop), item keys,
    /// tombstones and cached items. Later calls for it fail with `UnknownVault` ("no access").
    pub fn drop_vault(&mut self, vault_id: &Uuid) -> Result<(), PassError> {
        self.keys.remove(vault_id);
        self.item_keys.retain(|(v, _), _| v != vault_id);
        self.learned.remove(vault_id);
        self.tombstones.retain(|(v, _), _| v != vault_id);
        self.rows.retain(|r| &r.id != vault_id);
        self.usage.remove(vault_id);
        self.marks().retain(|(v, _), _| v != vault_id);
        self.unread_marks().retain(|(v, _), _| v != vault_id);
        self.reached.remove(vault_id);
        for (id, _) in self.cache.list_items(vault_id)? {
            self.cache.remove_item(vault_id, &id)?;
        }
        // When the vault comes back, the next pull reads all of it, not only what changed since.
        self.cache.set_vault_revision(vault_id, 0)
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

    /// Takes the item keys that came with a listing of the vault at `revision`. A late answer below the revision already
    /// learned puts no older key back.
    pub fn learn_keys(&mut self, vault_id: &Uuid, revision: u64, keys: Vec<(Uuid, ItemKey)>) {
        if revision < self.learned.get(vault_id).copied().unwrap_or(0) {
            return;
        }
        for (id, ik) in keys {
            self.item_keys.insert((*vault_id, id), ik);
        }
        self.learned.insert(*vault_id, revision);
    }

    /// Forgets every item key learned, and how far they were learned.
    pub fn drop_item_keys(&mut self) {
        self.item_keys.clear();
        self.learned.clear();
    }

    /// Like `open_item`, also returning the item key of a v2 envelope.
    pub fn open_item_keyed(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        sealed: &[u8],
    ) -> Result<(Item, Option<ItemKey>), PassError> {
        let (item, key) = decrypt_item_keyed(self.key(vault_id)?, vault_id, item_id, sealed)?;
        Ok((self.read(vault_id, item_id, 0, item, false), key))
    }

    /// Seal with the item's known key, or a fresh one (not remembered: `&self`). The secrets of the Beebeeb Pass entry go in
    /// their own block first; without the session's key it is `Locked`.
    fn seal(&self, vault_id: &Uuid, item_id: &Uuid, item: &Item) -> Result<Vec<u8>, PassError> {
        let vk = self.key(vault_id)?;
        let wire;
        let item = if item.is_key_entry() {
            let mut whole = item.clone();
            self.whole_entry(vault_id, item_id, &mut whole)?;
            wire = self.entry_key.with(|k| entry_seal::to_wire(&whole, k))?;
            &wire
        } else {
            item
        };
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
        if self.pass_state == Some(crate::access::PassState::Offline) {
            return Ok(0);
        }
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
            Err(e) if e.plan_refusal().is_some() => Ok(0),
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
        if self.pass_state == Some(crate::access::PassState::Offline) {
            return Ok(());
        }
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
                Err(e) if e.plan_refusal().is_some() => return Ok(()),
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

    /// Rename or re-icon a vault. A 409 is surfaced: meta has no field merge. What the vault's data holds besides
    /// [`VaultMeta`] stays.
    pub async fn update_vault_meta(
        &self,
        id: &Uuid,
        meta: &VaultMeta,
        base_revision: u64,
    ) -> Result<u64, PassError> {
        let key = self.key(id)?;
        let held = self
            .rows
            .iter()
            .find(|r| r.id == *id && r.revision == base_revision);
        let stored = match held {
            Some(r) => r.encrypted_meta.clone(),
            None => {
                let rows = self.transport.list_vaults().await?.vaults;
                rows.into_iter()
                    .find(|r| r.id == *id)
                    .ok_or(PassError::UnknownVault(*id))?
                    .encrypted_meta
            }
        };
        let mut all = open_vault_meta_raw(key, id, &unb64(&stored)?)?;
        let new = serde_json::to_value(meta).map_err(|e| crate::error::json_err(&e))?;
        if let serde_json::Value::Object(new) = new {
            all.extend(new);
        }
        let sealed = seal_vault_meta_raw(key, id, &all)?;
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

    /// The vault rows, and whether they are the server's own answer (false: the rows held here, because it
    /// refused or was not there).
    pub async fn list_rows(&self) -> Result<(Vec<VaultRow>, bool), PassError> {
        let (rows, why) = self.rows_now().await?;
        Ok((rows, why.is_none()))
    }

    /// The vault rows, and why they are the ones held here (`None`: they are the server's own answer).
    async fn rows_now(&self) -> Result<(Vec<VaultRow>, Option<TransportError>), PassError> {
        match self.transport.list_vaults().await {
            Ok(list) => {
                let rows = list.vaults;
                if rows.is_empty()
                    && !self.rows.is_empty()
                    && self.pass_state != Some(crate::access::PassState::Full)
                {
                    let mut kept = Vec::new();
                    let mut why = None;
                    for row in &self.rows {
                        let since = self.cache.vault_revision(&row.id)?;
                        match self.transport.list_items(&row.id, since).await {
                            Ok(_) => kept.push(row.clone()),
                            Err(e) => match &e {
                                TransportError::Http { status: 401, .. } => return Err(e.into()),
                                TransportError::Http {
                                    status: 403 | 404, ..
                                } if e.plan_refusal().is_none() => {}
                                _ => {
                                    kept.push(row.clone());
                                    why.get_or_insert(e);
                                }
                            },
                        }
                    }
                    if kept.is_empty() {
                        return Ok((kept, None));
                    }
                    let why = why.unwrap_or_else(|| {
                        TransportError::Network("the vaults were not read from the server".into())
                    });
                    return Ok((kept, Some(why)));
                }
                Ok((rows, None))
            }
            // Refused or not there, with a held list: serve the rows held here (their keys are already unwrapped).
            Err(e) if e.keeps_copy() && !self.rows.is_empty() => Ok((self.rows.clone(), Some(e))),
            Err(e) => Err(e.into()),
        }
    }

    /// List the account's vaults, unwrapping each vault key under `pass_root` and opening its meta. Refused or offline
    /// it gives the vaults held here: for showing. What decides about a write uses [`Self::list_vaults_live`].
    pub async fn list_vaults(
        &mut self,
        pass_root: &ProductKey,
    ) -> Result<Vec<VaultInfo>, PassError> {
        let (vaults, live) = self.list_rows().await?;
        self.take_rows(pass_root, vaults, live)
    }

    /// [`Self::list_vaults`] for a caller that writes, shares or deletes by it: only the server's own answer, else its
    /// refusal as the error. The vaults held here stay.
    pub async fn list_vaults_live(
        &mut self,
        pass_root: &ProductKey,
    ) -> Result<Vec<VaultInfo>, PassError> {
        let (vaults, why) = self.rows_now().await?;
        if let Some(why) = why {
            self.rows_live = false;
            return Err(why.into());
        }
        self.take_rows(pass_root, vaults, true)
    }

    fn take_rows(
        &mut self,
        pass_root: &ProductKey,
        vaults: Vec<VaultRow>,
        live: bool,
    ) -> Result<Vec<VaultInfo>, PassError> {
        let list = crate::api::VaultList { vaults };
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
            // This wrap is your own, so one that does not open means the wrong words, whoever owns the vault.
            let key = envelope::unwrap_vault_key(pass_root, &row.id, &unb64(&row.wrapped_key)?)?;
            let meta = match unb64(&row.encrypted_meta)
                .and_then(|sealed| decrypt_vault_meta(&key, &row.id, &sealed))
            {
                Ok(meta) => meta,
                // A vault of somebody else that can't be read is left out: the others still open.
                Err(e) if row.role != Role::Owner && e.is_unreadable() => {
                    self.drop_vault(&row.id)?;
                    continue;
                }
                Err(e) => return Err(e),
            };
            self.keys.insert(row.id, key);
            out.push(VaultInfo {
                id: row.id,
                role: row.role,
                revision: row.revision,
                name: meta.name,
                icon: meta.icon,
                color: meta.color,
                created_at: row.created_at,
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
        Ok(self.open_item_keyed(vault_id, item_id, sealed)?.0)
    }

    /// Stateless fetch of everything since `since`, opened. Touches neither cache nor revision.
    /// Returns `(vault revision, rows)`. An item this version can't read is a row without an item
    /// ([`RemoteItem::is_unread`]), and the revision stays below it.
    pub async fn fetch_since(
        &self,
        vault_id: &Uuid,
        since: u64,
    ) -> Result<(u64, Vec<RemoteItem>), PassError> {
        match self.fetch_live(vault_id, since).await {
            Err(PassError::Transport(e)) => self.held_rows(vault_id, since, e),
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
        let (rows, _) = self.open_all(vault_id, &resp)?;
        if since == 0 {
            self.forget_unlisted(vault_id, &resp);
        }
        Ok((self.kept_revision(vault_id, resp.revision), rows))
    }

    /// Opens the rows of a listing, without the live items this version can't read ([`Self::unread`] counts them). The
    /// second list holds the item key of every live row that has one; a row with `item.is_key_entry()` is left out of
    /// that list. A host that keeps the answer keeps it at [`Self::listed_revision`].
    #[allow(clippy::type_complexity)]
    pub fn open_rows(
        &self,
        vault_id: &Uuid,
        resp: &ItemsResponse,
    ) -> Result<(Vec<RemoteItem>, Vec<(Uuid, ItemKey)>), PassError> {
        let (mut rows, keys) = self.open_all(vault_id, resp)?;
        rows.retain(|r| !r.is_unread());
        Ok((rows, keys))
    }

    /// What the cache still holds, from before, of the items this version can't read: for the answer to a whole listing, so
    /// that a host that replaces its list with it keeps them.
    pub fn held_unread(&self, vault_id: &Uuid) -> Result<Vec<RemoteItem>, PassError> {
        let marks = self.unread_marks();
        let mut rows = Vec::new();
        for (_, id) in marks.keys().filter(|(v, _)| v == vault_id) {
            if let Some(c) = self.cache.get_item(vault_id, id)? {
                rows.push(RemoteItem {
                    id: *id,
                    revision: c.revision,
                    deleted: false,
                    item: Some(c.item),
                });
            }
        }
        Ok(rows)
    }

    /// The revision a host may keep with an opened listing: the vault's own, or the one just below the first item that
    /// this version can't read.
    pub fn listed_revision(&self, vault_id: &Uuid, resp: &ItemsResponse) -> u64 {
        self.kept_revision(vault_id, resp.revision)
    }

    #[allow(clippy::type_complexity)]
    fn open_all(
        &self,
        vault_id: &Uuid,
        resp: &ItemsResponse,
    ) -> Result<(Vec<RemoteItem>, Vec<(Uuid, ItemKey)>), PassError> {
        let mut rows = Vec::with_capacity(resp.items.len());
        let mut keys = Vec::new();
        let mut noted = Vec::with_capacity(resp.items.len());
        for row in &resp.items {
            let item = match (&row.ciphertext, row.deleted) {
                (Some(ct), false) => {
                    let key = self.key(vault_id)?;
                    match open_known(key, vault_id, &row.id, &unb64(ct)?)? {
                        Some((item, ik)) => {
                            if !item.is_key_entry()
                                && let Some(ik) = ik
                            {
                                keys.push((row.id, ik));
                            }
                            Some(self.read(vault_id, &row.id, row.revision, item, true))
                        }
                        None => None,
                    }
                }
                (None, false) => {
                    return Err(PassError::Format("live item without ciphertext".into()));
                }
                _ => {
                    self.mark(vault_id, &row.id, None);
                    None
                }
            };
            noted.push((row.id, row.revision, !row.deleted && item.is_none()));
            rows.push(RemoteItem {
                id: row.id,
                revision: row.revision,
                deleted: row.deleted,
                item,
            });
        }
        // A late answer, older than what this client learned, says nothing new.
        if resp.revision >= self.learned.get(vault_id).copied().unwrap_or(0) {
            self.note_unread(vault_id, &noted);
        }
        Ok((rows, keys))
    }

    /// The rows held here when the network is gone: the cached items for a caller that has seen nothing yet, and
    /// "nothing new" for one that is at a revision already. Anything else is the error as it is.
    pub fn held_rows(
        &self,
        vault_id: &Uuid,
        since: u64,
        e: TransportError,
    ) -> Result<(u64, Vec<RemoteItem>), PassError> {
        if !(e.keeps_copy() && self.keys.contains_key(vault_id) && !self.rows.is_empty()) {
            return Err(PassError::Transport(e));
        }
        if since > 0 {
            // Deleted, or this person was removed: that is an answer, not "nothing new".
            if matches!(
                &e,
                TransportError::Http {
                    status: 403 | 404,
                    ..
                }
            ) && e.plan_refusal().is_none()
            {
                return Err(PassError::Transport(e));
            }
            return Ok((since, Vec::new()));
        }
        if self.cache.vault_revision(vault_id)? == 0 && !matches!(&e, TransportError::Network(_)) {
            return Err(PassError::Transport(e));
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

    /// Mirrors a full (`since` 0) stateless fetch into the cache, so the offline snapshot has the items. Rows the
    /// fetch did not return are dropped from the cache, but what is held of an item that can't be read now stays. An
    /// item it did return is not deleted, so a tombstone of it goes (a local batch that could not be written gives
    /// revisions back).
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
            if !live.contains(&id) && !self.is_unread(vault_id, &id) {
                self.cache.remove_item(vault_id, &id)?;
            }
        }
        for r in rows {
            if let (false, Some(item)) = (r.deleted, r.item.clone()) {
                self.tombstones.remove(&(*vault_id, r.id));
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
        self.reached.remove(vault_id);
        let kept = self.kept_revision(vault_id, revision);
        self.cache.set_vault_revision(vault_id, kept)
    }

    /// Opens a host's copy of a vault, made at vault revision `revision`. When every row's revision is known and nothing of this
    /// vault was read yet, the cache takes it over, so a later pull only asks for what changed. A row this version can't read is
    /// left out and counted ([`Self::unread`]); nothing is applied when one row does not open with the key.
    pub fn take_copy(
        &mut self,
        vault_id: &Uuid,
        revision: u64,
        rows: &[HeldRow],
    ) -> Result<Vec<RemoteItem>, PassError> {
        let mut opened = Vec::with_capacity(rows.len());
        let mut left_out = Vec::new();
        for row in rows {
            let key = self.key(vault_id)?;
            match open_known(key, vault_id, &row.id, &row.envelope)? {
                Some((item, ik)) => {
                    opened.push((row, self.read(vault_id, &row.id, 0, item, false), ik));
                }
                None => left_out.push((row.id, row.revision, true)),
            }
        }
        self.note_unread(vault_id, &left_out);
        let take = revision > 0
            && rows.iter().all(|r| r.revision > 0)
            && self.cache.vault_revision(vault_id)? == 0;
        let mut out = Vec::with_capacity(opened.len());
        for (row, item, ik) in opened {
            if take {
                let held = self.cache.get_item(vault_id, &row.id)?;
                if !held.is_some_and(|c| c.revision >= row.revision) {
                    self.cache.put_item(
                        vault_id,
                        &row.id,
                        CachedItem {
                            revision: row.revision,
                            item: item.clone(),
                        },
                    )?;
                }
                if row.keyed
                    && !self.item_keys.contains_key(&(*vault_id, row.id))
                    && let Some(ik) = ik
                {
                    self.item_keys.insert((*vault_id, row.id), ik);
                }
                if item.is_key_entry() && self.seen(vault_id, &row.id).is_none() {
                    self.mark(vault_id, &row.id, Some((Seen::Unknown, row.revision)));
                }
            }
            out.push(RemoteItem {
                id: row.id,
                revision: row.revision,
                deleted: false,
                item: Some(item),
            });
        }
        if take {
            let kept = self.kept_revision(vault_id, revision);
            self.cache.set_vault_revision(vault_id, kept)?;
        }
        Ok(out)
    }

    /// Drops one item from the cache (a stateless save or delete changed it on the server), so the next use pulls it fresh.
    pub fn forget_cached(&mut self, vault_id: &Uuid, item_id: &Uuid) -> Result<(), PassError> {
        self.cache.remove_item(vault_id, item_id)
    }

    /// One PUT at an explicit base revision (0 creates); a 409 is returned as is, with no merge. A Beebeeb Pass entry that is
    /// not this account's is refused (`key_entry_not_yours`), and one that still is to be looked at too (`key_entry_open`),
    /// here as in every other write of an item.
    pub async fn put_at(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: &Item,
        base_revision: u64,
    ) -> Result<u64, PassError> {
        self.refuse_entry(vault_id, item_id, item, false)?;
        self.put_tested(vault_id, item_id, item, base_revision)
            .await
    }

    /// [`Self::put_at`] for an entry whose words were tested and named just now.
    pub(crate) async fn put_tested(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: &Item,
        base_revision: u64,
    ) -> Result<u64, PassError> {
        self.refuse_unread(vault_id, item_id)?;
        self.refuse_entry(vault_id, item_id, item, true)?;
        let sealed = self.seal(vault_id, item_id, item)?;
        let body = PutItem {
            ciphertext: b64(&sealed),
            base_revision,
        };
        let revision = self.transport.put_item(vault_id, item_id, &body).await?;
        self.mark(vault_id, item_id, None);
        Ok(revision)
    }

    /// One DELETE at an explicit base revision; a 409 is returned as is. An item this version can't read is refused.
    pub async fn delete_at(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        base_revision: u64,
    ) -> Result<u64, PassError> {
        self.refuse_unread(vault_id, item_id)?;
        Ok(self
            .transport
            .delete_item(vault_id, item_id, base_revision)
            .await?)
    }

    /// [`Self::delete_at`] for an item a person deletes: the Beebeeb Pass entry is refused (`key_entry_protected`) before
    /// anything is sent. An item that is not cached is read first, so one that is gone is an error.
    pub async fn delete_at_guarded(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        base_revision: u64,
    ) -> Result<u64, PassError> {
        let item = match self.cache.get_item(vault_id, item_id)? {
            Some(c) => c.item,
            None => self.item_at(vault_id, item_id, base_revision).await?,
        };
        if item.is_key_entry() {
            return Err(key_entry_protected());
        }
        self.delete_at(vault_id, item_id, base_revision).await
    }

    /// Fetch everything changed since the cached revision and apply it. All-or-nothing on the revision:
    /// if any item fails to open with the key, the cached revision does not advance and the error is returned. An item
    /// that this version can't read is left out ([`Self::unread`]) and the rest goes on.
    pub async fn pull(&mut self, vault_id: &Uuid) -> Result<PullReport, PassError> {
        let since = self.pull_from(vault_id)?;
        let resp = self.transport.list_items(vault_id, since).await?;
        self.apply_pull(vault_id, since, resp)
    }

    /// Applies a listing to the cache. A row older than the cached item or the tombstone kept here is left out, its key
    /// too. All-or-nothing on the revision: if any item fails to open with the key, the cache is untouched. An item this
    /// version can't read is left out, what the cache holds of it stays, and the cache's revision stays below it.
    pub fn apply_pull(
        &mut self,
        vault_id: &Uuid,
        since: u64,
        resp: ItemsResponse,
    ) -> Result<PullReport, PassError> {
        let resp_revision = resp.revision;
        let mut report = PullReport::default();
        // Decrypt everything first so a bad item leaves the cache untouched.
        let mut apply = Vec::new();
        let mut new_keys = Vec::new();
        let mut noted = Vec::with_capacity(resp.items.len());
        for row in &resp.items {
            let cached = self.cache.get_item(vault_id, &row.id)?;
            let stale = cached.as_ref().is_some_and(|c| row.revision < c.revision)
                || self
                    .tombstones
                    .get(&(*vault_id, row.id))
                    .is_some_and(|t| row.revision < *t);
            if stale {
                continue;
            }
            if row.deleted {
                noted.push((row.id, row.revision, false));
                apply.push((row.id, None, row.revision));
            } else {
                let ct = row
                    .ciphertext
                    .as_deref()
                    .ok_or_else(|| PassError::Format("live item without ciphertext".into()))?;
                let opened = open_known(self.key(vault_id)?, vault_id, &row.id, &unb64(ct)?)?;
                noted.push((row.id, row.revision, opened.is_none()));
                let Some((item, ik)) = opened else {
                    continue;
                };
                let item = self.read(vault_id, &row.id, row.revision, item, true);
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
        self.note_unread(vault_id, &noted);
        if since == 0 {
            self.forget_unlisted(vault_id, &resp);
        }
        for (id, ik) in new_keys {
            self.item_keys.insert((*vault_id, id), ik);
        }
        for (id, c, rev) in apply {
            match c {
                None => {
                    self.item_keys.remove(&(*vault_id, id));
                    self.mark(vault_id, &id, None);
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
        let rev = resp_revision
            .max(since)
            .max(self.cache.vault_revision(vault_id)?);
        let kept = self.kept_revision(vault_id, rev);
        self.cache.set_vault_revision(vault_id, kept)?;
        let reached = self.reached.entry(*vault_id).or_default();
        *reached = rev.max(*reached);
        report.revision = self.kept_revision(vault_id, resp_revision);
        if resp_revision > self.learned.get(vault_id).copied().unwrap_or(0) {
            self.learned.insert(*vault_id, resp_revision);
        }
        Ok(report)
    }

    /// Whether a listing has something the cache does not: a live row not cached or newer than the cached item, or a
    /// deleted row still cached. An item that is known as one this version can't read is nothing new.
    pub fn says_more(&self, vault_id: &Uuid, resp: &ItemsResponse) -> Result<bool, PassError> {
        for row in &resp.items {
            let known = self.unread_marks().get(&(*vault_id, row.id)).copied();
            if !row.deleted && known.is_some_and(|k| k >= row.revision) {
                continue;
            }
            match self.cache.get_item(vault_id, &row.id)? {
                None => {
                    if !row.deleted {
                        return Ok(true);
                    }
                }
                Some(c) => {
                    if row.deleted || row.revision > c.revision {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    /// A pull for a page: the rows of the cache for what changed since `since`, and the tombstones of this vault. Offline
    /// it gives what is held here, as [`Self::fetch_since`] does.
    pub async fn pull_rows(
        &mut self,
        vault_id: &Uuid,
        since: u64,
    ) -> Result<(u64, Vec<RemoteItem>), PassError> {
        match self.pull(vault_id).await {
            Ok(_) => {
                let revision = self.cache.vault_revision(vault_id)?;
                let mut rows = Vec::new();
                for (id, c) in self.cache.list_items(vault_id)? {
                    if since == 0 || c.revision > since {
                        rows.push(RemoteItem {
                            id,
                            revision: c.revision,
                            deleted: false,
                            item: Some(c.item),
                        });
                    }
                }
                if since > 0 {
                    let gone: Vec<(Uuid, u64)> = self
                        .tombstones
                        .iter()
                        .filter(|((v, _), r)| v == vault_id && **r > since)
                        .map(|((_, id), r)| (*id, *r))
                        .collect();
                    for (id, r) in gone {
                        rows.push(RemoteItem {
                            id,
                            revision: r,
                            deleted: true,
                            item: None,
                        });
                    }
                }
                Ok((revision, rows))
            }
            Err(PassError::Transport(e)) => self.held_rows(vault_id, since, e),
            Err(e) => Err(e),
        }
    }

    /// The bulk entry that writes `item` (sealed with its item key, a new one remembered for a new id) at
    /// the base the cache or a known tombstone gives. Nothing is sent.
    pub fn bulk_entry(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: &Item,
    ) -> Result<BulkEntry, PassError> {
        self.refuse_unread(vault_id, item_id)?;
        self.refuse_entry(vault_id, item_id, item, false)?;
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
        mut item: Item,
        revision: u64,
    ) -> Result<(), PassError> {
        self.whole_entry(vault_id, item_id, &mut item)?;
        self.mark(vault_id, item_id, None);
        self.tombstones.remove(&(*vault_id, *item_id));
        self.cache
            .put_item(vault_id, item_id, CachedItem { revision, item })
    }

    /// Learns the item's own key from the server before a save: nothing when `base_revision` is 0 or the key is known.
    pub async fn learn_key(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        base_revision: u64,
    ) -> Result<(), PassError> {
        if base_revision == 0 || self.item_keys.contains_key(&(*vault_id, *item_id)) {
            return Ok(());
        }
        let resp = self
            .transport
            .list_items(vault_id, base_revision - 1)
            .await?;
        let Some(row) = resp.items.iter().find(|r| r.id == *item_id && !r.deleted) else {
            return Ok(());
        };
        let ct = row
            .ciphertext
            .as_deref()
            .ok_or_else(|| PassError::Format("live item without ciphertext".into()))?;
        let (_, ik) = decrypt_item_keyed(self.key(vault_id)?, vault_id, item_id, &unb64(ct)?)?;
        if let Some(ik) = ik {
            self.item_keys.insert((*vault_id, *item_id), ik);
        }
        Ok(())
    }

    /// A plain save that is remembered by the session: the item's key is known or made here, and the saved row is
    /// written into the cache at the new revision.
    pub async fn put_kept(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: Item,
        base_revision: u64,
    ) -> Result<u64, PassError> {
        self.learn_key(vault_id, item_id, base_revision).await?;
        let made_new = !self.item_keys.contains_key(&(*vault_id, *item_id));
        if made_new {
            self.item_keys.insert((*vault_id, *item_id), ItemKey::generate());
        }
        let rev = match self.put_at(vault_id, item_id, &item, base_revision).await {
            Ok(rev) => rev,
            Err(e) => {
                if made_new {
                    self.item_keys.remove(&(*vault_id, *item_id));
                }
                return Err(e);
            }
        };
        if self.bulk_saved(vault_id, item_id, item, rev).is_err() {
            self.cache.remove_item(vault_id, item_id)?;
        }
        Ok(rev)
    }

    /// Records a deletion the server took: the key goes, the item leaves the cache and the tombstone is kept.
    pub fn deleted(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        revision: u64,
    ) -> Result<(), PassError> {
        self.item_keys.remove(&(*vault_id, *item_id));
        self.cache.remove_item(vault_id, item_id)?;
        self.tombstones.insert((*vault_id, *item_id), revision);
        Ok(())
    }

    /// Create or update an item. `base_revision` comes from the cache (0 if not cached). On 409 it pulls,
    /// merges field by field with the cached base, and retries; under `Surface` a real conflict is an error.
    pub async fn save_item(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        mut item: Item,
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
        if base.is_none() && base_rev != 0 {
            self.drop_gone_files(vault_id, item_id, &mut item).await;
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
        mut item: Item,
        base_item: Option<Item>,
        mut base_rev: u64,
        policy: MergePolicy,
    ) -> Result<Saved, PassError> {
        self.whole_entry(vault_id, item_id, &mut item)?;
        if base_rev > 0 {
            self.learn_key(vault_id, item_id, base_rev).await?;
        }
        let mut to_write = item.clone();
        let mut merged = false;
        for _ in 0..MAX_ATTEMPTS {
            // Every time: the pull after a conflict may have brought content that nobody here can read, or an entry that
            // is to be looked at first.
            self.refuse_unread(vault_id, item_id)?;
            self.refuse_entry(vault_id, item_id, &to_write, false)?;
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
                    self.mark(vault_id, item_id, None);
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
                    self.refuse_unread(vault_id, item_id)?;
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
                            // Always the caller's own item: an earlier round's merge holds values the server had
                            // then (a trash date), which would look like the caller's change here.
                            to_write = merge_items(base_item.as_ref(), &item, &remote.item, policy)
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
                            if base_rev != 0 {
                                self.drop_gone_files(vault_id, item_id, &mut to_write).await;
                            }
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

    /// For an item that is made again after it was deleted for good: its files went with it, so the ones the transport
    /// says are gone leave the item. Any other answer keeps the file listed.
    async fn drop_gone_files(&self, vault_id: &Uuid, item_id: &Uuid, item: &mut Item) {
        for a in std::mem::take(&mut item.attachments) {
            let first = self
                .transport
                .attachment_get_chunk(vault_id, item_id, &a.id, 0)
                .await;
            if !matches!(first, Err(TransportError::Http { status: 404, .. })) {
                item.attachments.push(a);
            }
        }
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
    /// against the new revision only under last-writer-wins (the delete is the later action). The Beebeeb Pass entry is
    /// refused (`key_entry_protected`).
    pub async fn delete_item(&mut self, vault_id: &Uuid, item_id: &Uuid) -> Result<u64, PassError> {
        let mut base_rev = self
            .cache
            .get_item(vault_id, item_id)?
            .map(|c| c.revision)
            .unwrap_or(0);
        for _ in 0..MAX_ATTEMPTS {
            self.refuse_unread(vault_id, item_id)?;
            if self.is_account_entry(vault_id, item_id)? {
                return Err(key_entry_protected());
            }
            match self
                .transport
                .delete_item(vault_id, item_id, base_rev)
                .await
            {
                Ok(rev) => {
                    self.deleted(vault_id, item_id, rev)?;
                    return Ok(rev);
                }
                Err(TransportError::Conflict { .. })
                    if self.policy == MergePolicy::LastWriterWins =>
                {
                    self.pull(vault_id).await?;
                    self.refuse_unread(vault_id, item_id)?;
                    match self.cache.get_item(vault_id, item_id)? {
                        Some(c) => base_rev = c.revision,
                        None => return self.cache.vault_revision(vault_id),
                    }
                }
                Err(TransportError::Conflict { .. }) => {
                    self.pull(vault_id).await?;
                    self.refuse_unread(vault_id, item_id)?;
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
    /// The Beebeeb Pass entry (as the cache knows it) is never sent: it comes back
    /// in place with status [`PROTECTED`] and no revision. So does an item this version can't read, with status
    /// [`UNREADABLE`]. When every id is kept back, nothing is sent.
    pub async fn delete_items_bulk(
        &mut self,
        vault_id: &Uuid,
        ids: &[Uuid],
    ) -> Result<BulkDeleteResponse, PassError> {
        let mut send = Vec::with_capacity(ids.len());
        let mut kept = HashMap::new();
        for id in ids {
            if self.is_unread(vault_id, id) {
                kept.insert(*id, UNREADABLE);
            } else if self.is_account_entry(vault_id, id)? {
                kept.insert(*id, PROTECTED);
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
                if let Some(why) = kept.get(id) {
                    results.push(BulkDeleteResult {
                        id: *id,
                        status: (*why).into(),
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
    /// Deletes a vault (owner only) and forgets its key and cached items. It does not look what is in it: that is for Go
    /// offline, which has a checked copy. A vault that a person deletes goes through `vault_delete` (`delete_owned_vault`, or
    /// `refuse_key_entry` first). A vault with an item this version can't read stays: nobody here can say what would go.
    pub async fn delete_vault(
        &mut self,
        vault_id: &Uuid,
        base_revision: u64,
    ) -> Result<(), PassError> {
        if self.unread(vault_id) > 0 {
            return Err(not_readable());
        }
        self.transport.delete_vault(vault_id, base_revision).await?;
        self.drop_vault(vault_id)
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
    /// (pulls first). Keeps the item key. Used by restore, which must not merge. The trash and
    /// archive marks stay the live item's: old ones would move the item out of sight, with a date from long ago. Files have no
    /// versions: the live item's files stay, and a file only `item` lists comes back when it is still stored.
    pub(crate) async fn put_over_current(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        mut item: Item,
        item_key: Option<ItemKey>,
    ) -> Result<Saved, PassError> {
        self.pull(vault_id).await?;
        let cur = self
            .cache
            .get_item(vault_id, item_id)?
            .ok_or_else(|| PassError::Format("item does not exist".into()))?;
        // An old version of the entry may have other words, or none.
        if cur.item.is_key_entry() || item.is_key_entry() {
            return Err(key_entry_protected());
        }
        item.trashed = cur.item.trashed;
        item.archived = cur.item.archived;
        let old = std::mem::replace(&mut item.attachments, cur.item.attachments);
        for a in old {
            if item.attachments.iter().any(|b| b.id == a.id) {
                continue;
            }
            match self
                .transport
                .attachment_get_chunk(vault_id, item_id, &a.id, 0)
                .await
            {
                Ok(_) => item.attachments.push(a),
                Err(TransportError::Http { status: 404, .. }) => {}
                Err(e) => return Err(e.into()),
            }
        }
        // The live item's key goes on; the old version's only when the live one has none.
        self.learn_key(vault_id, item_id, cur.revision).await?;
        if let Some(k) = item_key {
            self.item_keys.entry((*vault_id, *item_id)).or_insert(k);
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
    /// deleted. Returns the item's revision in the target vault. An item with attachments is refused
    /// (`item_has_attachments`, nothing written): the server deletes the files with the source item. A source
    /// that changed since the pull (a file may have been added) is a `Conflict`: it stays, the copy is taken back.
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
        self.refuse_unread(from, item_id)?;
        self.refuse_unread(to, item_id)?;
        let src = self
            .cache
            .get_item(from, item_id)?
            .ok_or_else(|| PassError::Format("item does not exist".into()))?;
        if src.item.is_key_entry() {
            return Err(key_entry_protected());
        }
        if !src.item.attachments.is_empty() {
            return Err(crate::model::item_has_attachments());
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
        // Not `delete_item`: under last-writer-wins that would also delete a file added since the pull.
        match self.delete_at(from, item_id, src.revision).await {
            Ok(gone) => {
                self.item_keys.remove(&(*from, *item_id));
                self.cache.remove_item(from, item_id)?;
                self.tombstones.insert((*from, *item_id), gone);
            }
            Err(e @ PassError::Transport(TransportError::Conflict { .. })) => {
                self.pull(from).await?;
                if self.cache.get_item(from, item_id)?.is_some() || self.is_unread(from, item_id) {
                    let back = self.delete_at(to, item_id, rev).await?;
                    self.item_keys.remove(&(*to, *item_id));
                    self.cache.remove_item(to, item_id)?;
                    self.tombstones.insert((*to, *item_id), back);
                    return Err(e);
                }
            }
            Err(e) => return Err(e),
        }
        Ok(rev)
    }

    /// Deletes (normal deletes, tombstoned) every item of the vault trashed at or before `cutoff_ms`.
    /// Pulls first. Returns the purged ids; younger trash, live items, an item this version can't read and the Beebeeb Pass
    /// entry (even trashed) are left alone. This trusts the caller's clock: an app that empties the
    /// trash by itself calls [`SyncClient::empty_old_trash`] (`trash.rs`).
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
            .filter(|(id, c)| !c.item.is_key_entry() && !self.is_unread(vault_id, id))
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

    /// One permanent delete at exactly `revision`, then the item leaves the cache. Unlike `delete_item` it never
    /// tries again over a newer revision: that is the transport's `Conflict` and the item stays. So does an item whose
    /// newer revision this version can't read, with the same `Conflict`.
    pub(crate) async fn erase_at(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        revision: u64,
    ) -> Result<(), PassError> {
        let newer = self.unread_marks().get(&(*vault_id, *item_id)).copied();
        if let Some(current_revision) = newer {
            return Err(TransportError::Conflict { current_revision }.into());
        }
        let gone = self.delete_at(vault_id, item_id, revision).await?;
        self.item_keys.remove(&(*vault_id, *item_id));
        self.tombstones.insert((*vault_id, *item_id), gone);
        self.cache.remove_item(vault_id, item_id)
    }
}

/// Task 71: soft delete. The `trashed` mark web and desktop use for their Trash, written as any edit.
impl<T: PassTransport, C: PassCache> SyncClient<T, C> {
    /// The item is the Beebeeb Pass entry, as the cache knows it (an item not cached is not).
    fn is_account_entry(&self, vault_id: &Uuid, item_id: &Uuid) -> Result<bool, PassError> {
        Ok(self
            .cache
            .get_item(vault_id, item_id)?
            .is_some_and(|c| c.item.is_key_entry()))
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
        if mark.is_some() && item.is_key_entry() {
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
    pub(crate) async fn item_at(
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
        Ok(self.read(vault_id, item_id, row.revision, item, true))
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
                created_at: None,
                travel_safe: None,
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

    fn fresh(net: &Net) -> (ProductKey, SyncClient<Net, MemoryCache>, Uuid) {
        let root = derive_product_key(&MasterKey::from_bytes([7; 32]), Product::Pass).unwrap();
        let mut c = SyncClient::new(net.clone(), MemoryCache::new(), MergePolicy::LastWriterWins);
        let meta = VaultMeta {
            name: "Personal".into(),
            icon: String::new(),
            color: String::new(),
        };
        let (v, _) = run(c.create_new_vault(&root, &meta)).unwrap();
        run(c.list_vaults(&root)).unwrap();
        (root, c, v)
    }

    #[test]
    fn pull_rows_gives_the_same_as_fetch_since() {
        let net = Net::default();
        let (_root, mut c, v) = fresh(&net);
        let (kept, changed, gone) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let old = Item::new(ItemType::Login, "old", 1);
        run(c.put_at(&v, &kept, &old, 0)).unwrap();
        run(c.put_at(&v, &changed, &old, 0)).unwrap();
        run(c.put_at(&v, &gone, &old, 0)).unwrap();
        let r = run(c.pull(&v)).unwrap().revision;

        // Since 0: every item of the cache, as fetch_since gives over a fresh client.
        let (at, rows) = run(c.pull_rows(&v, 0)).unwrap();
        assert_eq!(at, r);
        let (seen, live) = run(c.fetch_since(&v, 0)).unwrap();
        assert_eq!(rows.len(), live.len());
        assert_eq!(rows.len(), 3);
        assert_eq!(seen, at);

        // A change and a deletion on another device.
        run(c.put_at(&v, &changed, &Item::new(ItemType::Login, "new", 2), r)).unwrap();
        let deleted = run(c.delete_at(&v, &gone, r)).unwrap();

        let (at, rows) = run(c.pull_rows(&v, r)).unwrap();
        assert_eq!(at, deleted);
        let ids: Vec<Uuid> = rows.iter().map(|x| x.id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&changed));
        assert!(ids.contains(&gone));
        let g = rows.iter().find(|x| x.id == gone).unwrap();
        assert!(g.deleted && g.item.is_none());
        let ch = rows.iter().find(|x| x.id == changed).unwrap();
        assert!(!ch.deleted && ch.item.as_ref().unwrap().title == "new");

        // The network gone: a page that has seen nothing gets the held rows, without the deleted item.
        net.down.set(true);
        let (at, rows) = run(c.pull_rows(&v, 0)).unwrap();
        assert_eq!((at, rows.len()), (deleted, 2));
        assert!(rows.iter().all(|x| !x.deleted && x.id != gone));
        let title = |id| rows.iter().find(|x| x.id == id).unwrap().item.as_ref().unwrap().title.clone();
        assert_eq!((title(kept), title(changed)), ("old".into(), "new".into()));
        assert_eq!(run(c.fetch_since(&v, 0)).unwrap(), (at, rows));
    }

    /// A deletion that was rolled back: the full listing says the item lives, and what another writer saves then is seen.
    #[test]
    fn a_full_listing_brings_back_an_item_deleted_here() {
        let net = Net::default();
        let (_root, mut c, v) = fresh(&net);
        let id = Uuid::new_v4();
        run(c.put_at(&v, &id, &Item::new(ItemType::Login, "old", 1), 0)).unwrap();
        run(c.pull(&v)).unwrap();
        let (r, rows) = run(c.fetch_live(&v, 0)).unwrap();
        // The deletion had a revision far above the one the store went back to.
        c.deleted(&v, &id, r + 50).unwrap();
        c.record_full_fetch(&v, r, &rows).unwrap();
        run(c.put_at(&v, &id, &Item::new(ItemType::Login, "new", 2), r)).unwrap();
        run(c.pull(&v)).unwrap();
        assert_eq!(c.cache().get_item(&v, &id).unwrap().unwrap().item.title, "new");
    }

    #[test]
    fn a_second_save_keeps_the_key_of_the_item() {
        let net = Net::default();
        let (_root, mut c, v) = fresh(&net);
        let id = Uuid::new_v4();
        run(c.put_kept(&v, &id, Item::new(ItemType::Login, "one", 1), 0)).unwrap();
        let first = c.item_key(&v, &id).unwrap().as_bytes().to_vec();

        let r = run(c.pull(&v)).unwrap().revision;
        let mut other = SyncClient::new(net.clone(), MemoryCache::new(), MergePolicy::LastWriterWins);
        let key = c.vault_key(&v).unwrap();
        other.add_vault_key(v, VaultKey::from_bytes(*key.as_bytes()));
        other.cache_mut().set_vault_revision(&v, r).unwrap();
        run(other.put_kept(&v, &id, Item::new(ItemType::Login, "two", 2), r)).unwrap();
        let second = other.item_key(&v, &id).unwrap().as_bytes().to_vec();
        assert_eq!(first, second, "the second save reused the item's own key");
    }

    #[test]
    fn a_failed_save_keeps_no_new_key() {
        let net = Net::default();
        let (_root, mut c, v) = fresh(&net);
        let id = Uuid::new_v4();
        net.down.set(true);
        let err = run(c.put_kept(&v, &id, Item::new(ItemType::Login, "one", 1), 0)).unwrap_err();
        assert!(matches!(err, PassError::Transport(TransportError::Network(_))));
        assert!(c.item_key(&v, &id).is_none());
    }

    #[test]
    fn a_late_listing_puts_no_older_key_back() {
        let net = Net::default();
        let (_root, mut c, v) = fresh(&net);
        let id = Uuid::new_v4();
        let newer = ItemKey::generate();
        let newer_bytes = *newer.as_bytes();
        c.learn_keys(&v, 5, vec![(id, newer)]);
        let older = ItemKey::generate();
        c.learn_keys(&v, 3, vec![(id, older)]);
        assert_eq!(c.item_key(&v, &id).unwrap().as_bytes(), &newer_bytes);
    }
}
