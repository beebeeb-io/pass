//! Local to account upgrade jobs: prove the account key, plan, run with a journal, verify, finalize.
use std::path::Path;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::ProductKey;
use beebeeb_pass::api::{PassTransport, Role};
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::store::{LocalBackend, STORE_FILE};
use beebeeb_pass::upgrade::{
    self as up, DuplicateRule, Journal, Progress, Target, UpgradePlan, VerifyReport,
};
use zeroize::Zeroizing;

use super::*;
use crate::local::{FsBackend, erase_local};
use crate::net::block_on;
use crate::session::Client;

/// Prove the account key on the signed-in session before anything uploads. `None` proves the local master
/// (the vault and the account have the same 12 words); `Some(words)` the account's own. On success the session's
/// auth is unlocked with that master. Whether it is the same root as the local one is core's answer in
/// `plan` (`same_root`). A refused proof is `WrongKey`.
pub fn prove(s: &Shared, account_phrase: Option<&str>) -> Result<(), Fail> {
    let mut sess = lock(s);
    let master = match account_phrase {
        None => {
            let local = sess.local_root().ok_or(Fail::Failed)?.master().to_bytes();
            MasterKey::from_bytes(*local)
        }
        Some(p) => beebeeb_pass::auth::master_from_phrase(p).map_err(|_| Fail::BadPhrase)?,
    };
    if let Err(e) = block_on(beebeeb_pass::link::prove_key(sess.auth().driver(), &master)) {
        // `prove_key` answers a refused proof as `Auth("wrong_key")`; a 401 on the start is the session.
        return Err(match e {
            PassError::Auth(c) if c == "wrong_key" => Fail::WrongKey,
            e => fail(&e),
        });
    }
    sess.unlock(&master).map_err(|_| Fail::Failed)
}

/// End only the account sign-in (keys dropped, session revoked); the local vault and its client stay usable.
pub fn end_account(s: &Shared) {
    let ended = lock(s).end_account();
    ended.tell();
}

/// "Start over": delete the journal and the saved address. What was copied stays in the account, where the next
/// run finds it; the local files are not touched.
pub fn start_over(dir: &Path) -> Result<(), Fail> {
    let r = block_on(up::abort(&FsBackend::new(dir)))
        .map(|_| ())
        .map_err(|_| Fail::Failed);
    forget_email(dir);
    r
}

/// The address "Turn on sync" remembers for "Finish turning on sync", under `local/`, so a local wipe removes it.
const EMAIL_FILE: &str = "upgrade-email";

fn email_path(dir: &Path) -> std::path::PathBuf {
    dir.join(crate::local::LOCAL_DIR).join(EMAIL_FILE)
}

/// Remember the address of the account being signed in to, without the password or anything else.
pub fn save_email(dir: &Path, email: &str) -> Result<(), Fail> {
    crate::keybag::write_atomic(&email_path(dir), email.as_bytes()).map_err(|_| Fail::Disk)
}

/// The saved address; absent or unreadable gives None, and the field stays empty.
pub fn read_email(dir: &Path) -> Option<String> {
    let s = std::fs::read_to_string(email_path(dir)).ok()?;
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Forget the saved address.
pub fn forget_email(dir: &Path) {
    let _ = crate::keybag::wipe_remove(&email_path(dir));
}

/// True when the account vault has no item of the person's: a deleted row and the Beebeeb Pass entry do not count.
pub fn account_vault_empty(s: &Shared, vault: Uuid) -> Result<bool, Fail> {
    let sess = lock(s);
    let root = sess.auth().pass_root().map_err(|e| fail(&e))?;
    let mut remote = sess.account_client();
    block_on(remote.list_vaults(root)).map_err(|e| fail(&e))?;
    let (_, rows) = block_on(remote.fetch_live(&vault, 0)).map_err(|e| fail(&e))?;
    let own = |i: &Item| !i.is_key_entry();
    Ok(!rows
        .iter()
        .any(|r| !r.deleted && r.item.as_ref().is_none_or(own)))
}

/// The account's own vaults that someone else is in, or invited to.
pub fn shared_vaults(s: &Shared, plan: &UpgradePlan) -> Result<Vec<Uuid>, Fail> {
    lock(s)
        .with_parts(|auth, _| {
            let mut out = Vec::new();
            for v in plan.account_vaults.iter().filter(|v| v.role == Role::Owner) {
                if block_on(beebeeb_pass::share::has_others(auth, &v.id))? {
                    out.push(v.id);
                }
            }
            Ok(out)
        })
        .map_err(|e: PassError| fail(&e))
}

/// The Beebeeb Pass entries of the local vaults, as (vault, id). They are copied and checked like any item but are none of
/// the person's, so the numbers on the screens leave them out. Only those depend on it: what can't be read is not in it.
fn key_entries(local: &mut Client, root: &ProductKey) -> Vec<(Uuid, Uuid)> {
    let mut out = Vec::new();
    for v in block_on(local.list_vaults(root)).unwrap_or_default() {
        if block_on(local.pull(&v.id)).is_err() {
            continue;
        }
        let rows = local.cache().list_items(&v.id).unwrap_or_default();
        let own = rows.iter().filter(|(_, c)| c.item.is_key_entry());
        out.extend(own.map(|(id, _)| (v.id, *id)));
    }
    out
}

/// The plan for the screens: without the Beebeeb Pass entry in its numbers.
pub fn plan(s: &Shared, target: Option<&Target>) -> Result<UpgradePlan, Fail> {
    let mut sess = lock(s);
    let mut remote = sess.patient_client();
    sess.with_upgrade_parts(|local_root, auth, local| {
        let account_root = auth.pass_root()?;
        let mut plan = block_on(up::plan(
            local,
            local_root.pass_root(),
            &mut remote,
            account_root,
            target,
        ))?;
        for (vault, id) in key_entries(local, local_root.pass_root()) {
            let past = block_on(local.transport().item_history(&vault, &id));
            let past = past.map_or(0, |h| h.revisions.len());
            if let Some(v) = plan.vaults.iter_mut().find(|v| v.id == vault) {
                v.items = v.items.saturating_sub(1);
                v.history_dropped = v.history_dropped.saturating_sub(past);
            }
        }
        Ok(plan)
    })
    .ok_or(Fail::Failed)?
    .map_err(|e| fail(&e))
}

fn load_journal(b: &FsBackend) -> Result<Option<Journal>, Fail> {
    match block_on(b.read(up::JOURNAL_FILE)).map_err(|_| Fail::Disk)? {
        None => Ok(None),
        Some(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| Fail::Failed),
    }
}

fn save_journal(b: &FsBackend, j: &Journal) -> Result<(), PassError> {
    let bytes = serde_json::to_vec(j).map_err(|e| PassError::Format(e.to_string()))?;
    block_on(b.write(up::JOURNAL_FILE, &bytes))
}

/// Copy the local vaults into the account, journalled in `local/upgrade.json` (every step saved, so a stop
/// resumes), then verify: the report names what is not in the account. A failure leaves the local files and the local session untouched.
/// The report's numbers leave out the Beebeeb Pass entry; one that is not proven is still in `mismatches`.
pub fn run(
    s: &Shared,
    dir: &Path,
    target: Target,
    rule: DuplicateRule,
    progress: &mut dyn FnMut(Progress),
) -> Result<VerifyReport, Fail> {
    let b = FsBackend::new(dir);
    let mut sess = lock(s);
    let mut remote = sess.patient_client();
    let mut journal = load_journal(&b)?.unwrap_or_default();
    sess.with_upgrade_parts(|local_root, auth, local| {
        let account_root = auth.pass_root()?;
        block_on(up::run_guarded(
            auth,
            local,
            local_root.pass_root(),
            &mut remote,
            account_root,
            &target,
            rule,
            &mut journal,
            &mut |j| save_journal(&b, j),
            progress,
        ))?;
        let r = block_on(up::verify(
            local,
            local_root.pass_root(),
            &mut remote,
            account_root,
            &mut journal,
        ));
        save_journal(&b, &journal)?;
        let mut r = r?;
        for (_, id) in key_entries(local, local_root.pass_root()) {
            r.items_total = r.items_total.saturating_sub(1);
            if !r.mismatches.contains(&id) {
                r.items_ok = r.items_ok.saturating_sub(1);
            }
        }
        Ok(r)
    })
    .ok_or(Fail::Failed)?
    .map_err(|e| fail(&e))
}

/// An upgrade was started and not finalized.
pub fn pending(dir: &Path) -> Option<Journal> {
    load_journal(&FsBackend::new(dir))
        .ok()
        .flatten()
        .filter(|j| !j.is_idle())
}

/// For the work that must stay off the vault while an upgrade is half done (emptying the trash): also true when the
/// journal is there but cannot be read, which [`pending`] calls none.
pub fn underway(dir: &Path) -> bool {
    match load_journal(&FsBackend::new(dir)) {
        Ok(j) => j.is_some_and(|j| !j.is_idle()),
        Err(_) => true,
    }
}

/// Only after a run that verified, and only when [`up::verify`] proves once more that the account has everything: the
/// keybag is written first, then the session becomes the account session and its snapshot is saved, and only then is
/// `local/` wiped.
pub fn finalize(
    s: &Shared,
    dir: &Path,
    api: &str,
    email: &str,
    password: Zeroizing<String>,
    want_hello: bool,
) -> Result<Opened, Fail> {
    finalize_with(s, dir, api, email, password, want_hello, &mut || {
        hello::secret(true).ok()
    })
}

/// `finalize` with the Hello prompt injected (tests never reach a real platform prompt).
fn finalize_with(
    s: &Shared,
    dir: &Path,
    api: &str,
    email: &str,
    password: Zeroizing<String>,
    want_hello: bool,
    ask_hello: &mut dyn FnMut() -> Option<Zeroizing<[u8; 32]>>,
) -> Result<Opened, Fail> {
    let b = FsBackend::new(dir);
    let mut journal = pending(dir).filter(|j| j.verified).ok_or(Fail::Failed)?;
    let mut sess = lock(s);
    // Taken before the check reads the store: another mark later on means that something was written after it.
    let checked = block_on(b.stamp(STORE_FILE));
    // Proven again, from the server: the browser extension may have saved something after the copy, or the account may
    // have changed. Nothing is saved here in between from now on, since the session stays locked.
    let mut remote = sess.patient_client();
    sess.with_upgrade_parts(|root, auth, local| {
        let (root, account_root) = (root.pass_root(), auth.pass_root()?);
        let r = block_on(up::verify(
            local,
            root,
            &mut remote,
            account_root,
            &mut journal,
        ));
        save_journal(&b, &journal)?;
        r
    })
    .ok_or(Fail::Failed)?
    .map_err(|e| fail(&e))?;
    if !journal.verified {
        return Err(Fail::Failed);
    }
    let token = sess.token().ok_or(Fail::Failed)?;
    let mut bag = {
        let master = sess.auth().master_key().ok_or(Fail::Failed)?;
        Keybag::create(api, email, master, &token, &password, None).map_err(|_| Fail::Failed)?
    };
    // A second Pass on this computer has its own session. From here until the local files are gone it cannot write to
    // this vault, and what it wrote since the check above was never copied: then nothing is switched or erased.
    let _held = block_on(b.lock()).map_err(|_| Fail::Disk)?;
    if block_on(b.stamp(STORE_FILE)) != checked {
        journal.verified = false;
        let _ = save_journal(&b, &journal);
        return Err(Fail::Failed);
    }
    let had_bag = Keybag::load(dir).is_some();
    bag.save(dir).map_err(|_| Fail::Disk)?;
    let local = sess.vaults().first().map(|v| v.0);
    // The account client is built and loaded first; the local session is replaced only when that worked.
    let (mut vault, snap) = match sess.switch_to_account() {
        Ok(v) => v,
        Err(e) => {
            if !had_bag {
                Keybag::erase(dir);
            }
            return Err(fail(&e));
        }
    };
    // The switch shows the account's first vault; the one that was just uploaded opens instead. Not found: the first
    // one stays, since nothing may stop here any more.
    if let (Some(local), Some(target), Ok(root)) = (local, &journal.target, sess.root()) {
        let copied = up::copied_to(target, root, &local)
            .iter()
            .filter_map(|id| sess.view_vault(id).ok())
            .find(|v| !v.received);
        vault = copied.unwrap_or(vault);
    }
    // The account has everything and its session is the open one: a full disk must not stop here. The offline copy is
    // written again at the next sync.
    let saved = snap.save(dir).is_ok();
    erase_local(dir);
    crate::session::forget_trash_watch(dir);
    if !saved {
        // The local files are gone, so there may be room now.
        Snapshot::erase(dir);
        let _ = snap.save(dir);
    }
    // Hello is asked last (its own prompt), when nothing after it can fail: a new secret takes the place of the one the
    // offline vault opens with. A cancelled or failed prompt means no Hello, never a stuck upgrade.
    if want_hello
        && let Some(secret) = ask_hello()
        && let Some(master) = sess.auth().master_key()
        && bag.add_hello(master, &secret).is_ok()
    {
        let _ = bag.save(dir);
    }
    Ok(Opened {
        vault,
        keybag: Some(bag),
        note: None,
    })
}

#[cfg(test)]
mod tests {
    use beebeeb_pass::local::LocalRoot;
    use beebeeb_pass::model::{Item, ItemType};
    use beebeeb_pass::store::LocalTransport;

    use super::*;
    use crate::net::Net;
    use crate::net::fake::Server;
    use std::sync::{Arc, Mutex};

    const PW: &str = "correct horse battery staple 91!";

    struct Rig {
        dir: std::path::PathBuf,
        server: Server,
        shared: Shared,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A signed-in session in local mode with `n` items; the server accepts proofs of the local master.
    fn rig(n: usize, seed_local: bool) -> Rig {
        let dir = std::env::temp_dir().join(format!("bbpass-up-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let server = Server::default();
        let (root, file) = LocalRoot::create(PW, 0).unwrap();
        block_on(file.save(&FsBackend::new(&dir))).unwrap();
        if seed_local {
            server.seed_proof(root.master());
        }
        let store = block_on(LocalTransport::open(FsBackend::new(&dir))).unwrap();
        let mut sess = Session::new(Net::new(server.clone()));
        sess.adopt_session("tok");
        let v = sess.open_local(root, store).unwrap();
        for i in 0..n {
            sess.put(
                &v.vault_id,
                Uuid::new_v4(),
                Item::new(ItemType::Note, format!("item {i}"), 1),
            )
            .unwrap();
        }
        Rig {
            dir,
            server,
            shared: Arc::new(Mutex::new(sess)),
        }
    }

    fn titles(v: &OpenVault) -> usize {
        v.items.len()
    }

    #[test]
    fn a_wrong_phrase_is_refused_and_nothing_uploads() {
        let r = rig(3, true);
        let (phrase, _) = beebeeb_core::recovery::generate_recovery_phrase().unwrap();
        assert_eq!(prove(&r.shared, Some(&phrase)), Err(Fail::WrongKey));
        assert_eq!(r.server.puts(), 0);
        assert_eq!(r.server.item_rows(), 0);
        assert!(pending(&r.dir).is_none());
    }

    #[test]
    fn a_session_that_ended_is_not_a_wrong_phrase() {
        let r = rig(1, true);
        r.server
            .session_gone
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(prove(&r.shared, None), Err(Fail::Expired));
    }

    /// The account's attachments, opened.
    fn files_in_account(r: &Rig) -> Vec<Vec<u8>> {
        let mut sess = lock(&r.shared);
        let mut remote = sess.account_client();
        let ids = sess
            .with_parts(|auth, _| block_on(remote.list_vaults(auth.pass_root().unwrap())).unwrap());
        let mut out = Vec::new();
        for v in ids {
            for row in block_on(remote.fetch_since(&v.id, 0)).unwrap().1 {
                for a in row.item.iter().flat_map(|i| i.attachments.clone()) {
                    out.push(
                        block_on(beebeeb_pass::attach::download(
                            &mut remote,
                            &v.id,
                            &row.id,
                            &a.id,
                        ))
                        .unwrap(),
                    );
                }
            }
        }
        out
    }

    fn blob(n: usize, salt: u8) -> Vec<u8> {
        (0..n)
            .map(|i| (i as u8).wrapping_mul(31).wrapping_add(salt))
            .collect()
    }

    fn upgrade_with_attachments(merge: bool) {
        let r = rig(0, true);
        let vault = {
            let sess = lock(&r.shared);
            sess.vaults()[0].0
        };
        let item = Uuid::new_v4();
        let mut want: Vec<Vec<u8>> = Vec::new();
        {
            let mut sess = lock(&r.shared);
            sess.put(&vault, item, Item::new(ItemType::Note, "with files", 1))
                .unwrap();
            for (n, salt) in [(1024usize, 1u8), (300 * 1024, 2)] {
                block_on(beebeeb_pass::attach::upload(
                    &mut sess.sync,
                    &vault,
                    &item,
                    "f.bin",
                    "application/octet-stream",
                    &blob(n, salt),
                    &mut |_, _| {},
                ))
                .unwrap();
                want.push(blob(n, salt));
            }
        }
        assert_eq!(prove(&r.shared, None), Ok(()));
        let target = if merge {
            let mut sess = lock(&r.shared);
            let mut remote = sess.account_client();
            let (into, _) = sess.with_parts(|auth, _| {
                block_on(remote.create_new_vault(
                    auth.pass_root().unwrap(),
                    &beebeeb_pass::model::VaultMeta {
                        name: "Account".into(),
                        icon: String::new(),
                        color: String::new(),
                    },
                ))
                .unwrap()
            });
            Target::Merge { into }
        } else {
            Target::Separate
        };
        let p = plan(&r.shared, Some(&target)).unwrap();
        assert_eq!(p.vaults[0].attachments, 2);
        let rep = run(
            &r.shared,
            &r.dir,
            target,
            DuplicateRule::KeepBoth,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!((rep.attachments_ok, rep.attachments_total), (2, 2));
        assert_eq!((rep.items_ok, rep.items_total), (1, 1));
        let mut got = files_in_account(&r);
        want.sort();
        got.sort();
        assert_eq!(got, want, "every file opens in the account");
    }

    #[test]
    fn two_attachments_upgrade_separate_with_files_intact() {
        upgrade_with_attachments(false);
    }

    #[test]
    fn two_attachments_upgrade_merge_with_files_intact() {
        upgrade_with_attachments(true);
    }

    #[test]
    fn account_vault_empty_counts_live_items_only() {
        let r = rig(2, true);
        prove(&r.shared, None).unwrap();
        let target = Target::Separate;
        run(
            &r.shared,
            &r.dir,
            target,
            DuplicateRule::KeepBoth,
            &mut |_| {},
        )
        .unwrap();
        let v = lock(&r.shared).account_client();
        let rows = block_on(v.transport().list_vaults()).unwrap().vaults;
        assert_eq!(account_vault_empty(&r.shared, rows[0].id), Ok(false));
        let mut sess = lock(&r.shared);
        let mut remote = sess.account_client();
        let (empty, _) = sess.with_parts(|auth, _| {
            block_on(remote.create_new_vault(
                auth.pass_root().unwrap(),
                &beebeeb_pass::model::VaultMeta {
                    name: "Empty".into(),
                    icon: String::new(),
                    color: String::new(),
                },
            ))
            .unwrap()
        });
        drop(sess);
        assert_eq!(account_vault_empty(&r.shared, empty), Ok(true));
    }

    #[test]
    fn the_account_phrase_of_another_root_proves_and_plans_with_same_root_false() {
        let r = rig(2, false);
        let (phrase, _) = beebeeb_core::recovery::generate_recovery_phrase().unwrap();
        let master = beebeeb_pass::auth::master_from_phrase(&phrase).unwrap();
        r.server.seed_proof(&master);
        assert_eq!(prove(&r.shared, Some(&phrase)), Ok(()));
        let p = plan(&r.shared, Some(&Target::Separate)).unwrap();
        assert!(!p.same_root);
    }

    #[test]
    fn same_root_separate_runs_end_to_end() {
        let r = rig(4, true);
        assert_eq!(prove(&r.shared, None), Ok(()));
        let p = plan(&r.shared, Some(&Target::Separate)).unwrap();
        assert!(p.same_root);
        let mut last = 0;
        let rep = run(
            &r.shared,
            &r.dir,
            Target::Separate,
            DuplicateRule::KeepBoth,
            &mut |p| last = p.done,
        )
        .unwrap();
        assert_eq!((rep.items_ok, rep.items_total), (4, 4));
        assert!(last > 0);
        assert!(pending(&r.dir).is_some_and(|j| j.verified));
        let opened = finalize(
            &r.shared,
            &r.dir,
            "http://localhost:3001",
            "a@b.c",
            Zeroizing::new(PW.to_string()),
            false,
        )
        .unwrap();
        assert!(opened.keybag.is_some());
        assert!(Keybag::load(&r.dir).is_some());
        assert!(!r.dir.join("local").exists());
        assert!(!lock(&r.shared).is_local());
        assert_eq!(titles(&opened.vault), 4);
        assert_eq!(r.server.item_rows(), 4);
    }

    /// An older vault "Account" in the account, made before anything is uploaded.
    fn older_vault(r: &Rig) -> Uuid {
        let mut sess = lock(&r.shared);
        let mut remote = sess.account_client();
        let (id, _) = sess.with_parts(|auth, _| {
            block_on(remote.create_new_vault(
                auth.pass_root().unwrap(),
                &beebeeb_pass::model::VaultMeta {
                    name: "Account".into(),
                    icon: String::new(),
                    color: String::new(),
                },
            ))
            .unwrap()
        });
        id
    }

    fn run_and_finalize(r: &Rig, target: Target) -> Opened {
        run(
            &r.shared,
            &r.dir,
            target,
            DuplicateRule::KeepBoth,
            &mut |_| {},
        )
        .unwrap();
        finalize(
            &r.shared,
            &r.dir,
            "http://localhost:3001",
            "a@b.c",
            Zeroizing::new(PW.to_string()),
            false,
        )
        .unwrap()
    }

    #[test]
    fn the_uploaded_vault_opens_and_not_an_older_one() {
        let r = rig(3, true);
        assert_eq!(prove(&r.shared, None), Ok(()));
        let older = older_vault(&r);
        let opened = run_and_finalize(&r, Target::Separate);
        assert_ne!(opened.vault.vault_id, older);
        assert_eq!(opened.vault.items.len(), 3);

        let r = rig(3, true);
        assert_eq!(prove(&r.shared, None), Ok(()));
        let into = older_vault(&r);
        let opened = run_and_finalize(&r, Target::Merge { into });
        assert_eq!(opened.vault.vault_id, into);
    }

    #[test]
    fn a_stop_after_five_puts_resumes_without_duplicates() {
        let r = rig(8, true);
        prove(&r.shared, None).unwrap();
        r.server.offline_after_puts(5);
        let e = run(
            &r.shared,
            &r.dir,
            Target::Separate,
            DuplicateRule::KeepBoth,
            &mut |_| {},
        );
        assert_eq!(e.err(), Some(Fail::NoNetwork));
        assert_eq!(r.server.puts(), 5);
        assert!(pending(&r.dir).is_some_and(|j| !j.verified));
        assert!(lock(&r.shared).is_local(), "the local session stays usable");
        r.server
            .offline
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let rep = run(
            &r.shared,
            &r.dir,
            Target::Separate,
            DuplicateRule::KeepBoth,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!((rep.items_ok, rep.items_total), (8, 8));
        assert_eq!(r.server.item_rows(), 8);
    }

    #[test]
    fn a_corrupted_server_row_is_put_in_again() {
        let r = rig(3, true);
        prove(&r.shared, None).unwrap();
        run(
            &r.shared,
            &r.dir,
            Target::Separate,
            DuplicateRule::KeepBoth,
            &mut |_| {},
        )
        .unwrap();
        r.server.corrupt_one_item();
        let e = run(
            &r.shared,
            &r.dir,
            Target::Separate,
            DuplicateRule::KeepBoth,
            &mut |_| {},
        );
        assert!(e.is_ok());
        assert!(pending(&r.dir).is_some_and(|j| j.verified));
        assert_eq!(r.server.item_rows(), 4, "the broken row stays");
        assert!(r.dir.join("local").exists());
    }

    #[test]
    fn ending_the_account_leaves_the_local_vault_working() {
        let r = rig(2, true);
        prove(&r.shared, None).unwrap();
        end_account(&r.shared);
        let mut sess = lock(&r.shared);
        assert!(sess.is_local(), "po-91 #3: the local client survives");
        let v = sess.vaults()[0].0;
        sess.put(&v, Uuid::new_v4(), Item::new(ItemType::Note, "after", 1))
            .unwrap();
    }

    #[test]
    fn start_over_removes_the_journal() {
        let r = rig(6, true);
        prove(&r.shared, None).unwrap();
        r.server.offline_after_puts(3);
        assert!(
            run(
                &r.shared,
                &r.dir,
                Target::Separate,
                DuplicateRule::KeepBoth,
                &mut |_| {}
            )
            .is_err()
        );
        assert!(pending(&r.dir).is_some());
        r.server
            .offline
            .store(false, std::sync::atomic::Ordering::SeqCst);
        start_over(&r.dir).unwrap();
        assert!(pending(&r.dir).is_none(), "po-91 #4: the journal is gone");
        // A fresh run with another choice now starts clean.
        run(
            &r.shared,
            &r.dir,
            Target::Separate,
            DuplicateRule::KeepBoth,
            &mut |_| {},
        )
        .unwrap();
        assert!(pending(&r.dir).is_some_and(|j| j.verified));
        start_over(&r.dir).unwrap();
        assert!(pending(&r.dir).is_none(), "a verified one goes too");
        assert!(r.dir.join("local").exists());
    }

    fn verified(r: &Rig) {
        prove(&r.shared, None).unwrap();
        run(
            &r.shared,
            &r.dir,
            Target::Separate,
            DuplicateRule::KeepBoth,
            &mut |_| {},
        )
        .unwrap();
    }

    #[test]
    fn a_failed_account_load_keeps_the_local_vault_and_writes_no_keybag() {
        let r = rig(3, true);
        verified(&r);
        r.server
            .offline
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let f = finalize(
            &r.shared,
            &r.dir,
            "http://localhost:3001",
            "a@b.c",
            Zeroizing::new(PW.to_string()),
            false,
        );
        assert_eq!(f.err(), Some(Fail::NoNetwork));
        assert!(
            lock(&r.shared).is_local(),
            "po-91 #5: still the local session"
        );
        assert!(Keybag::load(&r.dir).is_none());
        assert!(r.dir.join("local").exists());
        let mut sess = lock(&r.shared);
        let v = sess.vaults()[0].0;
        sess.put(
            &v,
            Uuid::new_v4(),
            Item::new(ItemType::Note, "still saves", 1),
        )
        .unwrap();
    }

    #[test]
    fn a_hello_that_cannot_be_given_still_finishes_without_hello() {
        let r = rig(2, true);
        verified(&r);
        let mut asked = 0;
        let o = finalize_with(
            &r.shared,
            &r.dir,
            "http://localhost:3001",
            "a@b.c",
            Zeroizing::new(PW.to_string()),
            true,
            &mut || {
                asked += 1;
                None // the person cancelled the prompt
            },
        )
        .unwrap();
        assert_eq!(asked, 1, "Hello is asked once");
        assert!(o.keybag.is_some_and(|k| !k.has_hello()));
        assert!(!lock(&r.shared).is_local());
    }
}
