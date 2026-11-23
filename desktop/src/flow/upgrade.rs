//! Local to account upgrade jobs: prove the account key, plan, run with a journal, verify, finalize.
use std::path::Path;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::{derive_product_key, Product};
use beebeeb_pass::error::TransportError;
use beebeeb_pass::store::LocalBackend;
use beebeeb_pass::upgrade::{
    self as up, DuplicateRule, Journal, Progress, Target, UpgradePlan, VerifyReport,
};
use zeroize::Zeroizing;

use super::*;
use crate::local::{erase_local, FsBackend};
use crate::net::block_on;

/// Prove the account key on the signed-in session before anything uploads. `None` proves the local master
/// (the local phrase is the account phrase); `Some(phrase)` the account phrase's. On success the session's
/// auth is unlocked with that master; the answer is whether it is the same root as the local one.
/// A refused proof is `WrongKey`.
pub fn prove(s: &Shared, account_phrase: Option<&str>) -> Result<bool, Fail> {
    let mut sess = lock(s);
    let local = sess.local_root().ok_or(Fail::Failed)?.master().to_bytes();
    let master = match account_phrase {
        None => MasterKey::from_bytes(*local),
        Some(p) => beebeeb_pass::auth::master_from_phrase(p).map_err(|_| Fail::BadPhrase)?,
    };
    if let Err(e) = block_on(beebeeb_pass::link::prove_key(sess.auth().driver(), &master)) {
        return Err(match e {
            PassError::Transport(TransportError::Http { status, .. })
                if status != 401 && status != 429 && status < 500 =>
            {
                Fail::WrongKey
            }
            PassError::Auth(_) => Fail::WrongKey,
            e => fail(&e),
        });
    }
    sess.unlock(&master).map_err(|_| Fail::Failed)?;
    Ok(*master.to_bytes() == *local)
}

fn local_pass_root(sess: &Session) -> Result<beebeeb_core::product_keys::ProductKey, Fail> {
    let root = sess.local_root().ok_or(Fail::Failed)?;
    derive_product_key(root.master(), Product::Pass).map_err(|_| Fail::Failed)
}

pub fn plan(s: &Shared, target: Option<&Target>) -> Result<UpgradePlan, Fail> {
    let mut sess = lock(s);
    let local_root = local_pass_root(&sess)?;
    let mut remote = sess.account_client();
    sess.with_parts(|auth, local| {
        let account_root = auth.pass_root()?;
        block_on(up::plan(
            local,
            &local_root,
            &mut remote,
            account_root,
            target,
        ))
    })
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
/// resumes), then verify. A failure leaves the local files and the local session untouched.
pub fn run(
    s: &Shared,
    dir: &Path,
    target: Target,
    rule: DuplicateRule,
    progress: &mut dyn FnMut(Progress),
) -> Result<VerifyReport, Fail> {
    let b = FsBackend::new(dir);
    let mut sess = lock(s);
    let local_root = local_pass_root(&sess)?;
    let mut remote = sess.account_client();
    let mut journal = load_journal(&b)?.unwrap_or_default();
    let report = sess
        .with_parts(|auth, local| {
            let account_root = auth.pass_root()?;
            block_on(up::run(
                local,
                &local_root,
                &mut remote,
                account_root,
                &target,
                rule,
                &mut journal,
                &mut |j| save_journal(&b, j),
                progress,
            ))?;
            let r = block_on(up::verify(local, &mut remote, &mut journal));
            save_journal(&b, &journal)?;
            r
        })
        .map_err(|e| fail(&e))?;
    let ok = report.mismatches.is_empty()
        && report.items_ok == report.items_total
        && report.attachments_ok == report.attachments_total;
    if ok && journal.verified {
        Ok(report)
    } else {
        Err(Fail::Failed)
    }
}

/// An upgrade was started and not finalized.
pub fn pending(dir: &Path) -> Option<Journal> {
    load_journal(&FsBackend::new(dir)).ok().flatten()
}

/// Only with a verified journal: the keybag is written first, then the session becomes the account session
/// and its snapshot is saved, and only then is `local/` wiped.
pub fn finalize(
    s: &Shared,
    dir: &Path,
    api: &str,
    email: &str,
    password: Zeroizing<String>,
    want_hello: bool,
) -> Result<Opened, Fail> {
    if !pending(dir).is_some_and(|j| j.verified) {
        return Err(Fail::Failed);
    }
    let mut sess = lock(s);
    let token = sess.token().ok_or(Fail::Failed)?;
    let hello = if want_hello {
        Some(hello::secret(true).map_err(Fail::Hello)?)
    } else {
        None
    };
    let bag = {
        let master = sess.auth().master_key().ok_or(Fail::Failed)?;
        Keybag::create(api, email, master, &token, &password, hello.as_deref())
            .map_err(|_| Fail::Failed)?
    };
    bag.save(dir).map_err(|_| Fail::Disk)?;
    let (vault, snap) = sess.switch_to_account().map_err(|e| fail(&e))?;
    snap.save(dir).map_err(|_| Fail::Disk)?;
    erase_local(dir);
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
    use crate::net::fake::Server;
    use crate::net::Net;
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
                Item::new(ItemType::Note, &format!("item {i}"), 1),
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
    fn same_root_separate_runs_end_to_end() {
        let r = rig(4, true);
        assert_eq!(prove(&r.shared, None), Ok(true));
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
    fn a_corrupted_server_row_refuses_finalize_and_keeps_local() {
        let r = rig(3, true);
        prove(&r.shared, None).unwrap();
        // Corrupt after the copy, before verify: run once to copy, corrupt, run again (verify only).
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
        assert!(e.is_err());
        assert!(pending(&r.dir).is_some_and(|j| !j.verified));
        let f = finalize(
            &r.shared,
            &r.dir,
            "http://localhost:3001",
            "a@b.c",
            Zeroizing::new(PW.to_string()),
            false,
        );
        assert_eq!(f.err(), Some(Fail::Failed));
        assert!(r.dir.join("local").exists());
        assert!(Keybag::load(&r.dir).is_none());
    }
}
