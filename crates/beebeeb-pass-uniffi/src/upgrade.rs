//! Upgrade (local -> account), downgrade (account -> local) and backup calls on `PassSession`.
//!
//! The crate does the work (`beebeeb_pass::{upgrade, downgrade, backup}`); this file proves the account
//! key, drives the journal in the host's storage, maps records and errors, and switches the session's mode.

use std::sync::{Arc, MutexGuard};

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::auth::SignInOutcome;
use beebeeb_pass::local::{LocalRoot, LocalRootFile, ROOT_FILE};
use beebeeb_pass::model::{AccountEntry, KeyEntryUpdate};
use beebeeb_pass::store::{LocalBackend, LocalTransport};
use beebeeb_pass::upgrade::{self as up, DuplicateRule, Journal, Target};
use beebeeb_pass::{PassError, backup, downgrade, link};
use uuid::Uuid;

use crate::local::{LocalStorage, StorageBackend};
use crate::session::{Inner, PassSession, SignInResult, new_client, new_local_client, uuid};
use crate::{PassFfiError, block_on, now_ms};

type R<T> = Result<T, PassFfiError>;

#[derive(uniffi::Enum, Clone, Debug, PartialEq)]
pub enum UpgradeTargetFfi {
    Separate,
    Merge { into_vault_id: String },
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq)]
pub enum DuplicateRuleFfi {
    KeepBoth,
    KeepNewer,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct PlanVaultFfi {
    pub id: String,
    pub name: String,
    pub items: u64,
    pub passkeys: u64,
    pub totp: u64,
    pub attachments: u64,
    pub attachment_bytes: u64,
    pub history_dropped: u64,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct AccountVaultFfi {
    pub id: String,
    pub name: String,
    pub role: String,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct DuplicateFfi {
    pub local_item_id: String,
    pub account_item_id: String,
    pub title: String,
    pub local_modified: i64,
    pub account_modified: i64,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct UpgradePlanFfi {
    pub vaults: Vec<PlanVaultFfi>,
    pub account_vaults: Vec<AccountVaultFfi>,
    pub same_root: bool,
    pub duplicates: Vec<DuplicateFfi>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct SkippedVaultFfi {
    pub id: String,
    pub name: String,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct DowngradePlanFfi {
    pub vaults: Vec<PlanVaultFfi>,
    pub skipped_shared: Vec<SkippedVaultFfi>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct VerifyReportFfi {
    pub items_ok: u64,
    pub items_total: u64,
    pub attachments_ok: u64,
    pub attachments_total: u64,
}

#[uniffi::export(with_foreign)]
pub trait ProgressSink: Send + Sync {
    fn on_progress(&self, done: u64, total: u64);
}

fn target_in(t: &UpgradeTargetFfi) -> R<Target> {
    Ok(match t {
        UpgradeTargetFfi::Separate => Target::Separate,
        UpgradeTargetFfi::Merge { into_vault_id } => Target::Merge {
            into: uuid(into_vault_id)?,
        },
    })
}

fn rule_in(r: DuplicateRuleFfi) -> DuplicateRule {
    match r {
        DuplicateRuleFfi::KeepBoth => DuplicateRule::KeepBoth,
        DuplicateRuleFfi::KeepNewer => DuplicateRule::KeepNewer,
    }
}

fn plan_vault(v: up::PlanVault) -> PlanVaultFfi {
    PlanVaultFfi {
        id: v.id.to_string(),
        name: v.name,
        items: v.items as u64,
        passkeys: v.passkeys as u64,
        totp: v.totp as u64,
        attachments: v.attachments as u64,
        attachment_bytes: v.attachment_bytes,
        history_dropped: v.history_dropped as u64,
    }
}

fn plan_out(p: up::UpgradePlan) -> UpgradePlanFfi {
    UpgradePlanFfi {
        vaults: p.vaults.into_iter().map(plan_vault).collect(),
        account_vaults: p
            .account_vaults
            .into_iter()
            .map(|v| AccountVaultFfi {
                id: v.id.to_string(),
                name: v.name,
                role: serde_json::to_value(v.role)
                    .ok()
                    .and_then(|r| r.as_str().map(str::to_string))
                    .unwrap_or_default(),
            })
            .collect(),
        same_root: p.same_root,
        duplicates: p
            .duplicates
            .into_iter()
            .map(|d| DuplicateFfi {
                local_item_id: d.local_item.to_string(),
                account_item_id: d.account_item.to_string(),
                title: d.title,
                local_modified: d.local_modified,
                account_modified: d.account_modified,
            })
            .collect(),
    }
}

fn report_out(r: &up::VerifyReport) -> VerifyReportFfi {
    VerifyReportFfi {
        items_ok: r.items_ok as u64,
        items_total: r.items_total as u64,
        attachments_ok: r.attachments_ok as u64,
        attachments_total: r.attachments_total as u64,
    }
}

fn verified(r: &up::VerifyReport) -> bool {
    r.mismatches.is_empty()
        && r.items_ok == r.items_total
        && r.attachments_ok == r.attachments_total
}

/// Stable codes: `Auth(code)` passes its code through (`wrong_password`, ...); the rest read as before.
fn code(e: PassError) -> PassFfiError {
    match e {
        PassError::Auth(c) => PassFfiError::msg(c),
        e => e.into(),
    }
}

fn not_proven() -> PassFfiError {
    PassFfiError::msg("not_proven")
}

fn verify_failed() -> PassFfiError {
    PassFfiError::msg("verify_failed")
}

/// Whether a journal (any shape) says it was verified: the field `verified` is `true`.
fn journal_verified(j: &Journal) -> bool {
    serde_json::to_value(j)
        .ok()
        .and_then(|v| v.get("verified").and_then(|b| b.as_bool()))
        .unwrap_or(false)
}

fn load_journal(b: &StorageBackend) -> R<Option<Journal>> {
    match block_on(b.read(up::JOURNAL_FILE))? {
        None => Ok(None),
        Some(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(PassFfiError::msg),
    }
}

fn save_journal(b: &StorageBackend, j: &Journal) -> Result<(), PassError> {
    let bytes = serde_json::to_vec(j).map_err(|e| PassError::Format(e.to_string()))?;
    block_on(b.write(up::JOURNAL_FILE, &bytes))
}

impl PassSession {
    fn create_account_inner(
        &self,
        email: String,
        password: String,
        email_code: String,
        api_base: String,
    ) -> R<()> {
        let (mut g, b) = self.gl()?;
        let g = &mut *g;
        let local = g.local.as_ref().ok_or(PassError::Locked)?;
        let file =
            block_on(LocalRootFile::load(&b))?.ok_or_else(|| PassFfiError::msg("no_root"))?;
        let phrase = local.phrase(&file)?;
        let vaults = block_on(g.client.list_vaults(local.pass_root())).map_err(code)?;
        if vaults.is_empty() {
            return Err(PassFfiError::msg("no_vault"));
        }
        let vault_ids: Vec<Uuid> = vaults.iter().map(|v| v.id).collect();
        let made = block_on(up::create_account(
            &g.driver,
            &email,
            &password,
            &email_code,
            &phrase,
            local.master(),
        ))
        .map_err(code)?;
        g.auth.adopt_session(&made.session_token);
        g.auth.unlock(local.master()).map_err(code)?;
        // The relay refuses a session that has not proven the account key (device-link lookups, approvals).
        block_on(link::prove_key(g.auth.driver(), local.master())).map_err(code)?;
        let now = now_ms();
        let entry = AccountEntry {
            email: email.trim().to_lowercase(),
            api_base,
            user_id: made.user_id,
            created_ms: now,
            password: Some(password.clone()),
        };
        // Before the upload, so the entry travels with the vault: the local vault's one key entry gets the adopted
        // words and the account fields (a c2 entry is retitled, never doubled), and the upload copies that one entry.
        block_on(up::ensure_key_entry(
            &mut g.client,
            &vault_ids,
            local.master(),
            Some(phrase.as_str()),
            None,
            KeyEntryUpdate::account(&entry),
            now,
        ))
        .map_err(code)?;
        let local_root = g.local.as_ref().ok_or(PassError::Locked)?.pass_root();
        let account_root = g.auth.pass_root().map_err(|_| not_proven())?;
        let mut remote = new_client(&g.driver);
        let mut journal = up::Journal::default();
        block_on(up::run(
            &mut g.client,
            local_root,
            &mut remote,
            account_root,
            &Target::Separate,
            DuplicateRule::KeepBoth,
            &mut journal,
            &mut |_| Ok(()),
            &mut |_| {},
        ))
        .map_err(code)?;
        let report = block_on(up::verify(
            &mut g.client,
            &mut remote,
            account_root,
            &mut journal,
        ))
        .map_err(code)?;
        // Saved so `upgrade_finalize` (the verified-journal gate) can retire the local vault after this call.
        save_journal(&b, &journal)?;
        if !verified(&report) {
            return Err(verify_failed());
        }
        Ok(())
    }

    /// The storage of a session in local mode, without holding the session lock.
    fn local_backend(&self) -> R<StorageBackend> {
        let st = self.g().storage.clone();
        st.map(StorageBackend)
            .ok_or_else(|| PassFfiError::msg("not_local"))
    }

    /// The guard of a session in local mode (storage present), with its storage.
    fn gl(&self) -> R<(MutexGuard<'_, Inner>, StorageBackend)> {
        let g = self.g();
        match g.storage.clone() {
            Some(st) => Ok((g, StorageBackend(st))),
            None => Err(PassFfiError::msg("not_local")),
        }
    }
}

#[uniffi::export]
impl PassSession {
    /// Proves the account key before any upload: `None` proves this vault's own root (the local phrase is
    /// the account phrase), `Some(phrase)` the account phrase's. A refusal is `false` and nothing is sent.
    /// On success the session's `auth` is unlocked with that master (the account root for the run).
    pub fn upgrade_prove(&self, account_phrase: Option<String>) -> R<bool> {
        let (mut g, _) = self.gl()?;
        let g = &mut *g;
        let phrase_master;
        let master: &MasterKey = match &account_phrase {
            None => g.local.as_ref().ok_or(PassError::Locked)?.master(),
            Some(p) => {
                phrase_master = match beebeeb_pass::auth::master_from_phrase(p) {
                    Ok(m) => m,
                    Err(PassError::Auth(_)) => return Ok(false),
                    Err(e) => return Err(e.into()),
                };
                &phrase_master
            }
        };
        match block_on(link::prove_key(&g.driver, master)) {
            Ok(()) => {}
            // Only the server's "that proof is not the account's" is a wrong phrase; a 401 on the start, a 5xx
            // or a lost connection is an error the caller must show as such.
            Err(PassError::Auth(c)) if c == "wrong_key" => return Ok(false),
            Err(e) => return Err(e.into()),
        }
        g.auth.assume_signed_in();
        g.auth.unlock(master).map_err(code)?;
        Ok(true)
    }

    /// "Turn on sync" sign-in while the local vault is open: the account sign-in runs on the session's
    /// `auth` and leaves the local vault unlocked (no lock, no re-open). A refusal changes nothing here.
    /// `SecondFactor` is finished by [`Self::upgrade_verify_second_factor`]; then `upgrade_prove` follows.
    pub fn upgrade_sign_in(&self, email: String, password: String) -> R<SignInResult> {
        let (mut g, _) = self.gl()?;
        Ok(match block_on(g.auth.sign_in(&email, &password))? {
            SignInOutcome::SignedIn => SignInResult::SignedIn,
            SignInOutcome::SecondFactor => SignInResult::SecondFactor,
        })
    }

    /// Finishes an `upgrade_sign_in` that answered `SecondFactor`. A wrong code keeps the pending step.
    pub fn upgrade_verify_second_factor(&self, code: String) -> R<SignInResult> {
        let (mut g, _) = self.gl()?;
        block_on(g.auth.verify_second_factor(&code))?;
        Ok(SignInResult::SignedIn)
    }

    pub fn upgrade_plan(&self, target: Option<UpgradeTargetFfi>) -> R<UpgradePlanFfi> {
        let (mut g, _) = self.gl()?;
        let g = &mut *g;
        let target = target.as_ref().map(target_in).transpose()?;
        let local_root = g.local.as_ref().ok_or(PassError::Locked)?.pass_root();
        let account_root = g.auth.pass_root().map_err(|_| not_proven())?;
        let mut remote = new_client(&g.driver);
        let plan = block_on(up::plan(
            &mut g.client,
            local_root,
            &mut remote,
            account_root,
            target.as_ref(),
        ))
        .map_err(code)?;
        Ok(plan_out(plan))
    }

    /// Copies the local vaults into the account, journalled in the storage (resumable), then verifies.
    /// A report that does not match is `verify_failed`; the journal stays, nothing is wiped.
    pub fn upgrade_run(
        &self,
        target: UpgradeTargetFfi,
        rule: DuplicateRuleFfi,
        progress: Arc<dyn ProgressSink>,
    ) -> R<VerifyReportFfi> {
        let (mut g, b) = self.gl()?;
        let g = &mut *g;
        let target = target_in(&target)?;
        let local_root = g.local.as_ref().ok_or(PassError::Locked)?.pass_root();
        let account_root = g.auth.pass_root().map_err(|_| not_proven())?;
        let mut remote = new_client(&g.driver);
        let mut journal = load_journal(&b)?.unwrap_or_default();
        let jb = b.clone();
        block_on(up::run(
            &mut g.client,
            local_root,
            &mut remote,
            account_root,
            &target,
            rule_in(rule),
            &mut journal,
            &mut |j| save_journal(&jb, j),
            &mut |p| progress.on_progress(p.done, p.total),
        ))
        .map_err(code)?;
        let report = block_on(up::verify(
            &mut g.client,
            &mut remote,
            account_root,
            &mut journal,
        ))
        .map_err(code)?;
        save_journal(&b, &journal)?;
        if !verified(&report) {
            return Err(verify_failed());
        }
        Ok(report_out(&report))
    }

    /// An upgrade was started and not finalized (a journal is in the storage).
    pub fn upgrade_pending(&self) -> bool {
        let Ok(b) = self.local_backend() else {
            return false;
        };
        matches!(block_on(b.read(up::JOURNAL_FILE)), Ok(Some(_)))
    }

    /// Only after a verified journal: the session becomes the account session (unlocked, remote client,
    /// no local root) and the local store, attachments, root and journal are wiped.
    pub fn upgrade_finalize(&self) -> R<()> {
        let (mut g, b) = self.gl()?;
        let g = &mut *g;
        match load_journal(&b)? {
            Some(j) if journal_verified(&j) => {}
            _ => return Err(verify_failed()),
        }
        if !g.auth.is_unlocked() {
            return Err(not_proven());
        }
        // Root first: a crash later leaves no root (the account has the data), never a root over an empty store.
        let store = block_on(LocalTransport::open(b.clone()))?;
        block_on(b.remove(ROOT_FILE))?;
        block_on(b.remove(up::JOURNAL_FILE))?;
        block_on(store.wipe())?;
        g.client = new_client(&g.driver);
        g.local = None;
        g.storage = None;
        Ok(())
    }

    /// Creates the account on the local master key (the vault's own words are adopted, so there is no prove
    /// step), writes the words and the account fields into the key entry ("Beebeeb Pass", one per root), then
    /// uploads the local vaults and verifies. The session stays local and is also signed in and unlocked for the
    /// account. `api_base` is only recorded in the entry (this crate does not know the host's base URL). The key
    /// entry keeps the account password (Guus 12-13, epic Decisions).
    pub fn create_account(
        &self,
        email: String,
        password: String,
        email_code: String,
        api_base: String,
    ) -> R<()> {
        self.create_account_inner(email, password, email_code, api_base)
    }

    /// Same as `create_account` (kept for hosts that call it for a password Pass generated).
    pub fn create_account_generated(
        &self,
        email: String,
        password: String,
        email_code: String,
        api_base: String,
    ) -> R<()> {
        self.create_account_inner(email, password, email_code, api_base)
    }

    /// Deletes an upgrade journal that is not verified, so the upgrade can start over (another account or choice).
    /// `true` when one was removed; a verified journal is refused. Local data is never touched.
    pub fn upgrade_abort(&self) -> R<bool> {
        let (_g, b) = self.gl()?;
        Ok(block_on(up::abort(&b))?)
    }

    /// What leaving the account for a local vault would copy (account mode, unlocked).
    pub fn downgrade_plan(&self) -> R<DowngradePlanFfi> {
        let mut g = self.ga()?;
        let g = &mut *g;
        let root = g.auth.pass_root().map_err(code)?;
        let p = block_on(downgrade::plan(&mut g.client, root)).map_err(code)?;
        Ok(DowngradePlanFfi {
            vaults: p.vaults.into_iter().map(plan_vault).collect(),
            skipped_shared: p
                .skipped_shared
                .into_iter()
                .map(|(id, name)| SkippedVaultFfi {
                    id: id.to_string(),
                    name,
                })
                .collect(),
        })
    }

    /// Creates the local vault set (`password`) in `storage`, copies `vault_ids`, verifies. On success the
    /// session is in local mode, unlocked; the host then signs out. On a failed verify the store is wiped
    /// and no root is written.
    pub fn downgrade_run(
        &self,
        storage: Arc<dyn LocalStorage>,
        password: String,
        vault_ids: Vec<String>,
        progress: Arc<dyn ProgressSink>,
    ) -> R<VerifyReportFfi> {
        let mut g = self.ga()?;
        let g = &mut *g;
        let b = StorageBackend(storage.clone());
        if block_on(b.read(ROOT_FILE))?.is_some() {
            return Err(PassFfiError::msg("already_exists"));
        }
        let vaults = vault_ids
            .iter()
            .map(|v| uuid(v))
            .collect::<R<Vec<Uuid>>>()?;
        let account_root = g.auth.pass_root().map_err(code)?;
        let (root, file) = LocalRoot::create(&password, now_ms()).map_err(code)?;
        let store = block_on(LocalTransport::open(b.clone()))?;
        let report = block_on(downgrade::run(
            &mut g.client,
            account_root,
            &store,
            &root,
            &vaults,
            &mut |p| progress.on_progress(p.done, p.total),
        ));
        let report = match report {
            Ok(r) if verified(&r) => r,
            Ok(_) => {
                let _ = block_on(store.wipe());
                return Err(verify_failed());
            }
            Err(e) => {
                let _ = block_on(store.wipe());
                return Err(code(e));
            }
        };
        block_on(file.save(&b))?;
        g.client = new_local_client(store);
        g.local = Some(root);
        g.storage = Some(storage);
        Ok(report_out(&report))
    }

    /// The backup file (ZIP, ciphertext only, device seals stripped) of this local vault set.
    pub fn backup_write(&self) -> R<Vec<u8>> {
        let b = self.local_backend()?;
        Ok(block_on(backup::backup_write(&b, now_ms()))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    use std::collections::{BTreeMap, HashMap};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);

    impl LocalStorage for Mem {
        fn read(&self, name: String) -> Result<Option<Vec<u8>>, PassFfiError> {
            Ok(self.0.lock().unwrap().get(&name).cloned())
        }
        fn write(&self, name: String, bytes: Vec<u8>) -> Result<(), PassFfiError> {
            self.0.lock().unwrap().insert(name, bytes);
            Ok(())
        }
        fn remove(&self, name: String) -> Result<(), PassFfiError> {
            self.0.lock().unwrap().remove(&name);
            Ok(())
        }
        fn list(&self, prefix: String) -> Result<Vec<String>, PassFfiError> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .keys()
                .filter(|k| k.starts_with(&prefix))
                .cloned()
                .collect())
        }
    }

    /// A fake account server over `HttpFetch`: key proof (optionally refusing `finish`), vaults and items.
    #[derive(Default)]
    struct Server {
        refuse_finish: bool,
        log: Mutex<Vec<(String, String)>>,
        vaults: Mutex<BTreeMap<String, serde_json::Value>>,
        items: Mutex<BTreeMap<(String, String), (u64, String)>>,
    }

    fn b64(b: &[u8]) -> String {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in b.chunks(3) {
            let n = c
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, v)| n | (*v as u32) << (16 - 8 * i));
            for i in 0..=c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            }
        }
        out
    }

    impl Server {
        fn handle(&self, method: &str, path: &str, body: Option<String>) -> (u16, String) {
            self.log
                .lock()
                .unwrap()
                .push((method.to_string(), path.to_string()));
            let json = |v: serde_json::Value| (200, v.to_string());
            let body: serde_json::Value = body
                .and_then(|b| serde_json::from_str(&b).ok())
                .unwrap_or(serde_json::Value::Null);
            let (p, q) = path.split_once('?').unwrap_or((path, ""));
            let parts: Vec<&str> = p.trim_matches('/').split('/').collect();
            match (method, parts.as_slice()) {
                ("POST", ["v1", "auth", "key-proof", "start"]) => json(serde_json::json!({
                    "session_id": Uuid::new_v4().to_string(),
                    "account_id": Uuid::new_v4().to_string(),
                    "nonce": b64(&[3; 32]),
                    "server_public_key": b64(&[9; 32]),
                })),
                ("POST", ["v1", "auth", "key-proof", "finish"]) => {
                    if self.refuse_finish {
                        (401, r#"{"error":"bad_proof"}"#.into())
                    } else {
                        json(serde_json::json!({}))
                    }
                }
                (
                    "POST",
                    [
                        "v1",
                        "devices",
                        "link",
                        "lookup-by-session" | "lookup-by-code",
                    ],
                ) => json(serde_json::json!({"id": "link-1", "device_name": "New phone"})),
                ("GET", ["v1", "pass", "vaults"]) => json(serde_json::json!({
                    "vaults": self.vaults.lock().unwrap().values().cloned().collect::<Vec<_>>()
                })),
                ("POST", ["v1", "pass", "vaults"]) => {
                    let id = body["id"].as_str().unwrap().to_string();
                    let mut row = body.clone();
                    row["role"] = "owner".into();
                    row["revision"] = 1.into();
                    self.vaults.lock().unwrap().insert(id, row);
                    json(serde_json::json!({"revision": 1}))
                }
                ("PUT", ["v1", "pass", "vaults", id]) => {
                    let mut vs = self.vaults.lock().unwrap();
                    let v = vs.get_mut(*id).unwrap();
                    v["encrypted_meta"] = body["encrypted_meta"].clone();
                    let rev = v["revision"].as_u64().unwrap() + 1;
                    v["revision"] = rev.into();
                    json(serde_json::json!({"revision": rev}))
                }
                ("GET", ["v1", "pass", "vaults", vid, "items"]) => {
                    let since: u64 = q.trim_start_matches("since=").parse().unwrap_or(0);
                    let items = self.items.lock().unwrap();
                    let rows: Vec<_> = items
                        .iter()
                        .filter(|((v, _), (r, _))| v == vid && *r > since)
                        .map(|((_, i), (r, c))| {
                            serde_json::json!({"id": i, "revision": r, "deleted": false, "ciphertext": c})
                        })
                        .collect();
                    let rev = items
                        .iter()
                        .filter(|((v, _), _)| v == vid)
                        .map(|(_, (r, _))| *r)
                        .max()
                        .unwrap_or(0);
                    json(serde_json::json!({"items": rows, "revision": rev}))
                }
                ("PUT", ["v1", "pass", "vaults", vid, "items", iid]) => {
                    let mut items = self.items.lock().unwrap();
                    let rev = items.values().map(|(r, _)| *r).max().unwrap_or(0) + 1;
                    items.insert(
                        (vid.to_string(), iid.to_string()),
                        (rev, body["ciphertext"].as_str().unwrap().to_string()),
                    );
                    json(serde_json::json!({"revision": rev}))
                }
                ("GET", ["v1", "pass", "vaults", _, "items", _, "history"]) => {
                    json(serde_json::json!({"revisions": []}))
                }
                _ => (404, r#"{"error":"not_found"}"#.into()),
            }
        }
    }

    struct Host(Arc<Server>);

    impl HttpFetch for Host {
        fn request(
            &self,
            m: String,
            p: String,
            b: Option<String>,
            _: Option<String>,
        ) -> Result<HttpReply, FetchError> {
            let (status, body) = self.0.handle(&m, &p, b);
            Ok(HttpReply { status, body })
        }
        fn request_with_headers(
            &self,
            m: String,
            p: String,
            b: Option<String>,
            t: Option<String>,
            _: HashMap<String, String>,
        ) -> Result<HttpReply, FetchError> {
            self.request(m, p, b, t)
        }
        fn request_bytes(
            &self,
            _: String,
            p: String,
            _: Option<Vec<u8>>,
            _: Option<String>,
            _: Option<String>,
        ) -> Result<HttpBytesReply, FetchError> {
            Err(FetchError::Network {
                message: format!("unexpected bytes call {p}"),
            })
        }
    }

    struct Sink;
    impl ProgressSink for Sink {
        fn on_progress(&self, _: u64, _: u64) {}
    }

    const PW: &str = "correct horse battery staple";

    fn item(title: &str) -> String {
        serde_json::json!({"type":"login","title":title,"username":"u","password":"p","urls":[],"notes":"","tags":[],"favorite":false,"created":1,"updated":1}).to_string()
    }

    fn local_session(server: Arc<Server>) -> (Arc<PassSession>, Arc<dyn LocalStorage>) {
        let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
        let s =
            PassSession::local_create(st.clone(), Arc::new(Host(server)), PW.into(), 1).unwrap();
        (s, st)
    }

    fn first_vault(s: &PassSession) -> String {
        let v: serde_json::Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
        v[0]["id"].as_str().unwrap().to_string()
    }

    #[test]
    fn upgrade_finalize_refuses_an_unverified_journal() {
        let (s, st) = local_session(Arc::default());
        let msg = |r: R<()>| r.unwrap_err().to_string();
        assert_eq!(msg(s.upgrade_finalize()), "verify_failed");
        // A journal that exists but was never verified is refused too, and nothing is wiped.
        st.write(
            up::JOURNAL_FILE.into(),
            serde_json::to_vec(&Journal::default()).unwrap(),
        )
        .unwrap();
        assert!(s.upgrade_pending());
        assert_eq!(msg(s.upgrade_finalize()), "verify_failed");
        assert!(s.is_local() && s.is_unlocked() && local_exists(st));
    }

    #[test]
    fn upgrade_abort_removes_an_unverified_journal_only() {
        let (s, st) = local_session(Arc::default());
        assert!(!s.upgrade_abort().unwrap(), "nothing to abort");
        st.write(
            up::JOURNAL_FILE.into(),
            serde_json::to_vec(&Journal::default()).unwrap(),
        )
        .unwrap();
        assert!(s.upgrade_pending());
        assert!(s.upgrade_abort().unwrap());
        assert!(!s.upgrade_pending());
        assert!(s.is_local() && local_exists(st.clone()));
        let j = Journal {
            verified: true,
            ..Default::default()
        };
        st.write(up::JOURNAL_FILE.into(), serde_json::to_vec(&j).unwrap())
            .unwrap();
        assert!(s.upgrade_abort().is_err());
        assert!(s.upgrade_pending());
    }

    #[test]
    fn health_report_in_local_mode_needs_no_account() {
        let (s, _) = local_session(Arc::default());
        let v = first_vault(&s);
        s.save_item(v.clone(), Uuid::new_v4().to_string(), item("a"), 0)
            .unwrap();
        let out = s.health_report(vec![v.clone()]).unwrap();
        let j: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(j["breached"].as_array().unwrap().is_empty());
        s.lock();
        assert!(s.health_report(vec![v]).is_err());
    }

    #[test]
    fn upgrade_prove_refused_uploads_nothing() {
        let server = Arc::new(Server {
            refuse_finish: true,
            ..Default::default()
        });
        let (s, _) = local_session(server.clone());
        assert!(!s.upgrade_prove(None).unwrap());
        assert!(!s.upgrade_prove(Some("not a real phrase".into())).unwrap());
        let log = server.log.lock().unwrap();
        assert!(log.iter().any(|(_, p)| p.ends_with("/key-proof/finish")));
        assert!(!log.iter().any(|(m, _)| m == "PUT"));
        assert!(!log.iter().any(|(_, p)| p.starts_with("/v1/pass")));
        drop(log);
        // Plan and run need the proof.
        assert_eq!(s.upgrade_plan(None).unwrap_err().to_string(), "not_proven");
        assert!(s.is_local());
    }

    #[test]
    fn approver_lookups_prove_the_key_first_when_the_session_holds_the_master() {
        let server = Arc::new(Server::default());
        let (s, _) = local_session(server.clone());
        {
            let mut g = s.g();
            g.auth.adopt_session("tok");
            g.auth.unlock(&MasterKey::from_bytes([7; 32])).unwrap();
        }
        let sid = "AAAAAAAAAAAAAAAAAAAAAA==".to_string();
        let info = s.clone().link_lookup_by_session(sid).unwrap();
        assert!(info.contains("link-1"));
        s.clone().link_lookup_by_code("ABCDE-FGHJK".into()).unwrap();
        let log = server.log.lock().unwrap();
        let at = |needle: &str| log.iter().position(|(_, p)| p.ends_with(needle)).unwrap();
        assert!(at("/key-proof/start") < at("/key-proof/finish"));
        assert!(at("/key-proof/finish") < at("/lookup-by-session"));
        assert_eq!(
            log.iter()
                .filter(|(_, p)| p.ends_with("/key-proof/finish"))
                .count(),
            2
        );
        drop(log);
        // A proof the relay refuses stops the lookup.
        let refuse = Arc::new(Server {
            refuse_finish: true,
            ..Default::default()
        });
        let (s, _) = local_session(refuse.clone());
        {
            let mut g = s.g();
            g.auth.adopt_session("tok");
            g.auth.unlock(&MasterKey::from_bytes([7; 32])).unwrap();
        }
        assert!(s.link_lookup_by_code("ABCDE-FGHJK".into()).is_err());
        assert!(
            !refuse
                .log
                .lock()
                .unwrap()
                .iter()
                .any(|(_, p)| p.contains("lookup-by"))
        );
    }

    #[test]
    fn account_mode_refuses_local_only_calls() {
        let s = PassSession::signed_out(Arc::new(Host(Arc::default())));
        assert_eq!(s.upgrade_prove(None).unwrap_err().to_string(), "not_local");
        assert!(!s.upgrade_pending());
        assert_eq!(s.backup_write().unwrap_err().to_string(), "not_local");
    }

    #[test]
    fn save_journal_round_trips_through_the_backend() {
        let (_, st) = local_session(Arc::default());
        let b = crate::local::StorageBackend(st);
        assert!(load_journal(&b).unwrap().is_none());
        let j = Journal {
            verified: true,
            ..Default::default()
        };
        save_journal(&b, &j).unwrap();
        assert!(load_journal(&b).unwrap().unwrap().verified);
    }

    #[test]
    fn mappings_round_trip() {
        let id = Uuid::new_v4();
        let t = target_in(&UpgradeTargetFfi::Merge {
            into_vault_id: id.to_string(),
        })
        .unwrap();
        assert_eq!(t, Target::Merge { into: id });
        assert_eq!(
            target_in(&UpgradeTargetFfi::Separate).unwrap(),
            Target::Separate
        );
        assert!(
            target_in(&UpgradeTargetFfi::Merge {
                into_vault_id: "nope".into()
            })
            .is_err()
        );
        assert_eq!(rule_in(DuplicateRuleFfi::KeepBoth), DuplicateRule::KeepBoth);
        assert_eq!(
            rule_in(DuplicateRuleFfi::KeepNewer),
            DuplicateRule::KeepNewer
        );

        let v = plan_vault(up::PlanVault {
            id,
            name: "Personal".into(),
            items: 5,
            passkeys: 1,
            totp: 2,
            attachments: 3,
            attachment_bytes: 4096,
            history_dropped: 6,
        });
        assert_eq!(
            v,
            PlanVaultFfi {
                id: id.to_string(),
                name: "Personal".into(),
                items: 5,
                passkeys: 1,
                totp: 2,
                attachments: 3,
                attachment_bytes: 4096,
                history_dropped: 6
            }
        );
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let p = plan_out(up::UpgradePlan {
            vaults: vec![],
            already_in_account: vec![],
            account_vaults: vec![beebeeb_pass::sync::VaultInfo {
                id,
                role: beebeeb_pass::api::Role::Editor,
                revision: 2,
                name: "Work".into(),
                icon: String::new(),
                color: String::new(),
            }],
            same_root: true,
            duplicates: vec![up::Duplicate {
                local_item: a,
                account_item: b,
                title: "x".into(),
                local_modified: 7,
                account_modified: 8,
            }],
        });
        assert!(p.same_root);
        assert_eq!(p.account_vaults[0].role, "editor");
        assert_eq!(p.duplicates[0].local_item_id, a.to_string());
        assert_eq!(p.duplicates[0].account_item_id, b.to_string());
        assert_eq!(
            (
                p.duplicates[0].local_modified,
                p.duplicates[0].account_modified
            ),
            (7, 8)
        );

        let r = up::VerifyReport {
            items_ok: 4,
            items_total: 5,
            attachments_ok: 1,
            attachments_total: 1,
            mismatches: vec![a],
            ..Default::default()
        };
        assert_eq!(
            report_out(&r),
            VerifyReportFfi {
                items_ok: 4,
                items_total: 5,
                attachments_ok: 1,
                attachments_total: 1
            }
        );
        assert!(!verified(&r));
        assert!(verified(&up::VerifyReport {
            items_ok: 5,
            items_total: 5,
            attachments_ok: 1,
            attachments_total: 1,
            mismatches: vec![],
            ..Default::default()
        }));
        assert_eq!(
            code(PassError::Auth("wrong_password".into())).to_string(),
            "wrong_password"
        );
    }

    #[test]
    fn local_lock_state_and_attachments() {
        let (s, _) = local_session(Arc::default());
        // po-09 reads `signed_out` for a local session; unlocked local reads the same (no account).
        assert_eq!(s.lock_state(), "signed_out");
        let vid = first_vault(&s);
        let iid = new_id();
        s.save_item(vid.clone(), iid.clone(), item("a"), 0).unwrap();
        struct P;
        impl AttachProgress for P {
            fn on_progress(&self, _: u32, _: u32) {}
        }
        let data = vec![7u8; 300_000];
        let att = s
            .attach_upload(
                vid.clone(),
                iid.clone(),
                "f.bin".into(),
                "application/octet-stream".into(),
                data.clone(),
                Arc::new(P),
            )
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(&att).unwrap();
        let aid = v["id"].as_str().unwrap().to_string();
        assert_eq!(
            s.attach_download(vid.clone(), iid.clone(), aid.clone())
                .unwrap(),
            data
        );
        s.attach_delete(vid, iid, aid).unwrap();
    }

    /// Run by the lead after L3: `cargo test -p beebeeb-pass-uniffi --locked -- --ignored upgrade_roundtrip_ffi`.
    #[test]
    #[ignore]
    fn upgrade_roundtrip_ffi() {
        let server = Arc::new(Server::default());
        let (s, st) = local_session(server.clone());
        let vid = first_vault(&s);
        for i in 0..5 {
            s.save_item(vid.clone(), new_id(), item(&format!("i{i}")), 0)
                .unwrap();
        }
        assert!(s.upgrade_prove(None).unwrap());
        let plan = s.upgrade_plan(Some(UpgradeTargetFfi::Separate)).unwrap();
        assert!(plan.same_root);
        assert_eq!(plan.vaults[0].items, 5);
        let r = s
            .upgrade_run(
                UpgradeTargetFfi::Separate,
                DuplicateRuleFfi::KeepBoth,
                Arc::new(Sink),
            )
            .unwrap();
        assert_eq!((r.items_ok, r.items_total), (5, 5));
        assert!(s.upgrade_pending());
        s.upgrade_finalize().unwrap();
        assert!(!s.is_local() && !local_exists(st.clone()) && !s.upgrade_pending());
        let vaults: serde_json::Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
        let total: usize = vaults
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                let id = v["id"].as_str().unwrap().to_string();
                let p: serde_json::Value =
                    serde_json::from_str(&s.pull_items(id, 0).unwrap()).unwrap();
                p["items"].as_array().unwrap().len()
            })
            .sum();
        assert_eq!(total, 5);
    }
}
