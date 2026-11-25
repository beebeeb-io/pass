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

use crate::api::{b64, unb64, CreateVault, PassTransport, PutItem};
use crate::attach::{self, copy_frames, CHUNK_SIZE};
use crate::cache::PassCache;
use crate::envelope::{unwrap_vault_key, wrap_vault_key, ItemKey, VaultKey};
use crate::error::{PassError, TransportError};
use crate::model::{Attachment, Item, ItemType};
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
    key: Option<[u8; 32]>,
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
        if let Some(ids) = dup_key(&l.item).and_then(|k| index.get_mut(&k)) {
            if !ids.is_empty() {
                out.insert((l.vault, l.id), ids.remove(0));
            }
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
        for (id, c) in rows {
            let key = local.item_key(&v.id, &id).map(|k| *k.as_bytes());
            items.push(LocalItem {
                vault: v.id,
                id,
                item: c.item,
                key,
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
    Ok(UpgradePlan {
        vaults: out,
        account_vaults,
        same_root: ct_eq(local_root.as_bytes(), account_root.as_bytes()),
        duplicates,
    })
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
            to.attachment_delete(to_at.0, to_at.1, &att.id).await?;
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
    let kb: [u8; 32] = unb64(&att.key)?
        .try_into()
        .map_err(|_| PassError::Decrypt)?;
    let enc_err = |e: &dyn std::fmt::Display| PassError::Encrypt(e.to_string());
    let mut enc = ChunkEncryptor::for_push_with_file_key(
        FileKey::from_bytes(kb),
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
    if let Some(t) = &journal.target {
        if t != target || journal.rule != Some(rule) {
            return Err(fmt("the journal belongs to another upgrade"));
        }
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
                    let same = rows.vaults.iter().find(|r| r.id == v.id).is_some_and(|r| {
                        r.encrypted_meta == row.encrypted_meta
                            && unb64(&r.wrapped_key)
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
            let step = format!("i:{}:{}", v.id, l.id);
            if journal.done.contains(&step) {
                tk.tick(1);
            } else {
                let ct = stored
                    .get(&l.id)
                    .ok_or_else(|| fmt("local item has no stored row"))?;
                let body = PutItem {
                    ciphertext: (*ct).to_string(),
                    base_revision: 0,
                };
                match remote.transport().put_item(&v.id, &l.id, &body).await {
                    Ok(_) => {}
                    Err(TransportError::Conflict { .. }) => {
                        let resp = remote.transport().list_items(&v.id, 0).await?;
                        let same = resp.items.iter().any(|r| {
                            r.id == l.id && !r.deleted && r.ciphertext.as_deref() == Some(*ct)
                        });
                        if !same {
                            return Err(fmt(format!("item {} already exists differently", l.id)));
                        }
                    }
                    Err(e) => return Err(e.into()),
                }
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
        if journal.done.contains(&step) {
            tk.tick(1);
        } else {
            let existing = map.get(&target_id).cloned();
            let base = match &existing {
                Some((_, Some(it))) if *it == want => None,
                Some((rev, Some(it))) => {
                    if dup_key(it).is_none() || dup_key(it) != dup_key(&want) {
                        return Err(fmt(format!("item {target_id} exists in the target")));
                    }
                    Some(*rev)
                }
                Some((rev, None)) => Some(*rev),
                None => Some(0),
            };
            if let Some(base) = base {
                if let Some(k) = l.key {
                    remote.set_item_key(*into, target_id, ItemKey::from_bytes(k));
                }
                let rev = remote.put_at(into, &target_id, &want, base).await?;
                map.insert(target_id, (rev, Some(want.clone())));
            }
            journal.done.insert(step);
            save(journal)?;
            tk.tick(1);
        }
        for (a, w) in l.item.attachments.iter().zip(&want.attachments) {
            let step = format!("a:{}:{}:{}", l.vault, l.id, a.id);
            if journal.done.contains(&step) {
                tk.tick(1);
                continue;
            }
            if w.id != a.id {
                let plain = attach::download(local, &l.vault, &l.id, &a.id).await?;
                put_resealed(remote.transport(), (into, &target_id), a, &w.id, &plain).await?;
            } else {
                copy_att(
                    local.transport(),
                    (&l.vault, &l.id),
                    remote.transport(),
                    (into, &target_id),
                    a,
                )
                .await?;
            }
            journal.done.insert(step);
            save(journal)?;
            tk.tick(1);
        }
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
            for v in &vaults {
                let lraw = local.transport().list_items(v, 0).await?;
                let rraw = remote.transport().list_items(v, 0).await?;
                let theirs: HashMap<Uuid, Vec<u8>> = rraw
                    .items
                    .iter()
                    .filter(|r| !r.deleted)
                    .filter_map(|r| Some((r.id, Sha256::digest(r.ciphertext.as_deref()?).to_vec())))
                    .collect();
                for r in lraw.items.iter().filter(|r| !r.deleted) {
                    rep.items_total += 1;
                    let mine = Sha256::digest(r.ciphertext.as_deref().unwrap_or("")).to_vec();
                    if theirs.get(&r.id).is_some_and(|t| ct_eq(t, &mine)) {
                        rep.items_ok += 1;
                    } else {
                        rep.mismatches.push(r.id);
                    }
                }
                for (id, c) in local.cache().list_items(v)? {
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
    if journal.verified {
        if let Some(ph) = journal.placeholder {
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
    }
    Ok(rep)
}
