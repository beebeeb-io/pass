//! Local to account upgrade (po-11): plan, run (separate or merge), verify, resume from a journal.
//!
//! Local is read through its own transport (raw rows for a separate copy); the remote client must have
//! listed its vaults (`list_vaults`) before `run`/`verify` so it holds the vault keys. Nothing here
//! deletes a local file: the caller wipes only after `verify` passes.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use beebeeb_core::chunk_stream::ChunkEncryptor;
use beebeeb_core::kdf::FileKey;
use beebeeb_core::product_keys::ProductKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::api::{CreateVault, PassTransport, PutItem, b64, unb64};
use crate::attach::{self, CHUNK_SIZE, copy_frames};
use crate::cache::PassCache;
use crate::envelope::{ItemKey, VaultKey, unwrap_vault_key, wrap_vault_key};
use crate::error::{PassError, TransportError};
use crate::model::{
    AccountEntry, Attachment, Item, ItemType, KeyEntrySummary, KeyEntryUpdate, merge_key_entry,
    new_key_entry,
};
use crate::store::LocalBackend;
use crate::sync::{SyncClient, VaultInfo};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Target {
    Separate,
    Merge { into: Uuid },
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum DuplicateRule {
    KeepBoth,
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
    /// Local vault ids that already exist in the account (a downgrade kept the account copy): a Separate
    /// copy puts over them at the current revision; Merge into one of them is the other way.
    pub already_in_account: Vec<Uuid>,
}

/// What `run` has done. Step keys: `v:{vault}`, `i:{vault}:{item}`, `a:{vault}:{item}:{attachment}`.
/// Holds ids only, never keys or plaintext.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Journal {
    #[serde(default)]
    pub target: Option<Target>,
    #[serde(default)]
    pub rule: Option<DuplicateRule>,
    #[serde(default)]
    pub done: BTreeSet<String>,
    /// Merge: `"{vault}:{item}"` -> the item id in the target; `"att:{old}"` -> new attachment id.
    #[serde(default)]
    pub ids: BTreeMap<String, String>,
    /// Merge: `"{vault}:{item}"` of local items the account's newer copy replaced.
    #[serde(default)]
    pub skipped: BTreeSet<String>,
    /// The account's only vault, empty when the upgrade began: deleted after a passing verify if still empty.
    #[serde(default)]
    pub placeholder: Option<Uuid>,
    #[serde(default)]
    pub verified: bool,
    /// Merge: the target vault's live items when the merge began, item id -> attachment count.
    #[serde(default)]
    pub before: BTreeMap<String, usize>,
    /// Item step key -> SHA-256 (hex) of the local ciphertext it copied: an item edited after its step
    /// is copied again on resume.
    #[serde(default)]
    pub hashes: BTreeMap<String, String>,
    /// Tag of the account the journal belongs to (a hash of the account root, never the key); a run
    /// signed into another account starts over.
    #[serde(default)]
    pub account: Option<String>,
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
    pub mismatches: Vec<Uuid>,
    /// Merge: what the target vault holds now, and what it must hold (account's own plus the merged ones).
    pub vault_items: usize,
    pub vault_attachments: usize,
    pub expected_items: usize,
    pub expected_attachments: usize,
}
pub const JOURNAL_FILE: &str = "upgrade.json";

type Save<'a> = &'a mut dyn FnMut(&Journal) -> Result<(), PassError>;

/// One live local item, opened.
struct LocalItem {
    vault: Uuid,
    id: Uuid,
    item: Item,
    key: Option<ItemKey>,
    /// SHA-256 (hex) of the stored local ciphertext.
    ct_hash: String,
}

fn hash_hex(ct: &str) -> String {
    Sha256::digest(ct.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn account_tag(root: &ProductKey) -> String {
    let mut h = Sha256::new();
    h.update(b"beebeeb-pass-upgrade-account-v1");
    h.update(root.as_bytes());
    h.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Deletes an upgrade journal that is not verified (start over). `Ok(true)` when one was removed; a
/// verified journal is refused, since finalizing it is what is left to do. Local data is never touched.
pub async fn abort<B: LocalBackend>(storage: &B) -> Result<bool, PassError> {
    let Some(bytes) = storage.read(JOURNAL_FILE).await? else {
        return Ok(false);
    };
    if serde_json::from_slice::<Journal>(&bytes).is_ok_and(|j| j.verified) {
        return Err(fmt("the upgrade is verified; finish it"));
    }
    storage.remove(JOURNAL_FILE).await?;
    Ok(true)
}

type RemoteMap = BTreeMap<Uuid, (u64, Option<Item>)>;

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn fmt(e: impl std::fmt::Display) -> PassError {
    PassError::Format(e.to_string())
}

fn url_key(u: &str) -> String {
    let l = u.trim().to_lowercase();
    let l = l.split_once("://").map(|(_, r)| r).unwrap_or(&l);
    let l = l.split(['?', '#']).next().unwrap_or("");
    l.trim_end_matches('/').to_string()
}

/// Same first login URL and the same username (case-insensitive) make two items duplicates.
fn dup_key(it: &Item) -> Option<(String, String)> {
    if it.item_type != ItemType::Login {
        return None;
    }
    let url = url_key(it.urls.first()?);
    if url.is_empty() {
        return None;
    }
    let user = it
        .fields
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case("username"))
        .map(|f| f.value.trim().to_lowercase())
        .unwrap_or_default();
    Some((url, user))
}

/// local `(vault, item)` -> account item id, one to one.
fn find_duplicates(locals: &[LocalItem], account: &RemoteMap) -> HashMap<(Uuid, Uuid), Uuid> {
    let mut index: HashMap<(String, String), Vec<Uuid>> = HashMap::new();
    for (id, (_, it)) in account {
        if let Some(k) = it.as_ref().and_then(dup_key) {
            index.entry(k).or_default().push(*id);
        }
    }
    let mut out = HashMap::new();
    for l in locals {
        if let Some(ids) = dup_key(&l.item).and_then(|k| index.get_mut(&k))
            && !ids.is_empty()
        {
            out.insert((l.vault, l.id), ids.remove(0));
        }
    }
    out
}

async fn load_local<L: PassTransport, LC: PassCache>(
    local: &mut SyncClient<L, LC>,
    local_root: &ProductKey,
) -> Result<(Vec<VaultInfo>, Vec<LocalItem>), PassError> {
    let vaults = local.list_vaults(local_root).await?;
    let mut items = Vec::new();
    for v in &vaults {
        local.pull(&v.id).await?;
        let mut rows = local.cache().list_items(&v.id)?;
        rows.sort_by_key(|(id, _)| *id);
        let raw = local.transport().list_items(&v.id, 0).await?;
        let hashes: HashMap<Uuid, String> = raw
            .items
            .iter()
            .filter(|r| !r.deleted)
            .filter_map(|r| Some((r.id, hash_hex(r.ciphertext.as_deref()?))))
            .collect();
        for (id, c) in rows {
            let key = local
                .item_key(&v.id, &id)
                .map(|k| ItemKey::from_bytes(*k.as_bytes()));
            items.push(LocalItem {
                vault: v.id,
                id,
                item: c.item,
                key,
                ct_hash: hashes.get(&id).cloned().unwrap_or_default(),
            });
        }
    }
    Ok((vaults, items))
}

async fn remote_items<R: PassTransport, RC: PassCache>(
    remote: &SyncClient<R, RC>,
    vault: &Uuid,
) -> Result<RemoteMap, PassError> {
    let (_, rows) = remote.fetch_since(vault, 0).await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.id, (r.revision, r.item)))
        .collect())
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
    if let Some(Target::Merge { into }) = target {
        if !account_vaults.iter().any(|v| v.id == *into) {
            return Err(fmt("the target vault is not in the account"));
        }
        let acc = remote_items(remote, into).await?;
        let dups = find_duplicates(&items, &acc);
        for l in &items {
            if let Some(a) = dups.get(&(l.vault, l.id)) {
                let ai = acc[a].1.as_ref();
                duplicates.push(Duplicate {
                    local_item: l.id,
                    account_item: *a,
                    title: l.item.title.clone(),
                    local_modified: l.item.updated,
                    account_modified: ai.map(|i| i.updated).unwrap_or(0),
                });
            }
        }
    }
    let already_in_account = vaults
        .iter()
        .filter(|v| account_vaults.iter().any(|a| a.id == v.id))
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

/// Puts a local item's ciphertext into the account's vault: at revision 0, or, when the item is already
/// there (kept by a downgrade, or copied by an earlier run), at the revision it has now.
async fn put_separate<R: PassTransport>(
    t: &R,
    vault: &Uuid,
    id: &Uuid,
    ct: &str,
) -> Result<(), PassError> {
    let body = |base_revision| PutItem {
        ciphertext: ct.to_string(),
        base_revision,
    };
    match t.put_item(vault, id, &body(0)).await {
        Ok(_) => Ok(()),
        Err(TransportError::Conflict { .. }) => {
            let resp = t.list_items(vault, 0).await?;
            match resp.items.iter().find(|r| r.id == *id) {
                Some(r) if !r.deleted && r.ciphertext.as_deref() == Some(ct) => Ok(()),
                Some(r) => {
                    t.put_item(vault, id, &body(r.revision)).await?;
                    Ok(())
                }
                None => Err(fmt(format!("item {id} already exists differently"))),
            }
        }
        Err(e) => Err(e.into()),
    }
}

fn is_exists(e: &PassError) -> bool {
    match e {
        PassError::Transport(TransportError::Conflict { .. }) => true,
        PassError::Transport(TransportError::Http { body, .. }) => body.contains("already exists"),
        _ => false,
    }
}

/// `copy_frames`; an attachment left by an earlier unfinished run is deleted and copied again.
async fn copy_att<S: PassTransport, D: PassTransport>(
    from: &S,
    from_at: (&Uuid, &Uuid),
    to: &D,
    to_at: (&Uuid, &Uuid),
    att: &Attachment,
) -> Result<(), PassError> {
    match copy_frames(from, from_at, to, to_at, att).await {
        Err(e) if is_exists(&e) => {
            // the id may belong to another vault or item (ids are global): the delete then finds nothing
            let _ = to.attachment_delete(to_at.0, to_at.1, &att.id).await;
            copy_frames(from, from_at, to, to_at, att).await
        }
        r => r,
    }
}

/// Re-seals the plaintext under `new_id` (same file key; the chunk AAD binds the attachment id) and uploads it.
async fn put_resealed<D: PassTransport>(
    to: &D,
    to_at: (&Uuid, &Uuid),
    att: &Attachment,
    new_id: &str,
    plain: &[u8],
) -> Result<(), PassError> {
    let raw = Zeroizing::new(unb64(&att.key)?);
    let kb: Zeroizing<[u8; 32]> =
        Zeroizing::new(raw.as_slice().try_into().map_err(|_| PassError::Decrypt)?);
    let enc_err = |e: &dyn std::fmt::Display| PassError::Encrypt(e.to_string());
    let mut enc = ChunkEncryptor::for_push_with_file_key(
        FileKey::from_bytes(*kb),
        new_id,
        plain.len() as u64,
        CHUNK_SIZE as u64,
    )
    .map_err(|e| enc_err(&e))?;
    let n = enc.chunk_plan().chunk_count as usize;
    let mut frames = Vec::with_capacity(n);
    for i in 0..n {
        let from = (i * CHUNK_SIZE).min(plain.len());
        let end = ((i + 1) * CHUNK_SIZE).min(plain.len());
        frames.push(
            enc.push_chunk(&plain[from..end])
                .map_err(|e| enc_err(&e))?
                .data,
        );
    }
    enc.finish().map_err(|e| enc_err(&e))?;
    let stored: u64 = frames.iter().map(|f| f.len() as u64).sum();
    match to
        .attachment_create(to_at.0, to_at.1, new_id, stored, n as u32)
        .await
    {
        Err(TransportError::Conflict { .. }) => {
            to.attachment_delete(to_at.0, to_at.1, new_id).await?;
            to.attachment_create(to_at.0, to_at.1, new_id, stored, n as u32)
                .await?;
        }
        Err(TransportError::Http { body, .. }) if body.contains("already exists") => {
            to.attachment_delete(to_at.0, to_at.1, new_id).await?;
            to.attachment_create(to_at.0, to_at.1, new_id, stored, n as u32)
                .await?;
        }
        r => r?,
    }
    let r: Result<(), PassError> = async {
        for (i, f) in frames.iter().enumerate() {
            to.attachment_put_chunk(to_at.0, to_at.1, new_id, i as u32, f)
                .await?;
        }
        to.attachment_complete(to_at.0, to_at.1, new_id).await?;
        Ok(())
    }
    .await;
    if let Err(e) = r {
        let _ = to.attachment_delete(to_at.0, to_at.1, new_id).await;
        return Err(e);
    }
    Ok(())
}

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

/// [`run`] for a caller with the account session: a merge into a vault that has members or open invites never
/// carries the key entry (it would be read by them). Such a merge with a local key entry still to copy is refused
/// with `key_entry_protected` before any item is written; pick another vault or Separate.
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
    let shared = match target {
        Target::Merge { into } => crate::share::has_others(auth, into).await?,
        Target::Separate => false,
    };
    run_inner(
        local, local_root, remote, account_root, target, rule, journal, save, progress, shared,
    )
    .await
}

/// Unguarded: the caller has no account session to ask who is in the target vault (tests, local-only flows).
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
        local, local_root, remote, account_root, target, rule, journal, save, progress, false,
    )
    .await
}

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
    shared_target: bool,
) -> Result<(), PassError> {
    let tag = account_tag(account_root);
    if journal.account.as_deref().is_some_and(|a| a != tag) {
        *journal = Journal::default();
    }
    journal.account = Some(tag);
    if let Some(t) = &journal.target
        && (t != target || journal.rule != Some(rule))
    {
        return Err(fmt("the journal belongs to another upgrade"));
    }
    let fresh = journal.target.is_none();
    journal.target = Some(target.clone());
    journal.rule = Some(rule);
    let (vaults, items) = load_local(local, local_root).await?;
    let account = remote.list_vaults(account_root).await?;
    if fresh && *target == Target::Separate && account.len() == 1 {
        let rows = remote.transport().list_items(&account[0].id, 0).await?;
        if rows.items.iter().all(|r| r.deleted) {
            journal.placeholder = Some(account[0].id);
        }
    }
    if fresh {
        save(journal)?;
    }
    let same_root = ct_eq(local_root.as_bytes(), account_root.as_bytes());
    fold_key_entries(remote, &account, &items, same_root, journal, save).await?;
    if shared_target
        && items.iter().any(|l| {
            l.item.is_key_entry() && !journal.skipped.contains(&format!("{}:{}", l.vault, l.id))
        })
    {
        return Err(crate::model::key_entry_protected());
    }
    let atts: u64 = items.iter().map(|l| l.item.attachments.len() as u64).sum();
    let vault_steps = if matches!(target, Target::Separate) {
        vaults.len() as u64
    } else {
        0
    };
    let mut tk = Ticker {
        done: 0,
        total: vault_steps + items.len() as u64 + atts,
        cb: progress,
    };
    match target {
        Target::Separate => {
            run_separate(
                local,
                local_root,
                remote,
                account_root,
                &vaults,
                &items,
                journal,
                save,
                &mut tk,
            )
            .await
        }
        Target::Merge { into } => {
            if !account.iter().any(|v| v.id == *into) {
                return Err(fmt("the target vault is not in the account"));
            }
            run_merge(local, remote, into, &items, rule, journal, save, &mut tk).await
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_separate<L: PassTransport, LC: PassCache, R: PassTransport, RC: PassCache>(
    local: &mut SyncClient<L, LC>,
    local_root: &ProductKey,
    remote: &mut SyncClient<R, RC>,
    account_root: &ProductKey,
    vaults: &[VaultInfo],
    items: &[LocalItem],
    journal: &mut Journal,
    save: Save<'_>,
    tk: &mut Ticker<'_>,
) -> Result<(), PassError> {
    let same_root = ct_eq(local_root.as_bytes(), account_root.as_bytes());
    for v in vaults {
        let step = format!("v:{}", v.id);
        let row = local
            .vault_rows()
            .iter()
            .find(|r| r.id == v.id)
            .cloned()
            .ok_or(PassError::UnknownVault(v.id))?;
        let key = unwrap_vault_key(local_root, &v.id, &unb64(&row.wrapped_key)?)?;
        if journal.done.contains(&step) {
            tk.tick(1);
        } else {
            let wrapped = if same_root {
                row.wrapped_key.clone()
            } else {
                b64(&wrap_vault_key(account_root, &v.id, &key)?)
            };
            let body = CreateVault {
                id: v.id,
                wrapped_key: wrapped,
                encrypted_meta: row.encrypted_meta.clone(),
            };
            match remote.transport().create_vault(&body).await {
                Ok(_) => {}
                Err(TransportError::Conflict { .. }) => {
                    let rows = remote.transport().list_vaults().await?;
                    // the same vault (same key) already in the account, e.g. kept by a downgrade
                    let same = rows.vaults.iter().find(|r| r.id == v.id).is_some_and(|r| {
                        unb64(&r.wrapped_key)
                            .ok()
                            .and_then(|w| unwrap_vault_key(account_root, &v.id, &w).ok())
                            .is_some_and(|k| ct_eq(k.as_bytes(), key.as_bytes()))
                    });
                    if !same {
                        return Err(fmt(format!("vault {} already exists differently", v.id)));
                    }
                }
                Err(e) => return Err(e.into()),
            }
            journal.done.insert(step);
            save(journal)?;
            tk.tick(1);
        }
        remote.add_vault_key(v.id, VaultKey::from_bytes(*key.as_bytes()));

        let raw = local.transport().list_items(&v.id, 0).await?;
        let stored: BTreeMap<Uuid, &str> = raw
            .items
            .iter()
            .filter(|r| !r.deleted)
            .filter_map(|r| Some((r.id, r.ciphertext.as_deref()?)))
            .collect();
        for l in items.iter().filter(|l| l.vault == v.id) {
            if journal.skipped.contains(&format!("{}:{}", v.id, l.id)) {
                tk.tick(1 + l.item.attachments.len() as u64);
                continue;
            }
            let step = format!("i:{}:{}", v.id, l.id);
            let hash = stored.get(&l.id).map(|ct| hash_hex(ct));
            if journal.done.contains(&step)
                && hash.is_some()
                && journal.hashes.get(&step) == hash.as_ref()
            {
                tk.tick(1);
            } else {
                let ct = stored
                    .get(&l.id)
                    .ok_or_else(|| fmt("local item has no stored row"))?;
                put_separate(remote.transport(), &v.id, &l.id, ct).await?;
                journal
                    .hashes
                    .insert(step.clone(), hash.unwrap_or_default());
                journal.done.insert(step);
                save(journal)?;
                tk.tick(1);
            }
            for a in &l.item.attachments {
                let step = format!("a:{}:{}:{}", v.id, l.id, a.id);
                if journal.done.contains(&step) {
                    tk.tick(1);
                    continue;
                }
                copy_att(
                    local.transport(),
                    (&v.id, &l.id),
                    remote.transport(),
                    (&v.id, &l.id),
                    a,
                )
                .await?;
                journal.done.insert(step);
                save(journal)?;
                tk.tick(1);
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_merge<L: PassTransport, LC: PassCache, R: PassTransport, RC: PassCache>(
    local: &mut SyncClient<L, LC>,
    remote: &mut SyncClient<R, RC>,
    into: &Uuid,
    items: &[LocalItem],
    rule: DuplicateRule,
    journal: &mut Journal,
    save: Save<'_>,
    tk: &mut Ticker<'_>,
) -> Result<(), PassError> {
    let mut map = remote_items(remote, into).await?;
    if journal.before.is_empty() && journal.done.is_empty() {
        journal.before = map
            .iter()
            .filter_map(|(id, (_, it))| Some((id.to_string(), it.as_ref()?.attachments.len())))
            .collect();
        save(journal)?;
    }
    let dups = find_duplicates(items, &map);
    let mut used: HashSet<Uuid> = map.keys().copied().collect();
    used.extend(journal.ids.values().filter_map(|s| s.parse::<Uuid>().ok()));
    for l in items {
        let lk = format!("{}:{}", l.vault, l.id);
        let n_atts = l.item.attachments.len() as u64;
        if journal.skipped.contains(&lk) {
            tk.tick(1 + n_atts);
            continue;
        }
        let target_id: Uuid = match journal.ids.get(&lk) {
            Some(s) => s.parse().map_err(fmt)?,
            None => {
                let dup = dups.get(&(l.vault, l.id)).copied();
                let t = match (dup, rule) {
                    (Some(acc), DuplicateRule::KeepNewer) => {
                        let acc_updated = map[&acc].1.as_ref().map(|i| i.updated).unwrap_or(0);
                        if l.item.updated > acc_updated {
                            acc
                        } else {
                            journal.skipped.insert(lk);
                            save(journal)?;
                            tk.tick(1 + n_atts);
                            continue;
                        }
                    }
                    _ if used.contains(&l.id) => {
                        for a in &l.item.attachments {
                            journal
                                .ids
                                .insert(format!("att:{}", a.id), Uuid::new_v4().to_string());
                        }
                        Uuid::new_v4()
                    }
                    _ => l.id,
                };
                used.insert(t);
                journal.ids.insert(lk.clone(), t.to_string());
                save(journal)?;
                t
            }
        };
        let mut want = l.item.clone();
        for a in &mut want.attachments {
            if let Some(n) = journal.ids.get(&format!("att:{}", a.id)) {
                a.id = n.clone();
            }
        }
        let step = format!("i:{}:{}", l.vault, l.id);
        if journal.done.contains(&step) && journal.hashes.get(&step) == Some(&l.ct_hash) {
            tk.tick(1);
        } else {
            let own = journal.done.contains(&step);
            put_want(
                remote,
                into,
                &target_id,
                &want,
                l.key.as_ref(),
                own,
                &mut map,
            )
            .await?;
            journal.hashes.insert(step.clone(), l.ct_hash.clone());
            journal.done.insert(step);
            save(journal)?;
            tk.tick(1);
        }
        for (i, a) in l.item.attachments.iter().enumerate() {
            let step = format!("a:{}:{}:{}", l.vault, l.id, a.id);
            if journal.done.contains(&step) {
                tk.tick(1);
                continue;
            }
            let mut reseal =
                (want.attachments[i].id != a.id).then(|| want.attachments[i].id.clone());
            if reseal.is_none() {
                let copied = copy_att(
                    local.transport(),
                    (&l.vault, &l.id),
                    remote.transport(),
                    (into, &target_id),
                    a,
                )
                .await;
                match copied {
                    Ok(()) => {}
                    // the id is taken in another vault or item (ids are global): seal under a fresh one,
                    // and put the item again with it
                    Err(e) if is_exists(&e) => {
                        let n = Uuid::new_v4().to_string();
                        journal.ids.insert(format!("att:{}", a.id), n.clone());
                        journal.done.remove(&format!("i:{}:{}", l.vault, l.id));
                        save(journal)?;
                        want.attachments[i].id = n.clone();
                        reseal = Some(n);
                        let item_step = format!("i:{}:{}", l.vault, l.id);
                        put_want(
                            remote,
                            into,
                            &target_id,
                            &want,
                            l.key.as_ref(),
                            true,
                            &mut map,
                        )
                        .await?;
                        journal.done.insert(item_step);
                    }
                    Err(e) => return Err(e),
                }
            }
            if let Some(n) = reseal {
                let plain = attach::download(local, &l.vault, &l.id, &a.id).await?;
                put_resealed(remote.transport(), (into, &target_id), a, &n, &plain).await?;
            }
            journal.done.insert(step);
            save(journal)?;
            tk.tick(1);
        }
    }
    Ok(())
}

/// Puts the merged item into the target at its current revision. An existing item that is not ours and
/// not a duplicate of this one is an error (`own` is true for an item this upgrade already put).
async fn put_want<R: PassTransport, RC: PassCache>(
    remote: &mut SyncClient<R, RC>,
    into: &Uuid,
    target_id: &Uuid,
    want: &Item,
    key: Option<&ItemKey>,
    own: bool,
    map: &mut RemoteMap,
) -> Result<(), PassError> {
    let base = match map.get(target_id) {
        Some((_, Some(it))) if it == want => None,
        Some((rev, Some(it))) => {
            if !own && (dup_key(it).is_none() || dup_key(it) != dup_key(want)) {
                return Err(fmt(format!("item {target_id} exists in the target")));
            }
            Some(*rev)
        }
        Some((rev, None)) => Some(*rev),
        None => Some(0),
    };
    if let Some(base) = base {
        if let Some(k) = key {
            remote.set_item_key(*into, *target_id, ItemKey::from_bytes(*k.as_bytes()));
        }
        let rev = remote.put_at(into, target_id, want, base).await?;
        map.insert(*target_id, (rev, Some(want.clone())));
    }
    Ok(())
}

fn digest(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().to_vec()
}

/// All frames of an attachment, or `None` when the transport says it is not there.
async fn frames_of<T: PassTransport>(
    t: &T,
    at: (&Uuid, &Uuid),
    att: &Attachment,
) -> Result<Option<Vec<Vec<u8>>>, PassError> {
    let mut out = Vec::new();
    for i in 0..att.chunks {
        match t.attachment_get_chunk(at.0, at.1, &att.id, i).await {
            Ok(f) => out.push(f),
            Err(TransportError::Http { status: 404, .. }) => return Ok(None),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(Some(out))
}

pub async fn verify<L: PassTransport, LC: PassCache, R: PassTransport, RC: PassCache>(
    local: &mut SyncClient<L, LC>,
    remote: &mut SyncClient<R, RC>,
    account_root: &ProductKey,
    journal: &mut Journal,
) -> Result<VerifyReport, PassError> {
    let target = journal
        .target
        .clone()
        .ok_or_else(|| fmt("nothing was upgraded"))?;
    let mut rep = VerifyReport::default();
    let mut expect: BTreeMap<String, usize> = BTreeMap::new();
    let vaults: Vec<Uuid> = local
        .transport()
        .list_vaults()
        .await?
        .vaults
        .iter()
        .map(|r| r.id)
        .collect();
    for v in &vaults {
        local.pull(v).await?;
    }
    match &target {
        Target::Separate => {
            let rows = remote.transport().list_vaults().await?;
            for v in &vaults {
                // the account's copy of the vault key must open with the account root
                let opens = rows.vaults.iter().find(|r| r.id == *v).is_some_and(|r| {
                    unb64(&r.wrapped_key)
                        .ok()
                        .and_then(|w| unwrap_vault_key(account_root, v, &w).ok())
                        .is_some()
                });
                if !opens {
                    rep.mismatches.push(*v);
                }
                let lraw = local.transport().list_items(v, 0).await?;
                let rraw = remote.transport().list_items(v, 0).await?;
                let theirs: HashMap<Uuid, Vec<u8>> = rraw
                    .items
                    .iter()
                    .filter(|r| !r.deleted)
                    .filter_map(|r| Some((r.id, Sha256::digest(r.ciphertext.as_deref()?).to_vec())))
                    .collect();
                for r in lraw
                    .items
                    .iter()
                    .filter(|r| !r.deleted && !journal.skipped.contains(&format!("{v}:{}", r.id)))
                {
                    rep.items_total += 1;
                    let mine = Sha256::digest(r.ciphertext.as_deref().unwrap_or("")).to_vec();
                    if theirs.get(&r.id).is_some_and(|t| ct_eq(t, &mine)) {
                        rep.items_ok += 1;
                    } else {
                        rep.mismatches.push(r.id);
                    }
                }
                for (id, c) in local.cache().list_items(v)? {
                    if journal.skipped.contains(&format!("{v}:{id}")) {
                        continue;
                    }
                    for a in &c.item.attachments {
                        rep.attachments_total += 1;
                        let l = frames_of(local.transport(), (v, &id), a).await?;
                        let r = frames_of(remote.transport(), (v, &id), a).await?;
                        match (l, r) {
                            (Some(l), Some(r)) if ct_eq(&digest(&l), &digest(&r)) => {
                                rep.attachments_ok += 1
                            }
                            _ => rep.mismatches.push(id),
                        }
                    }
                }
            }
        }
        Target::Merge { into } => {
            remote.pull(into).await?;
            let map = remote_items(remote, into).await?;
            let live: Vec<&Item> = map.values().filter_map(|(_, it)| it.as_ref()).collect();
            rep.vault_items = live.len();
            rep.vault_attachments = live.iter().map(|i| i.attachments.len()).sum();
            expect = journal.before.clone();
            for v in &vaults {
                for (id, c) in local.cache().list_items(v)? {
                    let lk = format!("{v}:{id}");
                    if journal.skipped.contains(&lk) {
                        continue;
                    }
                    let tid: Uuid = match journal.ids.get(&lk) {
                        Some(s) => s.parse().map_err(fmt)?,
                        None => id,
                    };
                    rep.items_total += 1;
                    expect.insert(tid.to_string(), c.item.attachments.len());
                    let mut want = c.item.clone();
                    let mut resealed = Vec::new();
                    for a in &mut want.attachments {
                        if let Some(n) = journal.ids.get(&format!("att:{}", a.id)) {
                            resealed.push((a.id.clone(), n.clone()));
                            a.id = n.clone();
                        }
                    }
                    let ok = matches!(map.get(&tid), Some((_, Some(it))) if *it == want);
                    if ok {
                        rep.items_ok += 1;
                    } else {
                        rep.mismatches.push(id);
                    }
                    for a in &c.item.attachments {
                        rep.attachments_total += 1;
                        let same = if let Some((_, n)) = resealed.iter().find(|(o, _)| *o == a.id) {
                            let l = attach::download(local, v, &id, &a.id).await;
                            let r = attach::download(remote, into, &tid, n).await;
                            matches!((l, r), (Ok(l), Ok(r)) if Sha256::digest(&l) == Sha256::digest(&r))
                        } else {
                            let l = frames_of(local.transport(), (v, &id), a).await?;
                            let r = frames_of(remote.transport(), (into, &tid), a).await?;
                            matches!((l, r), (Some(l), Some(r)) if ct_eq(&digest(&l), &digest(&r)))
                        };
                        if same {
                            rep.attachments_ok += 1;
                        } else {
                            rep.mismatches.push(id);
                        }
                    }
                }
            }
        }
    }
    if matches!(target, Target::Merge { .. }) {
        rep.expected_items = expect.len();
        rep.expected_attachments = expect.values().sum();
        if rep.vault_items != rep.expected_items
            || rep.vault_attachments != rep.expected_attachments
        {
            rep.mismatches.push(Uuid::nil());
        }
    }
    journal.verified = rep.mismatches.is_empty();
    if journal.verified
        && let Some(ph) = journal.placeholder
    {
        let rows = remote.transport().list_vaults().await?;
        if let Some(row) = rows.vaults.iter().find(|r| r.id == ph) {
            let empty = remote
                .transport()
                .list_items(&ph, 0)
                .await?
                .items
                .iter()
                .all(|r| r.deleted);
            if empty {
                remote.delete_vault(&ph, row.revision).await?;
            }
        }
        journal.placeholder = None;
    }
    Ok(rep)
}

/// A new account made on a local master key.
pub struct NewAccount {
    pub user_id: String,
    pub session_token: Zeroizing<String>,
}

/// Creates the account for `email` on the local master key: core's sign-up with the 12 words adopted (no new
/// phrase, no prove step, the key is local). `email_code` is the code the host already asked for; its ticket
/// is taken here (the first verify leg), so no mail is sent. Fails with `wrong_key` if `phrase` is not `master`'s words (checked first: no request is sent, no
/// account is made). The caller unlocks a session with the token and uploads the vault.
pub async fn create_account<D: crate::http::HttpDriver>(
    driver: &D,
    email: &str,
    password: &str,
    email_code: &str,
    phrase: &str,
    master: &beebeeb_core::kdf::MasterKey,
) -> Result<NewAccount, PassError> {
    use crate::account::{check_breach, load_policy, send, su_err};
    use beebeeb_core::signup_flow::SignupFlow;
    // Before any request: the words must be `master`, so a wrong key creates no account.
    let from_words = crate::auth::master_from_phrase(phrase)?;
    if *from_words.to_bytes() != *master.to_bytes() {
        return Err(PassError::Auth("wrong_key".into()));
    }
    let policy = load_policy(driver).await?;
    let terms_version = policy.terms_version.clone();
    let mut flow = SignupFlow::new(policy);
    // Only sets the address: the code was mailed before this call, the request is dropped unsent.
    flow.send_code(email).map_err(su_err)?;
    let req = flow.verify_code(email_code).map_err(su_err)?;
    let resp = send(driver, &req).await?;
    flow.on_code_verified(&resp).map_err(su_err)?;
    // The master key comes first (core d16f88d): adopting the words counts as confirmed, then the password opens.
    flow.adopt_phrase(phrase).map_err(su_err)?;
    let req = flow.breach_request(password);
    if let Some((status, body)) = check_breach(driver, req).await {
        flow.on_breach_response(status, &body);
    }
    flow.set_password(password, password).map_err(su_err)?;
    let req = flow.register_start().map_err(su_err)?;
    let resp = send(driver, &req).await?;
    let mut req = flow.on_register_start(&resp).map_err(su_err)?;
    if let (Some(v), Some(serde_json::Value::Object(o))) = (terms_version, req.body.as_mut()) {
        o.insert("terms_version".into(), serde_json::Value::String(v));
    }
    let resp = send(driver, &req).await?;
    let created = flow.on_register_finish(&resp).map_err(su_err)?;
    debug_assert_eq!(*created.master_key.to_bytes(), *master.to_bytes());
    driver.set_session_token(Some(created.session_token.as_str()));
    if let Some(req) = flow.terms_request() {
        // The account exists already: a failed terms record must not undo the sign-up.
        let _ = send(driver, &req).await;
    }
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

/// Ranks two key entries: the one holding the words first, then the newest.
fn better(a: &Item, b: &Item) -> bool {
    let (sa, sb) = (KeyEntrySummary::of(a), KeyEntrySummary::of(b));
    let key = |s: Option<KeyEntrySummary>| s.map(|s| (s.has_words, s.has_account, s.created_ms));
    key(sa) > key(sb)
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
    let (_, rows) = client.fetch_since(vault, 0).await?;
    Ok(rows
        .iter()
        .any(|r| r.item.as_ref().is_some_and(Item::is_key_entry)))
}

/// The account's key entry in its owned vaults (`owned`, already listed by `remote`), opened.
async fn account_key_entry<R: PassTransport, RC: PassCache>(
    remote: &SyncClient<R, RC>,
    owned: &[Uuid],
    except: &HashSet<Uuid>,
) -> Result<Option<(Uuid, Uuid, u64, Item)>, PassError> {
    let mut best: Option<(Uuid, Uuid, u64, Item)> = None;
    for v in owned {
        let (_, rows) = remote.fetch_since(v, 0).await?;
        for r in rows {
            if let Some(it) = r.item.filter(Item::is_key_entry)
                && !except.contains(&r.id)
                && best.as_ref().is_none_or(|b| better(&it, &b.3))
            {
                best = Some((*v, r.id, r.revision, it));
            }
        }
    }
    Ok(best)
}

/// Key entries of the local vaults are not copied when the account already has one or the roots differ (the
/// local words would not open the account): they go into `journal.skipped`. With the same root, what the local
/// entry holds and the account's lacks (the words, the account fields) is merged into the account's entry, so the
/// upgrade leaves exactly one entry and never drops the words.
async fn fold_key_entries<R: PassTransport, RC: PassCache>(
    remote: &mut SyncClient<R, RC>,
    account: &[VaultInfo],
    items: &[LocalItem],
    same_root: bool,
    journal: &mut Journal,
    save: Save<'_>,
) -> Result<(), PassError> {
    let locals: Vec<&LocalItem> = items
        .iter()
        .filter(|l| {
            l.item.is_key_entry() && !journal.skipped.contains(&format!("{}:{}", l.vault, l.id))
        })
        .collect();
    if locals.is_empty() {
        return Ok(());
    }
    let owned: Vec<Uuid> = account
        .iter()
        .filter(|v| v.role == crate::api::Role::Owner)
        .map(|v| v.id)
        .collect();
    // An entry with a local entry's id is that entry's earlier copy (a kept account copy): not the account's own.
    let ours: HashSet<Uuid> = locals.iter().map(|l| l.id).collect();
    let theirs = account_key_entry(remote, &owned, &ours).await?;
    let has_theirs = theirs.is_some();
    if same_root && let Some((vault, id, rev, mut it)) = theirs {
        let mut changed = false;
        for l in &locals {
            let words = crate::model::key_entry_words(&l.item);
            let acc = AccountEntry::from_item(&l.item);
            let mut up = acc
                .as_ref()
                .map(KeyEntryUpdate::account)
                .unwrap_or_default();
            // The account's own account fields stay; only what it lacks comes over.
            if AccountEntry::from_item(&it).is_some() {
                up = KeyEntryUpdate::default();
            }
            if crate::model::key_entry_words(&it).is_none() {
                up.words = words.as_ref().map(|w| w.as_str());
            }
            if up.words.is_none() && up.email.is_none() {
                continue;
            }
            let at = l.item.updated.max(it.updated);
            changed |= merge_key_entry(&mut it, &up, at);
        }
        if changed {
            remote.put_at(&vault, &id, &it, rev).await?;
        }
    }
    let mut any = false;
    for l in locals {
        // Same root, no entry in the account: the local one is copied as it is and becomes the account's entry.
        // Another root: words that open the local key only never reach the account.
        let drop = has_theirs || (!same_root && crate::model::key_entry_words(&l.item).is_some());
        if drop {
            journal.skipped.insert(format!("{}:{}", l.vault, l.id));
            any = true;
        }
    }
    if any { save(journal) } else { Ok(()) }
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
