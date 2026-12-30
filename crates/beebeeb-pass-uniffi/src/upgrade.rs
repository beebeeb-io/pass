//! Upgrade (local -> account), downgrade (account -> local) and backup calls on `PassSession`.
//!
//! The crate does the work (`beebeeb_pass::{upgrade, downgrade, backup}`); this file proves the account
//! key, drives the journal in the host's storage, maps records and errors, and switches the session's mode.

use std::sync::{Arc, MutexGuard};

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::auth::SignInOutcome;
use beebeeb_pass::cache::MemoryCache;
use beebeeb_pass::entry_seal::EntryKeySlot;
use beebeeb_pass::http::{HttpDriver, HttpTransport};
use beebeeb_pass::local::{LocalRoot, LocalRootFile, ROOT_FILE};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{AccountEntry, KeyEntryUpdate};
use beebeeb_pass::patient::{Patient, Waiting};
use beebeeb_pass::store::{LocalBackend, LocalTransport};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::travel::refuse_travelling;
use beebeeb_pass::upgrade::{self as up, DuplicateRule, Journal, Target};
use beebeeb_pass::{backup, downgrade, link, share, PassError};
use uuid::Uuid;

use crate::driver::NativeDriver;
use crate::export::MissingFile;
use crate::local::{open_new_store, LocalStorage, StorageBackend};
use crate::session::{new_client, new_local_client, uuid, Inner, PassSession, SignInResult};
use crate::{block_on, now_ms, PassFfiError};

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
    /// Only an `owner` vault may be merged into; the run refuses any other (`not_your_vault`).
    pub role: String,
    /// An owned vault with members or open invites: they can read what goes into it.
    pub shared: bool,
    /// Items of an owned vault, without the trash and the "Beebeeb Pass" entry (0 for a vault of someone else).
    pub items: u64,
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
    /// The account's vaults that `vaults` came from (Go offline): "Keep separate" puts the items back into those.
    pub already_in_account: Vec<String>,
    /// The name each of `vaults` gets in the account when kept separate, in the same order.
    pub separate_names: Vec<String>,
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

/// What Go offline copied and checked, and the files that could not be fetched: those are only in the account.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct DowngradeReportFfi {
    pub report: VerifyReportFfi,
    pub missing: Vec<MissingFile>,
}

#[uniffi::export(with_foreign)]
pub trait ProgressSink: Send + Sync {
    fn on_progress(&self, done: u64, total: u64);
}

/// The host's last word before `upgrade_finalize` erases the offline vault. Asked while the session is busy and the store
/// is locked, so it must not call either: `false` when something for this vault still waits outside it.
#[uniffi::export(with_foreign)]
pub trait EraseGuard: Send + Sync {
    fn may_erase(&self) -> bool;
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

/// The only host that turns sync on through this crate is the iPhone app.
const DEVICE: &str = "iPhone";

fn plan_out(p: up::UpgradePlan, separate_names: Vec<String>) -> UpgradePlanFfi {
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
                shared: false,
                items: 0,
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
        already_in_account: p
            .already_in_account
            .iter()
            .map(|id| id.to_string())
            .collect(),
        separate_names,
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

/// An account client that waits out the server's write limit.
fn patient_client(
    driver: &NativeDriver,
    waiting: &Arc<Waiting>,
    slot: EntryKeySlot,
) -> SyncClient<HttpTransport<Patient<NativeDriver>>, MemoryCache> {
    SyncClient::new(
        HttpTransport(Patient::new(driver.clone(), waiting.clone())),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
    .with_entry_key(slot)
}

impl PassSession {
    /// `generated`: Pass made the password itself, so the key entry keeps it. A typed one is never written.
    fn create_account_inner(
        &self,
        email: String,
        password: String,
        email_code: String,
        api_base: String,
        generated: bool,
    ) -> R<()> {
        let (mut g, b) = self.gl()?;
        let g = &mut *g;
        // A sign-in left from another account ends here: signed in after a failure means this account was made.
        g.auth.sign_out();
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
            password: generated.then(|| password.clone()),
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
        let mut remote = patient_client(&g.driver, &self.waiting, g.auth.entry_key());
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
            local_root,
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
        let mut remote = new_client(&g.driver, g.auth.entry_key());
        let plan = block_on(up::plan(
            &mut g.client,
            local_root,
            &mut remote,
            account_root,
            target.as_ref(),
        ))
        .map_err(code)?;
        let names = up::separate_names(&plan, account_root, DEVICE);
        let mut out = plan_out(plan, names);
        for v in out.account_vaults.iter_mut().filter(|v| v.role == "owner") {
            let id = uuid(&v.id)?;
            v.shared = block_on(share::has_others(&g.auth, &id)).map_err(code)?;
            let (_, rows) = block_on(remote.fetch_live(&id, 0)).map_err(code)?;
            v.items = rows
                .iter()
                .filter_map(|r| r.item.as_ref())
                .filter(|i| i.trashed.is_none() && !i.is_key_entry())
                .count() as u64;
        }
        Ok(out)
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
        let mut remote = patient_client(&g.driver, &self.waiting, g.auth.entry_key());
        let mut journal = load_journal(&b)?.unwrap_or_default();
        journal.device = Some(DEVICE.into());
        let jb = b.clone();
        block_on(up::run_guarded(
            &g.auth,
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
            local_root,
            &mut remote,
            account_root,
            &mut journal,
        ));
        // Also after a stop: the next try knows which files were read back.
        save_journal(&b, &journal)?;
        let report = report.map_err(code)?;
        if !verified(&report) {
            return Err(verify_failed());
        }
        Ok(report_out(&report))
    }

    /// Seconds a running "Turn on sync" waits because the server asked it to slow down; 0 when it does not wait. Never
    /// blocks on the run.
    pub fn upgrade_waiting(&self) -> u64 {
        self.waiting.left()
    }

    /// The person ends that wait: the run fails, nothing is erased, and a later run goes on where it stopped.
    pub fn upgrade_stop_waiting(&self) {
        self.waiting.stop();
    }

    /// An upgrade was started and not finalized (its journal is in the storage).
    pub fn upgrade_pending(&self) -> bool {
        let Ok(b) = self.local_backend() else {
            return false;
        };
        match load_journal(&b) {
            Ok(j) => j.is_some_and(|j| !j.is_idle()),
            Err(_) => matches!(block_on(b.read(up::JOURNAL_FILE)), Ok(Some(_))),
        }
    }

    /// After a run that verified. The crate proves once more that the account has everything ([`up::finish`]), and
    /// only then wipes the local store, attachments, root and journal; the session becomes the account session
    /// (unlocked, remote client, no local root). Not proven, or refused by `check`, is `verify_failed`: nothing is
    /// wiped, the session stays.
    pub fn upgrade_finalize(&self, check: Arc<dyn EraseGuard>) -> R<()> {
        let (mut g, b) = self.gl()?;
        let g = &mut *g;
        let mut journal = match load_journal(&b)? {
            Some(j) if j.verified => j,
            _ => return Err(verify_failed()),
        };
        if !g.auth.is_unlocked() {
            return Err(not_proven());
        }
        let local_root = g.local.as_ref().ok_or(PassError::Locked)?.pass_root();
        let account_root = g.auth.pass_root().map_err(|_| not_proven())?;
        let mut remote = patient_client(&g.driver, &self.waiting, g.auth.entry_key());
        let store = block_on(LocalTransport::open(b.clone()))?;
        // Root first: a crash later leaves no root (the account has the data), never a root over an empty store.
        block_on(up::finish(
            &mut g.client,
            local_root,
            &mut remote,
            account_root,
            &mut journal,
            &mut |j| save_journal(&b, j),
            &store,
            &[ROOT_FILE, up::JOURNAL_FILE],
            &|| check.may_erase(),
        ))
        .map_err(code)?;
        g.client = new_client(&g.driver, g.auth.entry_key());
        g.local = None;
        g.storage = None;
        Ok(())
    }

    /// Creates the account on the local master key (the vault's own words are adopted, so there is no prove
    /// step), writes the words and the account fields into the key entry ("Beebeeb Pass", one per root), then
    /// uploads the local vaults and verifies. The session stays local and is also signed in and unlocked for the
    /// account. `api_base` is only recorded in the entry (this crate does not know the host's base URL). The person
    /// typed `password`, so it is not written into the key entry (Guus 12-22, epic Decisions).
    pub fn create_account(
        &self,
        email: String,
        password: String,
        email_code: String,
        api_base: String,
    ) -> R<()> {
        self.create_account_inner(email, password, email_code, api_base, false)
    }

    /// `create_account` with a password Pass generated: nobody typed it, so the key entry keeps it.
    pub fn create_account_generated(
        &self,
        email: String,
        password: String,
        email_code: String,
        api_base: String,
    ) -> R<()> {
        self.create_account_inner(email, password, email_code, api_base, true)
    }

    /// Stops an upgrade, so it can start over (another account or choice). What was copied stays in the account, and a
    /// later run finds it there. `true` when one was stopped. Local data is never touched.
    pub fn upgrade_abort(&self) -> R<bool> {
        let (_g, b) = self.gl()?;
        Ok(block_on(up::abort(&b))?)
    }

    /// Cancel before the end: stops an upgrade like `upgrade_abort` and ends the account's sign-in of this session, at the
    /// server too. The local vault stays open and as it was.
    pub fn upgrade_leave(&self) -> R<bool> {
        let (mut g, b) = self.gl()?;
        let stopped = block_on(up::abort(&b));
        // The server hears it after the session is free again: a slow answer must not keep the local vault waiting.
        let last = g.auth.is_signed_in().then(|| g.driver.apart());
        g.auth.sign_out();
        drop(g);
        if let Some(d) = last {
            // Best effort, as in `sign_out_remote`.
            let _ = block_on(d.request("POST", "/v1/auth/logout", None));
        }
        Ok(stopped?)
    }

    /// What leaving the account for a local vault would copy (account mode, unlocked). `travel_mode_on` while travel mode
    /// is on: the vaults it hides would not be copied. When that is not known, the failure itself.
    pub fn downgrade_plan(&self) -> R<DowngradePlanFfi> {
        let mut g = self.ga()?;
        let g = &mut *g;
        block_on(refuse_travelling(&g.auth, up::TRAVEL_MODE_ON)).map_err(code)?;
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
    /// session is in local mode, unlocked, and signed out of the account here; the host still ends that session on
    /// the server. On any failure the store is wiped and there is no root. What an earlier, cut-off run left is removed first.
    /// A file that could not be fetched is no failure: it is in `missing` and its item is copied without it.
    /// Refused in travel mode as `downgrade_plan`, and without any vault to copy (`no_vault`).
    pub fn downgrade_run(
        &self,
        storage: Arc<dyn LocalStorage>,
        password: String,
        vault_ids: Vec<String>,
        progress: Arc<dyn ProgressSink>,
    ) -> R<DowngradeReportFfi> {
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
        if vaults.is_empty() {
            return Err(PassFfiError::msg("no_vault"));
        }
        block_on(refuse_travelling(&g.auth, up::TRAVEL_MODE_ON)).map_err(code)?;
        let account_root = g.auth.pass_root().map_err(code)?;
        let (root, file) = LocalRoot::create(&password, now_ms()).map_err(code)?;
        let store = open_new_store(&b)?;
        let copied = block_on(downgrade::run_with_missing(
            &mut g.client,
            account_root,
            &store,
            &root,
            &vaults,
            &mut |p| progress.on_progress(p.done, p.total),
        ));
        let copied = match copied {
            Ok(c) if verified(&c.report) => c,
            Ok(_) => {
                let _ = block_on(store.wipe());
                return Err(verify_failed());
            }
            Err(e) => {
                let _ = block_on(store.wipe());
                return Err(code(e));
            }
        };
        if let Err(e) = block_on(file.save(&b)) {
            let _ = block_on(store.wipe());
            return Err(e.into());
        }
        g.client = new_local_client(store, root.entry_key());
        g.local = Some(root);
        g.storage = Some(storage);
        // The old account's token and keys go now: a later "Turn on sync" must never upload into it.
        g.auth.sign_out();
        Ok(DowngradeReportFfi {
            report: report_out(&copied.report),
            missing: copied
                .missing
                .into_iter()
                .map(|m| MissingFile {
                    vault: m.vault,
                    item: m.item,
                    file: m.file,
                })
                .collect(),
        })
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
        fn folder(&self) -> Option<String> {
            None
        }
    }

    /// A fake account server over `HttpFetch`: key proof (optionally refusing `finish`), vaults and items.
    #[derive(Default)]
    struct Server {
        refuse_finish: bool,
        /// Vaults with a member besides the owner.
        shared: Mutex<Vec<String>>,
        /// PUTs of an item still answered before every later one fails.
        puts_left: Mutex<Option<usize>>,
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
                ("POST", ["v1", "devices", "link", "lookup-by-session" | "lookup-by-code"]) => {
                    json(serde_json::json!({"id": "link-1", "device_name": "New phone"}))
                }
                ("GET", ["v1", "pass", "settings"]) => {
                    json(serde_json::json!({"travel_mode": false}))
                }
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
                ("GET", ["v1", "pass", "vaults", vid, "members"]) => {
                    let role = if self.shared.lock().unwrap().iter().any(|s| s == vid) {
                        "viewer"
                    } else {
                        "owner"
                    };
                    json(serde_json::json!({"members": [{"role": role}], "invites": []}))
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
                    if let Some(n) = self.puts_left.lock().unwrap().as_mut() {
                        if *n == 0 {
                            return (503, "{}".into());
                        }
                        *n -= 1;
                    }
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

    struct Erase;
    impl EraseGuard for Erase {
        fn may_erase(&self) -> bool {
            true
        }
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
        assert_eq!(msg(s.upgrade_finalize(Arc::new(Erase))), "verify_failed");
        // A journal that exists but was never verified is refused too, and nothing is wiped.
        let j = Journal {
            target: Some(Target::Separate),
            ..Default::default()
        };
        st.write(up::JOURNAL_FILE.into(), serde_json::to_vec(&j).unwrap())
            .unwrap();
        assert!(s.upgrade_pending());
        assert_eq!(msg(s.upgrade_finalize(Arc::new(Erase))), "verify_failed");
        assert!(s.is_local() && s.is_unlocked() && local_exists(st));
    }

    #[test]
    fn upgrade_leave_ends_the_sign_in_and_keeps_the_vault_open() {
        let server = Arc::<Server>::default();
        let (s, _) = local_session(server.clone());
        s.g().auth.adopt_session("tok");
        assert!(s.is_signed_in());
        assert!(!s.upgrade_leave().unwrap(), "no upgrade to stop");
        let logouts = server
            .log
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, p)| m == "POST" && p == "/v1/auth/logout")
            .count();
        assert_eq!(logouts, 1);
        assert!(s.is_local() && s.is_unlocked() && !s.is_signed_in());
        assert!(!first_vault(&s).is_empty());
    }

    #[test]
    fn upgrade_abort_removes_the_journal() {
        let (s, st) = local_session(Arc::default());
        assert!(!s.upgrade_abort().unwrap(), "nothing to abort");
        let j = Journal {
            target: Some(Target::Separate),
            ..Default::default()
        };
        st.write(up::JOURNAL_FILE.into(), serde_json::to_vec(&j).unwrap())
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
        assert!(s.upgrade_abort().unwrap(), "a verified one too");
        assert!(!s.upgrade_pending());
        assert!(s.is_local());
    }

    /// A second session on the account: makes vault `name` there and returns its id.
    fn account_vault(server: &Arc<Server>, s: &PassSession, name: &str, role: &str) -> String {
        let id = {
            let g = s.g();
            let mut c = new_client(&g.driver, g.auth.entry_key());
            let meta = beebeeb_pass::model::VaultMeta {
                name: name.into(),
                icon: String::new(),
                color: String::new(),
            };
            let root = g.auth.pass_root().unwrap();
            block_on(c.create_new_vault(root, &meta)).unwrap().0
        };
        let id = id.to_string();
        server.vaults.lock().unwrap().get_mut(&id).unwrap()["role"] = role.into();
        id
    }

    #[test]
    fn the_plan_says_who_owns_a_vault_and_whether_others_are_in_it() {
        let server = Arc::new(Server::default());
        let (s, _) = local_session(server.clone());
        assert!(s.upgrade_prove(None).unwrap());
        let mine = account_vault(&server, &s, "Personal", "owner");
        let team = account_vault(&server, &s, "Studio team", "owner");
        let theirs = account_vault(&server, &s, "Personal", "editor");
        server.shared.lock().unwrap().push(team.clone());
        let plan = s.upgrade_plan(None).unwrap();
        let of = |id: &str| {
            let v = plan.account_vaults.iter().find(|v| v.id == id).unwrap();
            (v.role.as_str(), v.shared)
        };
        assert_eq!(of(&mine), ("owner", false));
        assert_eq!(of(&team), ("owner", true));
        assert_eq!(of(&theirs), ("editor", false));
        assert_eq!(plan.separate_names, ["Personal (iPhone)"]);
        let into = || UpgradeTargetFfi::Merge {
            into_vault_id: theirs.clone(),
        };
        let e = s.upgrade_plan(Some(into())).unwrap_err().to_string();
        assert_eq!(e, "not_your_vault");
        let run = s.upgrade_run(into(), DuplicateRuleFfi::KeepBoth, Arc::new(Sink));
        assert_eq!(run.unwrap_err().to_string(), "not_your_vault");
        assert!(server.items.lock().unwrap().is_empty());
    }

    #[test]
    fn a_stopped_merge_is_not_pending_and_copies_nothing_twice_later() {
        let server = Arc::new(Server::default());
        let (s, _) = local_session(server.clone());
        let vid = first_vault(&s);
        for i in 0..4 {
            s.save_item(vid.clone(), new_id(), item(&format!("i{i}")), 0)
                .unwrap();
        }
        assert!(s.upgrade_prove(None).unwrap());
        let into = account_vault(&server, &s, "Work", "owner");
        let target = || UpgradeTargetFfi::Merge {
            into_vault_id: into.clone(),
        };
        let run = || s.upgrade_run(target(), DuplicateRuleFfi::KeepBoth, Arc::new(Sink));
        *server.puts_left.lock().unwrap() = Some(2);
        run().unwrap_err();
        assert!(s.upgrade_pending());
        assert!(s.upgrade_abort().unwrap());
        assert!(!s.upgrade_pending(), "Not now: no Resume at the next open");
        *server.puts_left.lock().unwrap() = None;
        assert_eq!(s.upgrade_plan(None).unwrap().account_vaults[0].items, 2);
        run().unwrap();
        assert_eq!(server.items.lock().unwrap().len(), 4);
        s.upgrade_finalize(Arc::new(Erase)).unwrap();
        assert!(!s.is_local());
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
        assert!(!refuse
            .log
            .lock()
            .unwrap()
            .iter()
            .any(|(_, p)| p.contains("lookup-by")));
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
        assert!(target_in(&UpgradeTargetFfi::Merge {
            into_vault_id: "nope".into()
        })
        .is_err());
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
        let p = plan_out(
            up::UpgradePlan {
                vaults: vec![],
                already_in_account: vec![a],
                account_vaults: vec![beebeeb_pass::sync::VaultInfo {
                    id,
                    role: beebeeb_pass::api::Role::Editor,
                    revision: 2,
                    name: "Work".into(),
                    icon: String::new(),
                    color: String::new(),
                    created_at: None,
                }],
                same_root: true,
                duplicates: vec![up::Duplicate {
                    local_item: a,
                    account_item: b,
                    title: "x".into(),
                    local_modified: 7,
                    account_modified: 8,
                }],
            },
            vec!["Personal (iPhone)".into()],
        );
        assert!(p.same_root);
        assert_eq!(p.account_vaults[0].role, "editor");
        assert_eq!(p.already_in_account, [a.to_string()]);
        assert_eq!(p.separate_names, ["Personal (iPhone)"]);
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

    /// 144: AutoFill saves a login between the copy and the finalize. It is not in the account yet: the
    /// finalize puts it in before the vault goes.
    #[test]
    fn finalize_copies_a_login_saved_after_the_copy_before_it_wipes() {
        let server = Arc::new(Server::default());
        let (s, st) = local_session(server.clone());
        let vid = first_vault(&s);
        s.save_item(vid.clone(), new_id(), item("app"), 0).unwrap();
        assert!(s.upgrade_prove(None).unwrap());
        let run = s.upgrade_run(
            UpgradeTargetFfi::Separate,
            DuplicateRuleFfi::KeepBoth,
            Arc::new(Sink),
        );
        assert_eq!(run.unwrap().items_ok, 1);

        let autofill =
            PassSession::local_open_password(st.clone(), Arc::new(Host(server.clone())), PW.into())
                .unwrap();
        first_vault(&autofill);
        autofill
            .save_item(vid.clone(), new_id(), item("autofill"), 0)
            .unwrap();

        s.upgrade_finalize(Arc::new(Erase)).unwrap();
        assert!(!s.is_local() && !local_exists(st));
        // The other process still holds the old vault open: its save fails, and brings no file back.
        assert!(autofill
            .save_item(vid.clone(), new_id(), item("late"), 0)
            .is_err());
        s.list_vaults().unwrap();
        let p: serde_json::Value = serde_json::from_str(&s.pull_items(vid, 0).unwrap()).unwrap();
        assert_eq!(p["items"].as_array().unwrap().len(), 2);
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
        s.upgrade_finalize(Arc::new(Erase)).unwrap();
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
