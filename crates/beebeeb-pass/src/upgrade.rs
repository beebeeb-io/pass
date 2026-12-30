//! Local to account upgrade (po-11), "Turn on sync": plan, run, prove, erase.
//!
//! Two rules:
//! 1. When in doubt, keep both. An item that is the same on both sides is left alone. One that changed on one side
//!    only since a version both sides are known to have had takes the change, and the other version stays in its
//!    history. Everything else (a move, a deletion, a copy that was removed, an unknown past) leaves the account's item
//!    as it is and puts this device's version in as an item of its own. Nothing in the account is trashed or deleted.
//! 2. Nothing here is erased before [`verify`] has found every item, with its files, in the account as it is on the
//!    server at that moment. [`finish`] is the only call that erases, and it asks [`verify`] itself.
//!
//! What to do is read from the two sides every time. The journal only holds the choice and which files are complete, for
//! a resume.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use beebeeb_core::kdf::FileKey;
use beebeeb_core::product_keys::ProductKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::api::{PassTransport, Role, unb64};
use crate::attach;
use crate::cache::PassCache;
use crate::entry_move::{Tested, same_root, words_test};
use crate::envelope::{ItemKey, VaultKey, wrap_vault_key};
use crate::error::{PassError, TransportError};
use crate::model::{
    AccountEntry, Attachment, Item, ItemType, KeyEntrySummary, KeyEntryUpdate, VaultMeta,
    merge_key_entry, new_key_entry,
};
use crate::store::{LocalBackend, LocalTransport};
use crate::sync::{SyncClient, VaultInfo};
use crate::upgrade_entry::{
    Proof, Who, entries_for_account, entry_proven, fold_into, join_key_entries, only_local,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Target {
    Separate,
    Merge { into: Uuid },
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum DuplicateRule {
    KeepBoth,
    /// The newer copy stays. The older one is kept too when it holds something the newer one does not.
    KeepNewer,
}
#[derive(Clone, Debug)]
pub struct PlanVault {
    pub id: Uuid,
    pub name: String,
    pub items: usize,
    pub passkeys: usize,
    pub totp: usize,
    pub attachments: usize,
    pub attachment_bytes: u64,
    pub history_dropped: usize,
}
#[derive(Clone, Debug)]
pub struct Duplicate {
    pub local_item: Uuid,
    pub account_item: Uuid,
    pub title: String,
    pub local_modified: i64,
    pub account_modified: i64,
}
#[derive(Clone, Debug)]
pub struct UpgradePlan {
    pub vaults: Vec<PlanVault>,
    pub account_vaults: Vec<VaultInfo>,
    pub same_root: bool,
    pub duplicates: Vec<Duplicate>,
    /// The account's vaults that local vaults already belong to ([`home`]): a Separate copy goes into those.
    pub already_in_account: Vec<Uuid>,
}

/// Error code: the target vault belongs to someone else (shared with this account).
pub const NOT_YOUR_VAULT: &str = "not_your_vault";
/// Error code: travel mode hides vaults of the account, so a new one cannot be made or found again, and neither can the
/// account's Beebeeb Pass entry.
pub const TRAVEL_MODE_ON: &str = "travel_mode_on";
/// Error code: not everything on this device was found in the account, so nothing was erased.
pub const NOT_IN_ACCOUNT: &str = "verify_failed";

fn refused(code: &str) -> PassError {
    PassError::Auth(code.into())
}

/// What a resume needs, and what the last [`verify`] proved. Holds ids and hashes only, never keys or plaintext.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Journal {
    #[serde(default)]
    pub target: Option<Target>,
    #[serde(default)]
    pub rule: Option<DuplicateRule>,
    /// Tag of the account the journal belongs to (a hash of the account root, never the key); a run
    /// signed into another account starts over.
    #[serde(default)]
    pub account: Option<String>,
    /// Separate: what the host calls this device ("iPhone"), put behind a vault name the account already has.
    #[serde(default)]
    pub device: Option<String>,
    /// The last [`verify`] found everything in the account.
    #[serde(default)]
    pub verified: bool,
    /// `"{vault}:{item}"` -> SHA-256 (hex) of the local ciphertext that [`verify`] found in the account.
    #[serde(default)]
    pub proven: BTreeMap<String, String>,
    /// Ids of the account's files that are complete there. A complete file never changes, and is never half again.
    #[serde(default)]
    pub complete: BTreeSet<String>,
    /// Those of them that were read back and opened, which proved their size and every chunk.
    #[serde(default)]
    pub files: BTreeSet<String>,
    /// The account's own vaults that others are in or invited to, as the last [`run_guarded`] found them. An entry in one
    /// of these is not the account's: it gets no words, and proves none.
    #[serde(default)]
    pub shared: BTreeSet<Uuid>,
    /// Whose account it is (hashes), when [`run_guarded`] had to know: an entry on this device may name another one.
    #[serde(default)]
    pub who: Option<Who>,
}

impl Journal {
    /// No upgrade is running (an older version left a memory of stopped merges here), so there is nothing to resume.
    pub fn is_idle(&self) -> bool {
        self.target.is_none() && !self.verified
    }
}

pub struct Progress {
    pub done: u64,
    pub total: u64,
}
#[derive(Clone, Debug, Default)]
pub struct VerifyReport {
    pub items_ok: usize,
    pub items_total: usize,
    pub attachments_ok: usize,
    pub attachments_total: usize,
    /// Items (or vaults) that are not proven to be in the account.
    pub mismatches: Vec<Uuid>,
}
pub const JOURNAL_FILE: &str = "upgrade.json";

type Save<'a> = &'a mut dyn FnMut(&Journal) -> Result<(), PassError>;

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn account_tag(root: &ProductKey) -> String {
    let mut h = Sha256::new();
    h.update(b"beebeeb-pass-upgrade-account-v1");
    h.update(root.as_bytes());
    hex(&h.finalize()[..16])
}

/// Stops an upgrade (start over): the journal goes. `Ok(true)` when there was one. Nothing else is touched: what was
/// copied stays in the account, and a later run finds it there.
pub async fn abort<B: LocalBackend>(storage: &B) -> Result<bool, PassError> {
    if storage.read(JOURNAL_FILE).await?.is_none() {
        return Ok(false);
    }
    storage.remove(JOURNAL_FILE).await?;
    Ok(true)
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn fmt(e: impl std::fmt::Display) -> PassError {
    PassError::Format(e.to_string())
}

/// The server's answer has one of these statuses.
fn status_in(e: &TransportError, of: &[u16]) -> bool {
    matches!(e, TransportError::Http { status, .. } if of.contains(status))
}

// ---- comparing items -------------------------------------------------------------------------------------------------

type Content = [u8; 32];

/// What an item says, as a hash: everything but its times, its place in the trash and the ids of its files (a file gets
/// a fresh id in the account; its key tells it apart).
fn content(it: &Item) -> Result<Content, PassError> {
    let mut it = it.clone();
    (it.v, it.created, it.updated, it.trashed) = (0, 0, 0, None);
    for a in &mut it.attachments {
        a.id.clear();
    }
    let json = Zeroizing::new(serde_json::to_vec(&it).map_err(|e| crate::error::json_err(&e))?);
    Ok(Sha256::digest(json.as_slice()).into())
}

/// One version of an item. Go offline and Turn on sync keep the time of what they copy, so a version both sides had is
/// the same in all three. A value that was put back later has a time of its own, and is another version.
fn version(it: &Item) -> Result<(Content, i64, Option<i64>), PassError> {
    Ok((content(it)?, it.updated, it.trashed))
}

pub(crate) fn same_file(a: &Attachment, b: &Attachment) -> bool {
    a.key == b.key && a.size == b.size && a.chunks == b.chunks
}

/// Where the username of a login is in its fields ([`twin_key`]).
fn username(it: &Item) -> Option<usize> {
    it.fields
        .iter()
        .position(|f| f.name.eq_ignore_ascii_case("username"))
}

/// Everything in `it` that a person would miss, without its files, title, tags and marks, nor the address and username
/// that made it a match ([`twin_key`]).
fn values(it: &Item) -> HashSet<String> {
    let user = username(it);
    let fields = it
        .fields
        .iter()
        .enumerate()
        .filter(|(n, _)| Some(*n) != user)
        .map(|(_, f)| f)
        .chain(it.sections.iter().flat_map(|s| &s.fields))
        .map(|f| f.value.clone());
    let rest = it
        .totp
        .iter()
        .chain(it.urls.iter().skip(1))
        .chain(it.expires.iter())
        .chain(it.passkeys.iter().map(|p| &p.key))
        .chain([&it.notes])
        .cloned();
    let extra = it.extra.iter().map(|(k, v)| format!("{k}={v}"));
    let mut out: HashSet<String> = fields.chain(rest).chain(extra).collect();
    out.remove("");
    out
}

fn url_key(u: &str) -> String {
    let l = u.trim().to_lowercase();
    let l = l.split_once("://").map(|(_, r)| r).unwrap_or(&l);
    let l = l.split(['?', '#']).next().unwrap_or("");
    l.trim_end_matches('/').to_string()
}

/// Same first login URL and the same username (case-insensitive) make two items duplicates; never one in the trash.
fn twin_key(it: &Item) -> Option<(String, String)> {
    if it.item_type != ItemType::Login || it.trashed.is_some() {
        return None;
    }
    let url = url_key(it.urls.first()?);
    if url.is_empty() {
        return None;
    }
    let user = username(it)
        .map(|n| it.fields[n].value.trim().to_lowercase())
        .unwrap_or_default();
    Some((url, user))
}

/// The earlier versions of a live item on one side, newest first. One that cannot be opened is left out.
async fn past<T: PassTransport, C: PassCache>(
    side: &SyncClient<T, C>,
    vault: &Uuid,
    item: &Uuid,
) -> Result<Vec<Item>, PassError> {
    let mut rows = match side.transport().item_history(vault, item).await {
        Ok(h) => h.revisions,
        Err(e) if status_in(&e, &[404]) => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    rows.sort_by_key(|r| std::cmp::Reverse(r.revision));
    Ok(rows
        .iter()
        .filter_map(|r| {
            side.open_item(vault, item, &unb64(&r.ciphertext).ok()?)
                .ok()
        })
        .collect())
}

// ---- the two sides ---------------------------------------------------------------------------------------------------

/// `own`, then other ids derived from `seed`: always the same ones, so a later run finds again what an earlier one made.
fn ids(own: Uuid, seed: Sha256) -> impl Iterator<Item = Uuid> {
    std::iter::once(own).chain((0u32..).map(move |n| {
        let d = seed.clone().chain_update(n.to_be_bytes()).finalize();
        let mut b = [0u8; 16];
        b.copy_from_slice(&d[..16]);
        uuid::Builder::from_random_bytes(b).into_uuid()
    }))
}

/// One live item on this device, trash included, opened from the row as it is stored.
pub(crate) struct LocalItem {
    pub(crate) vault: Uuid,
    pub(crate) id: Uuid,
    pub(crate) item: Item,
    key: Option<ItemKey>,
    ct_hash: String,
}

impl LocalItem {
    fn path(&self) -> String {
        format!("{}:{}", self.vault, self.id)
    }

    /// The ids this item may have in the account's vault `dest`: its own, then others for when that id is something else.
    fn ids_in(&self, dest: &Uuid) -> impl Iterator<Item = Uuid> + use<> {
        let mut h = Sha256::new();
        h.update(b"beebeeb-pass-upgrade-item-v1");
        for part in [dest, &self.vault, &self.id] {
            h.update(part.as_bytes());
        }
        ids(self.id, h)
    }

    /// `theirs` can stand for this item: it is not in the trash (unless this one is), and it lists all its files.
    fn fits(&self, theirs: &Item) -> bool {
        (theirs.trashed.is_none() || self.item.trashed.is_some())
            && self
                .item
                .attachments
                .iter()
                .all(|a| theirs.attachments.iter().any(|t| same_file(a, t)))
    }
}

async fn load_local<L: PassTransport, LC: PassCache>(
    local: &mut SyncClient<L, LC>,
    local_root: &ProductKey,
) -> Result<(Vec<VaultInfo>, Vec<LocalItem>), PassError> {
    let vaults = local.list_vaults(local_root).await?;
    let mut items = Vec::new();
    for v in &vaults {
        let rows = local.transport().list_items(&v.id, 0).await?.items;
        for r in rows.into_iter().filter(|r| !r.deleted) {
            let ct = r
                .ciphertext
                .ok_or_else(|| fmt("live item without ciphertext"))?;
            let (item, key) = local.open_item_keyed(&v.id, &r.id, &unb64(&ct)?)?;
            items.push(LocalItem {
                vault: v.id,
                id: r.id,
                item,
                key,
                ct_hash: hex(&Sha256::digest(ct.as_bytes())),
            });
        }
    }
    Ok((vaults, items))
}

struct Row {
    revision: u64,
    live: bool,
    /// `None` for a deleted item, and for one that cannot be opened here: its id is taken, nothing else is known.
    item: Option<Item>,
}

/// A vault of the account as the server has it now.
struct Dest {
    vault: Uuid,
    rows: BTreeMap<Uuid, Row>,
    /// May still name an item under what it held before a write; [`Self::with`] looks again.
    by_content: HashMap<Content, Vec<Uuid>>,
    by_twin: HashMap<(String, String), Vec<Uuid>>,
    /// The key each item has there. A new version keeps it, so what was shared of the item stays readable.
    keys: HashMap<Uuid, ItemKey>,
    /// The items that are the copy of an item on this device (vault and id): they have its id, or hold what it holds.
    copies: HashMap<Uuid, (Uuid, Uuid)>,
}

impl Dest {
    async fn read<R: PassTransport, RC: PassCache>(
        remote: &SyncClient<R, RC>,
        vault: &Uuid,
    ) -> Result<Self, PassError> {
        let mut out = Dest {
            vault: *vault,
            rows: BTreeMap::new(),
            by_content: HashMap::new(),
            by_twin: HashMap::new(),
            keys: HashMap::new(),
            copies: HashMap::new(),
        };
        for r in remote.transport().list_items(vault, 0).await?.items {
            let ct = r.ciphertext.filter(|_| !r.deleted);
            let opened =
                ct.map(|ct| unb64(&ct).and_then(|ct| remote.open_item_keyed(vault, &r.id, &ct)));
            let item = match opened {
                None | Some(Err(PassError::Decrypt | PassError::Format(_))) => None,
                Some(Err(e)) => return Err(e),
                Some(Ok((it, key))) => {
                    out.keys.extend(key.map(|k| (r.id, k)));
                    Some(it)
                }
            };
            out.set(r.id, r.revision, !r.deleted, item)?;
        }
        Ok(out)
    }

    fn set(
        &mut self,
        id: Uuid,
        revision: u64,
        live: bool,
        item: Option<Item>,
    ) -> Result<(), PassError> {
        if let Some(it) = &item {
            self.by_content.entry(content(it)?).or_default().push(id);
            if let Some(k) = twin_key(it) {
                self.by_twin.entry(k).or_default().push(id);
            }
        }
        let row = Row {
            revision,
            live,
            item,
        };
        self.rows.insert(id, row);
        Ok(())
    }

    /// Fills [`Self::copies`] for all `items` on this device.
    fn find_copies(&mut self, items: &[LocalItem]) -> Result<(), PassError> {
        let mut copies = HashMap::new();
        for l in items {
            for (id, _) in self.same_id(l) {
                copies.entry(id).or_insert((l.vault, l.id));
            }
        }
        for l in items {
            let mine = content(&l.item)?;
            if let Some((id, _)) = self.with(&mine).find(|(_, it)| l.fits(it)) {
                copies.entry(id).or_insert((l.vault, l.id));
            }
        }
        self.copies = copies;
        Ok(())
    }

    fn item(&self, id: &Uuid) -> Option<&Item> {
        self.rows.get(id)?.item.as_ref()
    }

    /// The live items that hold exactly `c`.
    fn with(&self, c: &Content) -> impl Iterator<Item = (Uuid, &Item)> {
        let ids = self.by_content.get(c).into_iter().flatten();
        let c = *c;
        ids.filter_map(|id| Some((*id, self.item(id)?)))
            .filter(move |(_, it)| content(it).is_ok_and(|x| x == c))
    }

    /// The live items that are duplicates of `it`.
    fn twins(&self, it: &Item) -> impl Iterator<Item = (Uuid, &Item)> {
        let key = twin_key(it);
        let ids = key.as_ref().and_then(|k| self.by_twin.get(k));
        ids.into_iter()
            .flatten()
            .filter_map(|id| Some((*id, self.item(id)?)))
            .filter(move |(_, t)| twin_key(t) == key)
    }

    /// The items that `l` may be, by id. An id that was never used ends the search.
    fn same_id(&self, l: &LocalItem) -> impl Iterator<Item = (Uuid, &Item)> {
        l.ids_in(&self.vault)
            .take_while(|id| self.rows.contains_key(id))
            .filter_map(|id| Some((id, self.item(&id)?)))
    }
}

// ---- which vault -----------------------------------------------------------------------------------------------------

/// How many ids a vault is tried under: its own, and others when that one is taken.
const VAULT_IDS: usize = 9;

/// The ids the local vault `vault` may have in the account of `account_root`: its own, then others for when that id
/// belongs to another account (vault ids are unique on the server; Go offline keeps them).
fn vault_ids(account_root: &ProductKey, vault: &Uuid) -> impl Iterator<Item = Uuid> + use<> {
    let mut h = Sha256::new();
    h.update(b"beebeeb-pass-upgrade-vault-v1");
    h.update(account_root.as_bytes());
    h.update(vault.as_bytes());
    ids(*vault, h).take(VAULT_IDS)
}

/// The account's vault that the local vault `vault` belongs to, if the account has it.
fn home<'a>(
    account: &'a [VaultInfo],
    account_root: &ProductKey,
    vault: &Uuid,
) -> Option<&'a VaultInfo> {
    vault_ids(account_root, vault).find_map(|id| account.iter().find(|a| a.id == id))
}

/// The ids under which the account may hold what the local vault `vault` became, the likeliest first.
pub fn copied_to(target: &Target, account_root: &ProductKey, vault: &Uuid) -> Vec<Uuid> {
    match target {
        Target::Merge { into } => vec![*into],
        Target::Separate => vault_ids(account_root, vault).collect(),
    }
}

/// Where the items of the local vault `vault` go; `None`: into a vault that still has to be made. Always a vault this
/// account owns: private items never go into someone else's.
fn vault_for(
    target: &Target,
    account: &[VaultInfo],
    account_root: &ProductKey,
    vault: &Uuid,
) -> Result<Option<Uuid>, PassError> {
    let into = match target {
        Target::Separate => home(account, account_root, vault),
        Target::Merge { into } => Some(
            account
                .iter()
                .find(|v| v.id == *into)
                .ok_or_else(|| fmt("the target vault is not in the account"))?,
        ),
    };
    match into {
        Some(v) if v.role != Role::Owner => Err(refused(NOT_YOUR_VAULT)),
        v => Ok(v.map(|v| v.id)),
    }
}

/// The name a local vault gets in the account as a Separate copy: its own, or with the device behind it, as in
/// "Personal (iPhone)", when another account vault has that name. No device: always its own name.
fn free_name(name: &str, account: &[VaultInfo], device: Option<&str>) -> String {
    let taken = |n: &str| account.iter().any(|a| a.name.trim() == n.trim());
    let Some(device) = device.filter(|_| taken(name)) else {
        return name.to_string();
    };
    let mut out = format!("{name} ({device})");
    let mut n = 2;
    while taken(&out) {
        out = format!("{name} ({device} {n})");
        n += 1;
    }
    out
}

/// The name each vault of `plan` has or gets in the account when a Separate run with [`Journal::device`] `device`
/// copies it, in the same order.
pub fn separate_names(plan: &UpgradePlan, account_root: &ProductKey, device: &str) -> Vec<String> {
    let account = &plan.account_vaults;
    plan.vaults
        .iter()
        .map(|v| match home(account, account_root, &v.id) {
            Some(a) => a.name.clone(),
            None => free_name(&v.name, account, Some(device)),
        })
        .collect()
}

/// Makes the account's vault for the local vault `v`, under the first of its ids that is free, with a key of its own.
async fn make_home<R: PassTransport, RC: PassCache>(
    remote: &mut SyncClient<R, RC>,
    account_root: &ProductKey,
    v: &VaultInfo,
    name: String,
) -> Result<Uuid, PassError> {
    let meta = VaultMeta {
        name,
        icon: v.icon.clone(),
        color: v.color.clone(),
    };
    for id in vault_ids(account_root, &v.id) {
        let key = VaultKey::generate();
        let wrapped = wrap_vault_key(account_root, &id, &key)?;
        match remote.create_vault(id, key, &wrapped, &meta).await {
            Ok(_) => return Ok(id),
            // Taken by another account, or made just now by a call whose answer was lost.
            Err(PassError::Transport(TransportError::Conflict { .. })) => {
                let account = remote.list_vaults_live(account_root).await?;
                if let Some(id) = vault_for(&Target::Separate, &account, account_root, &v.id)? {
                    return Ok(id);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(fmt(format!("vault {} already exists differently", v.id)))
}

pub async fn plan<L: PassTransport, LC: PassCache, R: PassTransport, RC: PassCache>(
    local: &mut SyncClient<L, LC>,
    local_root: &ProductKey,
    remote: &mut SyncClient<R, RC>,
    account_root: &ProductKey,
    target: Option<&Target>,
) -> Result<UpgradePlan, PassError> {
    let (vaults, items) = load_local(local, local_root).await?;
    let account_vaults = remote.list_vaults(account_root).await?;
    let mut out = Vec::new();
    for v in &vaults {
        let mut p = PlanVault {
            id: v.id,
            name: v.name.clone(),
            items: 0,
            passkeys: 0,
            totp: 0,
            attachments: 0,
            attachment_bytes: 0,
            history_dropped: 0,
        };
        for l in items.iter().filter(|l| l.vault == v.id) {
            p.items += 1;
            p.passkeys += l.item.passkeys.len();
            p.totp += l.item.totp.is_some() as usize;
            p.attachments += l.item.attachments.len();
            p.attachment_bytes += l.item.attachments.iter().map(|a| a.size).sum::<u64>();
            if let Ok(h) = local.transport().item_history(&v.id, &l.id).await {
                p.history_dropped += h.revisions.len();
            }
        }
        out.push(p);
    }
    let mut duplicates = Vec::new();
    if let Some(t @ Target::Merge { into }) = target {
        vault_for(t, &account_vaults, account_root, into)?;
        let mut journal = Journal::default();
        let mut c = Copier {
            local,
            remote,
            all: &items,
            rule: DuplicateRule::KeepBoth,
            strict: false,
            taken: HashSet::new(),
            journal: &mut journal,
            save: None,
        };
        let dest = c.read(into).await?;
        for l in items.iter().filter(|l| !l.item.is_key_entry()) {
            match c.place(&dest, l).await? {
                Place::Held(id) | Place::Over(id) => {
                    c.taken.insert((*into, id));
                }
                Place::New(_) => {
                    let twin = c.twins(&dest, l).next();
                    if let Some((id, account_modified)) = twin.map(|(id, it)| (id, it.updated)) {
                        c.taken.insert((*into, id));
                        duplicates.push(Duplicate {
                            local_item: l.id,
                            account_item: id,
                            title: l.item.title.clone(),
                            local_modified: l.item.updated,
                            account_modified,
                        });
                    }
                }
            }
        }
    }
    let already_in_account = vaults
        .iter()
        .filter_map(|v| home(&account_vaults, account_root, &v.id))
        .map(|v| v.id)
        .collect();
    Ok(UpgradePlan {
        vaults: out,
        already_in_account,
        account_vaults,
        same_root: ct_eq(local_root.as_bytes(), account_root.as_bytes()),
        duplicates,
    })
}

// ---- copying ---------------------------------------------------------------------------------------------------------

struct Ticker<'a> {
    done: u64,
    total: u64,
    cb: &'a mut dyn FnMut(Progress),
}
impl Ticker<'_> {
    fn tick(&mut self, n: u64) {
        self.done += n;
        (self.cb)(Progress {
            done: self.done.min(self.total),
            total: self.total,
        });
    }
}

/// What to do with a local item in the account's vault.
enum Place {
    /// The account has it, as this item: it says the same, or it did until it was changed in the account. After "Keep
    /// the newer one" also a duplicate that is not older and has every value of it.
    Held(Uuid),
    /// Written over this item: only this device changed it, or the person chose the newer one.
    Over(Uuid),
    /// Put in as an item of its own, under this id.
    New(Uuid),
}

struct Copier<'a, L: PassTransport, LC: PassCache, R: PassTransport, RC: PassCache> {
    local: &'a SyncClient<L, LC>,
    remote: &'a mut SyncClient<R, RC>,
    /// Every item on this device.
    all: &'a [LocalItem],
    rule: DuplicateRule,
    /// For what a check did not find in the account: it goes in as an item of its own, and files are read back.
    strict: bool,
    /// The account's items (vault and id) that already stand for an item on this device.
    taken: HashSet<(Uuid, Uuid)>,
    /// For [`Journal::complete`] and [`Journal::files`].
    journal: &'a mut Journal,
    /// Keeps the journal after each item that brought files.
    save: Option<Save<'a>>,
}

impl<L: PassTransport, LC: PassCache, R: PassTransport, RC: PassCache> Copier<'_, L, LC, R, RC> {
    /// The account's vault `vault` as it is now.
    async fn read(&self, vault: &Uuid) -> Result<Dest, PassError> {
        let mut dest = Dest::read(self.remote, vault).await?;
        dest.find_copies(self.all)?;
        Ok(dest)
    }

    /// The duplicates that may stand for `l`. A duplicate stands for one item on this device, so never one that is the
    /// copy of another item, or that already stands for one. The run and the check both ask here.
    fn twins<'d>(&self, dest: &'d Dest, l: &LocalItem) -> impl Iterator<Item = (Uuid, &'d Item)> {
        let me = (l.vault, l.id);
        dest.twins(&l.item).filter(move |(id, _)| {
            !self.taken.contains(&(dest.vault, *id))
                && dest.copies.get(id).is_none_or(|of| *of == me)
        })
    }

    /// What the history of both sides says of `l` and the account's live item `it` with its id, which is not the same:
    /// `Over` when only this device changed it, `Held` when the account had this version and has a later one now.
    /// `None`: both changed it, or it is not clear.
    async fn compare(
        &self,
        dest: &Dest,
        l: &LocalItem,
        id: Uuid,
        it: &Item,
    ) -> Result<Option<Place>, PassError> {
        let (mine, theirs) = (version(&l.item)?, version(it)?);
        for p in past(self.local, &l.vault, &l.id).await? {
            if version(&p)? == theirs {
                return Ok(Some(Place::Over(id)));
            }
        }
        if l.fits(it) && it.updated >= l.item.updated {
            for p in past(self.remote, &dest.vault, &id).await? {
                if version(&p)? == mine {
                    return Ok(Some(Place::Held(id)));
                }
            }
        }
        Ok(None)
    }

    /// `Held` leaves out the bytes of the files.
    async fn place(&self, dest: &Dest, l: &LocalItem) -> Result<Place, PassError> {
        let mine = content(&l.item)?;
        if let Some((id, _)) = dest.with(&mine).find(|(_, it)| l.fits(it)) {
            return Ok(Place::Held(id));
        }
        let mut held = None;
        for (id, it) in dest.same_id(l) {
            match self.compare(dest, l, id, it).await? {
                Some(Place::Over(id))
                    if !self.strict && !self.taken.contains(&(dest.vault, id)) =>
                {
                    return Ok(Place::Over(id));
                }
                Some(Place::Held(id)) => held = held.or(Some(id)),
                _ => {}
            }
        }
        if let Some(id) = held {
            return Ok(Place::Held(id));
        }
        if self.rule == DuplicateRule::KeepNewer {
            let mine = values(&l.item);
            let held = self.twins(dest, l).find(|(_, it)| {
                it.updated >= l.item.updated && l.fits(it) && mine.is_subset(&values(it))
            });
            if let Some((id, _)) = held {
                return Ok(Place::Held(id));
            }
            // Not when its history would be the only place left for what this device's copy lacks.
            let over = self.twins(dest, l).find(|(_, it)| {
                let files = &l.item.attachments;
                !self.strict
                    && it.updated < l.item.updated
                    && values(it).is_subset(&mine)
                    && it
                        .attachments
                        .iter()
                        .all(|a| files.iter().any(|m| same_file(a, m)))
            });
            if let Some((id, _)) = over {
                return Ok(Place::Over(id));
            }
        }
        let free = |id: &Uuid| dest.rows.get(id).is_none_or(|r| !r.live);
        let id = l.ids_in(&dest.vault).find(free);
        Ok(Place::New(id.unwrap_or_else(Uuid::new_v4)))
    }

    /// Brings `l` into `dest`, with its files.
    async fn copy_item(&mut self, dest: &mut Dest, l: &LocalItem) -> Result<(), PassError> {
        let mut tries = 0;
        let (id, fresh) = loop {
            let place = self.place(dest, l).await?;
            let (id, over) = match place {
                Place::Held(id) => break (id, HashSet::new()),
                Place::Over(id) => (id, dest.item(&id)),
                Place::New(id) => (id, None),
            };
            let mut want = l.item.clone();
            // Never put in the trash there; out of it only when that is what this device changed.
            if let Some(theirs) = over.filter(|_| l.item.trashed.is_some()) {
                want.trashed = theirs.trashed;
            }
            // A file gets a fresh id, unless the account lists it: the server may still be clearing up an old one.
            let mut fresh = HashSet::new();
            for a in &mut want.attachments {
                let theirs = over.and_then(|t| t.attachments.iter().find(|t| same_file(a, t)));
                a.id = match theirs {
                    Some(t) => t.id.clone(),
                    None => {
                        let new = Uuid::new_v4().to_string();
                        fresh.insert(new.clone());
                        new
                    }
                };
            }
            let kept = dest.keys.get(&id).filter(|_| over.is_some());
            if let Some(k) = kept.or(l.key.as_ref()) {
                let key = ItemKey::from_bytes(*k.as_bytes());
                self.remote.set_item_key(dest.vault, id, key);
            }
            let base = dest.rows.get(&id).map_or(0, |r| r.revision);
            // An entry has its words named already (`entries_for_account`).
            match self.remote.put_tested(&dest.vault, &id, &want, base).await {
                Ok(rev) => {
                    dest.set(id, rev, true, Some(want))?;
                    break (id, fresh);
                }
                // Changed in the account just now: looked at again.
                Err(PassError::Transport(TransportError::Conflict { .. })) if tries < 3 => {
                    tries += 1;
                    *dest = self.read(&dest.vault).await?;
                }
                Err(e) => return Err(e),
            }
        };
        self.taken.insert((dest.vault, id));
        let before = self.journal.complete.len();
        for mine in &l.item.attachments {
            self.copy_file(dest, &id, l, mine, &fresh).await?;
        }
        if self.journal.complete.len() > before
            && let Some(save) = &mut self.save
        {
            save(self.journal)?;
        }
        Ok(())
    }

    /// Brings the file `mine` of `l` to the account's item `id`, which lists it. `fresh`: ids no file ever had.
    async fn copy_file(
        &mut self,
        dest: &mut Dest,
        id: &Uuid,
        l: &LocalItem,
        mine: &Attachment,
        fresh: &HashSet<String>,
    ) -> Result<(), PassError> {
        let Some(mut item) = dest.item(id).cloned() else {
            return Ok(());
        };
        let Some(at) = item.attachments.iter().position(|a| same_file(a, mine)) else {
            return Ok(());
        };
        let vault = dest.vault;
        let is_fresh = fresh.contains(&item.attachments[at].id);
        if !is_fresh && self.has_file(&vault, id, &item.attachments[at]).await? {
            return Ok(());
        }
        let from = (&l.vault, &l.id);
        let frames = match attach::read_frames(self.local.transport(), from, mine).await {
            Ok(f) => f,
            // Not whole on this device either: the check says so, and nothing is erased.
            Err(PassError::Transport(e)) if status_in(&e, &[404]) => return Ok(()),
            Err(e) => return Err(e),
        };
        let Ok(plain) = attach::open_all(mine, &frames).map(Zeroizing::new) else {
            return Ok(());
        };
        drop(frames);
        if !is_fresh {
            // An upload that stopped halfway goes on in its place.
            if self
                .upload(&vault, id, &item.attachments[at], &plain, false)
                .await?
            {
                let id = item.attachments[at].id.clone();
                self.journal.complete.insert(id);
                return Ok(());
            }
            // No place, or a complete file that is not this one, which stays: under a new id. An id is never used
            // again after its file was deleted, since the server clears the old bytes minutes later.
            item.attachments[at].id = Uuid::new_v4().to_string();
            if let Some(k) = dest.keys.get(id) {
                let key = ItemKey::from_bytes(*k.as_bytes());
                self.remote.set_item_key(vault, *id, key);
            }
            let base = dest.rows.get(id).map_or(0, |r| r.revision);
            let rev = self.remote.put_tested(&vault, id, &item, base).await?;
            dest.set(*id, rev, true, Some(item.clone()))?;
        }
        let att = item.attachments.swap_remove(at);
        self.upload(&vault, id, &att, &plain, true).await?;
        self.journal.complete.insert(att.id);
        Ok(())
    }

    /// Seals a file for its id and uploads it. `new`: makes its place first. `false`: it has no place that takes bytes.
    async fn upload(
        &self,
        vault: &Uuid,
        item: &Uuid,
        att: &Attachment,
        plain: &[u8],
        new: bool,
    ) -> Result<bool, PassError> {
        let t = self.remote.transport();
        let raw = Zeroizing::new(unb64(&att.key)?);
        let key: Zeroizing<[u8; 32]> =
            Zeroizing::new(raw.as_slice().try_into().map_err(|_| PassError::Decrypt)?);
        let frames = attach::seal_frames(FileKey::from_bytes(*key), &att.id, plain)?;
        if new {
            let stored: u64 = frames.iter().map(|f| f.len() as u64).sum();
            t.attachment_create(vault, item, &att.id, stored, frames.len() as u32)
                .await?;
        }
        for (i, f) in frames.iter().enumerate() {
            match t
                .attachment_put_chunk(vault, item, &att.id, i as u32, f)
                .await
            {
                Err(e) if !new && status_in(&e, &[400, 404]) => return Ok(false),
                r => r?,
            }
        }
        match t.attachment_complete(vault, item, &att.id).await {
            Err(e) if !new && status_in(&e, &[400, 404]) => Ok(false),
            r => r.map(|()| true).map_err(Into::into),
        }
    }

    /// Whether the account has this file complete. A strict look also reads it back once and opens it, which proves its
    /// size and every chunk; after that its last chunk is asked for again, with a GET, since the server counts writes only.
    /// The copying itself takes the journal's word for a file it finished: one that has gone since is found by the strict look.
    async fn has_file(
        &mut self,
        vault: &Uuid,
        item: &Uuid,
        att: &Attachment,
    ) -> Result<bool, PassError> {
        let t = self.remote.transport();
        let complete = self.journal.complete.contains(&att.id);
        if complete && !self.strict {
            return Ok(true);
        }
        if self.journal.files.contains(&att.id) {
            // The last chunk is the smallest one. Only a 404 says that the file is gone.
            let last = att.chunks.saturating_sub(1);
            return match t.attachment_get_chunk(vault, item, &att.id, last).await {
                Err(e) if status_in(&e, &[404]) => Ok(false),
                r => r.map(|_| true).map_err(Into::into),
            };
        }
        if !complete {
            // Fails on a file with a chunk missing; a complete one stays as it is.
            match t.attachment_complete(vault, item, &att.id).await {
                Err(e) if status_in(&e, &[400, 404]) => return Ok(false),
                r => r?,
            }
            self.journal.complete.insert(att.id.clone());
        }
        if !self.strict {
            return Ok(true);
        }
        match attach::read_frames(t, (vault, item), att).await {
            Ok(frames) if attach::open_all(att, &frames).is_ok() => {
                self.journal.files.insert(att.id.clone());
                Ok(true)
            }
            Ok(_) | Err(PassError::Decrypt) => Ok(false),
            Err(PassError::Transport(e)) if status_in(&e, &[404]) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Brings `items` of `vaults` into the account, and makes the vaults it does not have yet.
    #[allow(clippy::too_many_arguments)]
    async fn copy_all(
        &mut self,
        account_root: &ProductKey,
        mut account: Vec<VaultInfo>,
        target: &Target,
        device: Option<&str>,
        vaults: &[VaultInfo],
        items: &[&LocalItem],
        tk: &mut Ticker<'_>,
    ) -> Result<(), PassError> {
        // A merge brings every local vault into the same one.
        let mut open: Option<Dest> = None;
        for v in vaults {
            let into = match vault_for(target, &account, account_root, &v.id)? {
                Some(id) => id,
                None => {
                    let name = free_name(&v.name, &account, device);
                    let id = make_home(self.remote, account_root, v, name).await?;
                    account = self.remote.list_vaults_live(account_root).await?;
                    id
                }
            };
            if *target == Target::Separate {
                tk.tick(1);
            }
            let mut dest = match open.take().filter(|d| d.vault == into) {
                Some(d) => d,
                None => self.read(&into).await?,
            };
            for l in items.iter().filter(|l| l.vault == v.id) {
                self.copy_item(&mut dest, l).await?;
                tk.tick(1 + l.item.attachments.len() as u64);
            }
            open = Some(dest);
        }
        Ok(())
    }
}

/// [`run`] for a caller with the account session. The key entry is never copied into a vault that has members or open
/// invites (they would read it), nor into one made while this runs: it goes into the account's first own vault without them,
/// and when there is none the run is refused with `key_entry_protected` before any item is written. An entry the account
/// has in such a vault gets nothing written into it either, and counts as none ([`Journal::shared`]). With
/// travel mode on no vault is made: it would be hidden at once, and a hidden one may already be there. Nor does a vault that
/// holds the key entry go up then: the account's entry may be hidden, so it could not be completed or proven, and a second
/// one would show the words. Both are refused with [`TRAVEL_MODE_ON`] before anything is written.
#[allow(clippy::too_many_arguments)]
pub async fn run_guarded<
    D: crate::http::HttpDriver,
    L: PassTransport,
    LC: PassCache,
    R: PassTransport,
    RC: PassCache,
>(
    auth: &crate::auth::AuthSession<D>,
    local: &mut SyncClient<L, LC>,
    local_root: &ProductKey,
    remote: &mut SyncClient<R, RC>,
    account_root: &ProductKey,
    target: &Target,
    rule: DuplicateRule,
    journal: &mut Journal,
    save: Save<'_>,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), PassError> {
    let account = remote.list_vaults_live(account_root).await?;
    let mut into = BTreeSet::new();
    let mut entry = false;
    for v in local.list_vaults(local_root).await? {
        into.insert(vault_for(target, &account, account_root, &v.id)?);
        entry = entry || holds_key_entry(local, &v.id).await?;
    }
    if entry || into.contains(&None) {
        crate::travel::refuse_travelling(auth, TRAVEL_MODE_ON).await?;
    }
    // An entry under the account's own master key is the account's.
    let who = if entry && !same_root(local_root, account_root) {
        let (user_id, email) = crate::share::own_identity(auth).await?;
        Some(Who::of(account_root, &user_id, &email))
    } else {
        None
    };
    let mut shared = BTreeSet::new();
    let mut asked = BTreeSet::new();
    for v in account.iter().filter(|v| v.role == Role::Owner) {
        asked.insert(v.id);
        if crate::share::has_others(auth, &v.id).await? {
            shared.insert(v.id);
        }
    }
    run_inner(
        local,
        local_root,
        remote,
        account_root,
        target,
        rule,
        journal,
        save,
        progress,
        shared,
        Some(asked),
        who,
    )
    .await
}

/// Unguarded: the caller has no account session to ask who is in the target vault (tests, a new account).
/// Use [`run_guarded`] wherever there is one.
#[allow(clippy::too_many_arguments)]
pub async fn run<L: PassTransport, LC: PassCache, R: PassTransport, RC: PassCache>(
    local: &mut SyncClient<L, LC>,
    local_root: &ProductKey,
    remote: &mut SyncClient<R, RC>,
    account_root: &ProductKey,
    target: &Target,
    rule: DuplicateRule,
    journal: &mut Journal,
    save: Save<'_>,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), PassError> {
    run_inner(
        local,
        local_root,
        remote,
        account_root,
        target,
        rule,
        journal,
        save,
        progress,
        BTreeSet::new(),
        None,
        None,
    )
    .await
}

/// `shared`: own vaults of the account that others are in. `asked`: the ones that were asked about; `None`: nobody to ask.
/// `who`: whose account it is; `None`: not known, or it makes no difference.
#[allow(clippy::too_many_arguments)]
async fn run_inner<L: PassTransport, LC: PassCache, R: PassTransport, RC: PassCache>(
    local: &mut SyncClient<L, LC>,
    local_root: &ProductKey,
    remote: &mut SyncClient<R, RC>,
    account_root: &ProductKey,
    target: &Target,
    rule: DuplicateRule,
    journal: &mut Journal,
    save: Save<'_>,
    progress: &mut dyn FnMut(Progress),
    shared: BTreeSet<Uuid>,
    asked: Option<BTreeSet<Uuid>>,
    who: Option<Who>,
) -> Result<(), PassError> {
    let tag = account_tag(account_root);
    if journal.account.as_deref().is_some_and(|a| a != tag) {
        *journal = Journal {
            device: journal.device.take(),
            ..Default::default()
        };
    }
    if let Some(t) = &journal.target
        && (t != target || journal.rule != Some(rule))
    {
        return Err(fmt("the journal belongs to another upgrade"));
    }
    journal.account = Some(tag);
    journal.target = Some(target.clone());
    journal.rule = Some(rule);
    journal.shared = shared;
    journal.who = who;
    // A run that writes again has to be checked again: a stop halfway must not leave the old check standing.
    journal.verified = false;
    let (vaults, mut items) = load_local(local, local_root).await?;
    let account = remote.list_vaults_live(account_root).await?;
    // Before anything is written: every vault this run writes to is the account's own.
    for v in &vaults {
        vault_for(target, &account, account_root, &v.id)?;
    }
    if let Some(asked) = asked {
        // Made since the question: private only when that is known.
        let own = account.iter().filter(|v| v.role == Role::Owner);
        let new = own.map(|v| v.id).filter(|id| !asked.contains(id));
        journal.shared.extend(new);
    }
    save(journal)?;
    let mut tested = Tested::default();
    entries_for_account(
        remote,
        &mut items,
        local_root,
        account_root,
        journal.who.as_ref(),
        &mut tested,
    )?;
    let mut folded = fold_key_entries(
        remote,
        &account,
        &journal.shared,
        &items,
        local_root,
        account_root,
        &mut tested,
    )
    .await?;
    let one_root = same_root(local_root, account_root);
    join_key_entries(&mut items, &mut folded, one_root);
    let mut todo: Vec<&LocalItem> = Vec::new();
    // The key entries whose own place others can open: they go into `private` instead.
    let mut aside: Vec<&LocalItem> = Vec::new();
    for l in items.iter().filter(|l| !folded.contains(&(l.vault, l.id))) {
        let into = vault_for(target, &account, account_root, &l.vault)?;
        if l.item.is_key_entry() && into.is_some_and(|id| journal.shared.contains(&id)) {
            aside.push(l);
        } else {
            todo.push(l);
        }
    }
    let private = account
        .iter()
        .find(|v| v.role == Role::Owner && !journal.shared.contains(&v.id))
        .map(|v| v.id);
    // Still before anything is written: `fold_key_entries` writes only into an entry that is in a private vault.
    if !aside.is_empty() && private.is_none() {
        return Err(crate::model::key_entry_protected());
    }
    let all = || todo.iter().chain(&aside);
    let files: usize = all().map(|l| l.item.attachments.len()).sum();
    let made = matches!(target, Target::Separate) as usize * vaults.len();
    let mut tk = Ticker {
        done: 0,
        total: (made + all().count() + files) as u64,
        cb: progress,
    };
    let device = journal.device.clone();
    let mut c = Copier {
        local,
        remote,
        all: &items,
        rule,
        strict: false,
        taken: HashSet::new(),
        journal: &mut *journal,
        save: Some(&mut *save),
    };
    let device = device.as_deref();
    if let Some(id) = private.filter(|_| !aside.is_empty()) {
        let mut dest = c.read(&id).await?;
        for l in &aside {
            c.copy_item(&mut dest, l).await?;
            tk.tick(1 + l.item.attachments.len() as u64);
        }
    }
    let copied = c
        .copy_all(
            account_root,
            account,
            target,
            device,
            &vaults,
            &todo,
            &mut tk,
        )
        .await;
    // Also after a stop: the next try knows which files are complete.
    let saved = save(journal);
    copied.and(saved)
}

// ---- the proof -------------------------------------------------------------------------------------------------------

/// Walks every item on this device, trash included, and proves that the account has it, read fresh from the server
/// ([`Place::Held`], and every file read back). It does not look at what [`run`] decided. What is not proven is put in
/// as an item of its own, and proven again. `journal.verified` says whether everything is there.
pub async fn verify<L: PassTransport, LC: PassCache, R: PassTransport, RC: PassCache>(
    local: &mut SyncClient<L, LC>,
    local_root: &ProductKey,
    remote: &mut SyncClient<R, RC>,
    account_root: &ProductKey,
    journal: &mut Journal,
) -> Result<VerifyReport, PassError> {
    journal.verified = false;
    journal.proven.clear();
    let target = journal
        .target
        .clone()
        .filter(|_| {
            journal
                .account
                .as_ref()
                .is_none_or(|a| *a == account_tag(account_root))
        })
        .ok_or_else(|| fmt("nothing was upgraded into this account"))?;
    let mut again = true;
    let mut tested = Tested::default();
    loop {
        let (vaults, mut items) = load_local(local, local_root).await?;
        let account = remote.list_vaults_live(account_root).await?;
        entries_for_account(
            remote,
            &mut items,
            local_root,
            account_root,
            journal.who.as_ref(),
            &mut tested,
        )?;
        let held = if items.iter().any(|l| l.item.is_key_entry()) {
            account_key_entries(remote, &account, &journal.shared).await?
        } else {
            Vec::new()
        };
        let entries: Vec<&Item> = held.iter().map(|e| &e.item).collect();
        let mut c = Copier {
            local,
            remote,
            all: &items,
            rule: journal.rule.unwrap_or(DuplicateRule::KeepBoth),
            strict: true,
            taken: HashSet::new(),
            journal: &mut *journal,
            save: None,
        };
        let mut rep = VerifyReport::default();
        // Only for the vaults the account has: making one is for `run`, which asks about travel mode first.
        let mut there: Vec<VaultInfo> = Vec::new();
        let mut missing: Vec<&LocalItem> = Vec::new();
        let mut open: Option<Dest> = None;
        for v in &vaults {
            let into = vault_for(&target, &account, account_root, &v.id)?;
            let dest = match into {
                None => None,
                Some(id) => match open.take().filter(|d| d.vault == id) {
                    Some(d) => Some(d),
                    None => Some(c.read(&id).await?),
                },
            };
            match dest {
                Some(_) => there.push(v.clone()),
                None => rep.mismatches.push(v.id),
            }
            for l in items.iter().filter(|l| l.vault == v.id) {
                rep.items_total += 1;
                rep.attachments_total += l.item.attachments.len();
                if l.item.is_key_entry() {
                    let proof =
                        entry_proven(&l.item, &entries, local_root, account_root, &mut tested)?;
                    let mut files = 0;
                    if let Proof::In(n) = proof {
                        let e = &held[n];
                        for a in &l.item.attachments {
                            let theirs = e.item.attachments.iter().find(|t| same_file(a, t));
                            if let Some(t) = theirs {
                                files += c.has_file(&e.vault, &e.id, t).await? as usize;
                            }
                        }
                    }
                    rep.attachments_ok += files;
                    if proof != Proof::Missing && files == l.item.attachments.len() {
                        rep.items_ok += 1;
                    } else {
                        rep.mismatches.push(l.id);
                    }
                    continue;
                }
                let held = match &dest {
                    Some(d) => match c.place(d, l).await? {
                        Place::Held(id) => d.item(&id).map(|it| (id, it)),
                        _ => None,
                    },
                    None => None,
                };
                let mut files = 0;
                if let (Some((id, it)), Some(d)) = (&held, &dest) {
                    for a in &l.item.attachments {
                        let theirs = it.attachments.iter().find(|t| same_file(a, t));
                        if let Some(t) = theirs {
                            files += c.has_file(&d.vault, id, t).await? as usize;
                        }
                    }
                }
                rep.attachments_ok += files;
                match (&held, &dest) {
                    (Some((id, _)), Some(d)) if files == l.item.attachments.len() => {
                        rep.items_ok += 1;
                        c.taken.insert((d.vault, *id));
                    }
                    _ => {
                        rep.mismatches.push(l.id);
                        missing.push(l);
                    }
                }
            }
            open = dest;
        }
        if rep.mismatches.is_empty() || !again {
            journal.verified = rep.mismatches.is_empty();
            if journal.verified {
                let proven = items.iter().map(|l| (l.path(), l.ct_hash.clone()));
                journal.proven = proven.collect();
            }
            return Ok(rep);
        }
        again = false;
        let mut tk = Ticker {
            done: 0,
            total: 0,
            cb: &mut |_| {},
        };
        c.copy_all(
            account_root,
            account,
            &target,
            None,
            &there,
            &missing,
            &mut tk,
        )
        .await?;
    }
}

/// Erases the local vault (`first`, then the store and its files), and only when a fresh [`verify`] proves that the
/// account has everything in it, and nothing was saved here since. Otherwise [`NOT_IN_ACCOUNT`], and nothing is erased.
/// `may_erase` is asked last, while no other writer can touch the store: `false` when the host still holds something
/// for this vault outside the store.
#[allow(clippy::too_many_arguments)]
pub async fn finish<
    B: LocalBackend,
    L: PassTransport,
    LC: PassCache,
    R: PassTransport,
    RC: PassCache,
>(
    local: &mut SyncClient<L, LC>,
    local_root: &ProductKey,
    remote: &mut SyncClient<R, RC>,
    account_root: &ProductKey,
    journal: &mut Journal,
    save: Save<'_>,
    store: &LocalTransport<B>,
    first: &[&str],
    may_erase: &dyn Fn() -> bool,
) -> Result<(), PassError> {
    let checked = verify(local, local_root, remote, account_root, journal).await;
    save(journal)?;
    checked?;
    let proven = |v: &Uuid, i: &Uuid, ct: &str| {
        journal.proven.get(&format!("{v}:{i}")) == Some(&hex(&Sha256::digest(ct.as_bytes())))
    };
    if journal.verified && store.retire(first, proven, may_erase).await? {
        return Ok(());
    }
    journal.verified = false;
    save(journal)?;
    Err(refused(NOT_IN_ACCOUNT))
}

/// A new account made on a local master key.
pub struct NewAccount {
    pub user_id: String,
    pub session_token: Zeroizing<String>,
}

/// Creates the account for `email` on the local master key: core's sign-up with the 12 words adopted (no new
/// phrase, no prove step, the key is local). `email_code` is the code the host already asked for; its ticket
/// is taken here (the first verify leg), so no mail is sent. Fails with `wrong_key` if `phrase` is not `master`'s words (checked first: no request is sent, no
/// account is made). The password passes core's gate before the code is sent: a refused one leaves the single-use code
/// for the next password. The caller unlocks a session with the token and uploads the vault.
pub async fn create_account<D: crate::http::HttpDriver>(
    driver: &D,
    email: &str,
    password: &str,
    email_code: &str,
    phrase: &str,
    master: &beebeeb_core::kdf::MasterKey,
) -> Result<NewAccount, PassError> {
    prove_words(master, phrase).map_err(|_| PassError::Auth("wrong_key".into()))?;
    crate::password_copy::check_new_password(driver, password).await?;
    let created = beebeeb_account::signup::create_with_words(
        &crate::core_http::CoreHttp(driver),
        email,
        password,
        email_code,
        phrase,
        master,
    )
    .await?;
    Ok(NewAccount {
        user_id: created.user_id,
        session_token: created.session_token,
    })
}

/// The account entry of a vault's items (live, newest `created_ms` first wins).
pub fn find_account_entry<'a>(items: impl IntoIterator<Item = &'a Item>) -> Option<AccountEntry> {
    items
        .into_iter()
        .filter_map(AccountEntry::from_item)
        .max_by_key(|e| e.created_ms)
}

/// A key entry found in a vault (the client's cache holds it, with its revision and item key).
#[derive(Clone)]
pub struct FoundKeyEntry {
    pub vault: Uuid,
    pub id: Uuid,
    pub item: Item,
}

/// Where the key entry is and what it holds; `written` is false when nothing changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEntryState {
    pub vault: Uuid,
    pub id: Uuid,
    pub summary: KeyEntrySummary,
    pub written: bool,
}

/// Ranks two key entries: one that is not in the Trash above all, then the one holding the words, then the newest.
pub(crate) fn better(a: &Item, b: &Item) -> bool {
    let key = |i: &Item| {
        let s = KeyEntrySummary::of(i)?;
        Some((
            i.trashed.is_none(),
            s.has_words,
            s.has_account,
            s.created_ms,
        ))
    };
    key(a) > key(b)
}

/// The key entry of `vaults` (pulled into the client's cache first). With more than one (a merge left two), the one
/// holding the words wins, then the newest. Pass only vaults this root owns: never a received one.
pub async fn find_key_entry<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    vaults: &[Uuid],
) -> Result<Option<FoundKeyEntry>, PassError> {
    let mut best: Option<FoundKeyEntry> = None;
    for v in vaults {
        client.pull(v).await?;
        let mut rows = client.cache().list_items(v)?;
        rows.sort_by_key(|(id, _)| *id);
        for (id, c) in rows {
            if c.item.is_key_entry() && best.as_ref().is_none_or(|b| better(&c.item, &b.item)) {
                best = Some(FoundKeyEntry {
                    vault: *v,
                    id,
                    item: c.item,
                });
            }
        }
    }
    Ok(best)
}

/// Writes `up` into the key entry `found` (retitling a c2 account entry), or, with none, makes one in `new_in`.
/// Idempotent: nothing is written when the entry already holds all of `up`. Words are never removed.
pub async fn apply_key_entry<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    found: Option<FoundKeyEntry>,
    new_in: Option<Uuid>,
    up: &KeyEntryUpdate<'_>,
    now_ms: i64,
) -> Result<KeyEntryState, PassError> {
    let (vault, id, item, changed) = match found {
        Some(mut f) => {
            let changed = merge_key_entry(&mut f.item, up, now_ms);
            (f.vault, f.id, f.item, changed)
        }
        None => {
            let vault = new_in.ok_or_else(|| PassError::Format("no_vault".into()))?;
            (vault, Uuid::new_v4(), new_key_entry(up, now_ms), true)
        }
    };
    let summary = KeyEntrySummary::of(&item).ok_or_else(|| fmt("not a key entry"))?;
    if changed {
        client.save_item(&vault, &id, item).await?;
    }
    Ok(KeyEntryState {
        vault,
        id,
        summary,
        written: changed,
    })
}

/// Whether `vault` holds a live key entry (a stateless fetch: the cache is not touched).
pub async fn holds_key_entry<T: PassTransport, C: PassCache>(
    client: &SyncClient<T, C>,
    vault: &Uuid,
) -> Result<bool, PassError> {
    Ok(!key_entries_in(client, vault).await?.is_empty())
}

/// The live key entries of `vault`, read as [`holds_key_entry`] does.
pub(crate) async fn key_entries_in<T: PassTransport, C: PassCache>(
    client: &SyncClient<T, C>,
    vault: &Uuid,
) -> Result<Vec<Item>, PassError> {
    let rows = Dest::read(client, vault).await?.rows;
    Ok(rows
        .into_values()
        .filter_map(|r| r.item.filter(Item::is_key_entry))
        .collect())
}

/// One key entry of the account.
struct AccountRow {
    vault: Uuid,
    id: Uuid,
    revision: u64,
    item: Item,
}

/// The account's key entries in the vaults it owns, without those in `shared`.
async fn account_key_entries<R: PassTransport, RC: PassCache>(
    remote: &SyncClient<R, RC>,
    account: &[VaultInfo],
    shared: &BTreeSet<Uuid>,
) -> Result<Vec<AccountRow>, PassError> {
    let mut out = Vec::new();
    let own = |v: &&VaultInfo| v.role == Role::Owner && !shared.contains(&v.id);
    for v in account.iter().filter(own) {
        for (id, row) in Dest::read(remote, &v.id).await?.rows {
            if let Some(item) = row.item.filter(Item::is_key_entry) {
                out.push(AccountRow {
                    vault: v.id,
                    id,
                    revision: row.revision,
                    item,
                });
            }
        }
    }
    Ok(out)
}

/// Whether these 12 words open the master key that `root` comes from; also no when that could not be found out.
pub(crate) fn words_open(words: &str, root: &ProductKey) -> bool {
    words_test(words, root).unwrap_or(false)
}

/// The local key entries that are not copied, since the account has one that takes in what they hold, or they hold only the
/// words of the local vault's own key (which would not open the account). The account's best entry takes it, else another
/// one that lacks nothing already. An entry with more than words, account fields and blocks ([`fold_into`] says no) is left:
/// it is copied as an entry of its own. One that takes something in comes out of the Trash.
async fn fold_key_entries<R: PassTransport, RC: PassCache>(
    remote: &mut SyncClient<R, RC>,
    account: &[VaultInfo],
    shared: &BTreeSet<Uuid>,
    items: &[LocalItem],
    local_root: &ProductKey,
    account_root: &ProductKey,
    tested: &mut Tested,
) -> Result<HashSet<(Uuid, Uuid)>, PassError> {
    let mut folded = HashSet::new();
    let locals: Vec<&LocalItem> = items.iter().filter(|l| l.item.is_key_entry()).collect();
    if locals.is_empty() {
        return Ok(folded);
    }
    let one_root = same_root(local_root, account_root);
    let mut theirs = account_key_entries(remote, account, shared).await?;
    // The best one first; the others in the order they were read.
    if let Some(best) = (0..theirs.len()).reduce(|b, n| {
        if better(&theirs[n].item, &theirs[b].item) {
            n
        } else {
            b
        }
    }) {
        theirs.swap(0, best);
    }
    let before: Vec<Item> = theirs.iter().map(|t| t.item.clone()).collect();
    let mut took = vec![false; theirs.len()];
    for l in locals {
        let mut done = only_local(&l.item, local_root, account_root, tested)?;
        for (t, took) in theirs.iter_mut().zip(&mut took) {
            if !done && fold_into(&mut t.item, &l.item, one_root) {
                (done, *took) = (true, true);
            }
        }
        if done {
            folded.insert((l.vault, l.id));
        }
    }
    for ((t, before), took) in theirs.iter_mut().zip(before).zip(took) {
        if t.item != before || (took && t.item.trashed.is_some()) {
            // Its words get their names here too: one the local vault brought may open this account.
            crate::entry_move::name_words(&mut t.item, account_root, tested)?;
            t.item.trashed = None;
            remote
                .put_tested(&t.vault, &t.id, &t.item, t.revision)
                .await?;
        }
    }
    Ok(folded)
}

/// Error code of words that do not open the open master key.
pub const MASTER_KEY_MISMATCH: &str = "master_key_mismatch";

/// The words open `master` (core's derivation after normalising), else `Auth("master_key_mismatch")`; a malformed
/// phrase is a mismatch too.
pub fn prove_words(master: &beebeeb_core::kdf::MasterKey, words: &str) -> Result<(), PassError> {
    let mismatch = || PassError::Auth(MASTER_KEY_MISMATCH.into());
    let from_words = crate::auth::master_from_phrase(words).map_err(|_| mismatch())?;
    if ct_eq(&*from_words.to_bytes(), &*master.to_bytes()) {
        Ok(())
    } else {
        Err(mismatch())
    }
}

/// Epic Interfaces "Key entry": one entry per vault root, in the vault of `vaults` that already holds it, else in
/// the first of `vaults` (the caller passes only owned vaults without members, in order). The words come from
/// `sealed_words` (the local phrase seal), else from `offered_words` once they open `master` (`master_key_mismatch`,
/// nothing written), else the entry keeps its own. `fields` carries the account fields (its `words` is ignored).
/// Idempotent: a call that changes nothing writes nothing.
#[allow(clippy::too_many_arguments)]
pub async fn ensure_key_entry<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    vaults: &[Uuid],
    master: &beebeeb_core::kdf::MasterKey,
    sealed_words: Option<&str>,
    offered_words: Option<&str>,
    fields: KeyEntryUpdate<'_>,
    now_ms: i64,
) -> Result<KeyEntryState, PassError> {
    let words: Option<&str> = match (sealed_words, offered_words) {
        (Some(w), _) if !w.trim().is_empty() => Some(w),
        (_, Some(w)) => {
            prove_words(master, w)?;
            Some(w)
        }
        _ => None,
    };
    let found = find_key_entry(client, vaults).await?;
    let up = KeyEntryUpdate { words, ..fields };
    apply_key_entry(client, found, vaults.first().copied(), &up, now_ms).await
}
