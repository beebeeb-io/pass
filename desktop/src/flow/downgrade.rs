//! Account to local downgrade jobs (po-24): plan, copy and verify, delete the account copies, open the local
//! vault. The account is only read until `delete_vaults`, and sign-out happens in the app after `save_root`.
use std::path::Path;

use beebeeb_pass::TransportError;
use beebeeb_pass::api::PassTransport;
use beebeeb_pass::downgrade::{self, CopiedRevision, DowngradePlan};
use beebeeb_pass::local::{LocalRoot, LocalRootFile, ROOT_FILE};
use beebeeb_pass::store::{LocalBackend, LocalTransport};
use beebeeb_pass::travel::refuse_travelling;
use beebeeb_pass::upgrade::{Progress, TRAVEL_MODE_ON, VerifyReport};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::*;
use crate::local::{FsBackend, erase_local, has_local};
use crate::net::block_on;

/// A finished, verified copy: the new root (in memory until it is saved) and what the check found.
pub struct Copied {
    pub root: LocalRoot,
    pub file: LocalRootFile,
    pub report: VerifyReport,
    #[allow(dead_code)] // read by tests; the delete goes by `revisions`
    pub vaults: Vec<Uuid>,
    /// Each copied vault's account revision at copy time; the delete goes in at exactly these.
    pub revisions: Vec<CopiedRevision>,
    /// Files the copy could not fetch: their vaults stay in the account and are not deleted.
    pub missing: Vec<String>,
}

/// Why going offline stopped.
#[derive(Debug, PartialEq)]
pub enum Finish {
    /// A vault changed in the account after the copy. Nothing was deleted; copy again.
    Changed,
    /// Nothing was deleted and the root is not on disk: the account is still the vault here.
    Fail(Fail),
    /// Vaults may be gone from the account, not all of them. The copy is saved, and is the vault from here on.
    Partly,
}

impl From<Fail> for Finish {
    fn from(f: Fail) -> Self {
        Finish::Fail(f)
    }
}

fn fail_copy(e: &PassError) -> Fail {
    match e {
        PassError::Cache(_) => Fail::Disk,
        _ => fail(e),
    }
}

/// Travel mode hides vaults from the list: they would not be copied, and nobody would know.
fn refuse_travel(sess: &Session) -> Result<(), Fail> {
    block_on(refuse_travelling(sess.auth(), TRAVEL_MODE_ON)).map_err(|e| fail(&e))
}

/// What would move: owned vaults with counts, and the shared ones that stay behind.
pub fn plan(s: &Shared) -> Result<DowngradePlan, Fail> {
    let sess = lock(s);
    refuse_travel(&sess)?;
    let root = sess.auth().pass_root().map_err(|e| fail(&e))?;
    let mut client = sess.patient_client();
    block_on(downgrade::plan(&mut client, root)).map_err(|e| fail(&e))
}

/// Copy the chosen vaults into a new local root and verify every byte. Nothing is saved as the root and the
/// account session is not touched; any failure leaves no local file behind.
pub fn run(
    s: &Shared,
    dir: &Path,
    password: Zeroizing<String>,
    vaults: &[Uuid],
    progress: &mut dyn FnMut(Progress),
) -> Result<Copied, Fail> {
    {
        let b = FsBackend::new(dir);
        let _held = block_on(b.lock()).map_err(|_| Fail::Disk)?;
        if has_local(dir) {
            // A local vault is already here; never mix the copy into it.
            return Err(Fail::Failed);
        }
        // Files without a root are strays of a crash or an unused copy; they would be wrapped under a lost root.
        erase_local(dir);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let (root, file) = LocalRoot::create(&password, now).map_err(|_| Fail::Failed)?;
    let result = (|| {
        let store = block_on(LocalTransport::open(FsBackend::new(dir))).map_err(|_| Fail::Disk)?;
        let sess = lock(s);
        refuse_travel(&sess)?;
        let account_root = sess.auth().pass_root().map_err(|e| fail(&e))?;
        // This client waits when the server asks it to slow down, and a lock can stop it.
        let mut client = sess.patient_client();
        block_on(downgrade::run_with_missing(
            &mut client,
            account_root,
            &store,
            &root,
            vaults,
            progress,
        ))
        .map_err(|e| fail_copy(&e))
    })();
    match result {
        Ok(cr)
            if cr.report.mismatches.is_empty()
                && cr.report.items_ok == cr.report.items_total
                && cr.report.attachments_ok == cr.report.attachments_total =>
        {
            Ok(Copied {
                root,
                file,
                report: cr.report,
                vaults: vaults.to_vec(),
                revisions: cr.revisions,
                missing: cr.missing.into_iter().map(|m| m.file).collect(),
            })
        }
        Ok(_) => {
            discard(dir);
            Err(Fail::Failed)
        }
        Err(f) => {
            discard(dir);
            Err(f)
        }
    }
}

/// Throw away a verified copy that was not used.
pub fn discard(dir: &Path) {
    if !has_local(dir) {
        erase_local(dir);
    }
}

/// Go offline: the root is saved first (deleting first and failing to save would lose the only key to the copy), then
/// the account vaults go if chosen. When that stops before anything was deleted, the root goes again: with both an
/// account and a local vault here, what is added to the account after a cancel would be hidden at the next start.
pub fn finish(
    s: &Shared,
    dir: &Path,
    file: &LocalRootFile,
    delete: Option<&[CopiedRevision]>,
) -> Result<(), Finish> {
    save_root(dir, file)?;
    let Some(revs) = delete else {
        return Ok(());
    };
    match delete_vaults(s, revs) {
        Ok(()) => Ok(()),
        Err(e) if e != Finish::Partly && unsave_root(dir, file) => Err(e),
        Err(_) => Err(Finish::Partly),
    }
}

/// Take back `save_root`; the copied files stay for another try. False when the root is still there.
fn unsave_root(dir: &Path, file: &LocalRootFile) -> bool {
    let b = FsBackend::new(dir);
    let _held = block_on(b.lock());
    if super::local::load_file(dir).is_some_and(|f| f.store_id == file.store_id) {
        let _ = block_on(b.remove(ROOT_FILE));
    }
    !has_local(dir)
}

/// Delete the chosen vaults from the account (still signed in), each at the revision that was copied. A vault
/// already gone is not an error. If a vault changed since the copy nothing is deleted: that change was never copied.
/// Any other error than `Partly` means that nothing was deleted.
fn delete_vaults(s: &Shared, revs: &[CopiedRevision]) -> Result<(), Finish> {
    let sess = lock(s);
    let root = sess.auth().pass_root().map_err(|e| fail(&e))?;
    let mut client = sess.account_client();
    block_on(client.list_vaults(root)).map_err(|e| fail(&e))?;
    let rows = client.vault_rows().to_vec();
    let present: Vec<&CopiedRevision> = revs
        .iter()
        .filter(|c| rows.iter().any(|r| r.id == c.id))
        .collect();
    let mut changed = false;
    for c in &present {
        let row = rows.iter().find(|r| r.id == c.id);
        let items =
            block_on(client.transport().list_items(&c.id, 0)).map_err(|e| fail(&e.into()))?;
        changed |= row.is_some_and(|r| r.revision != c.vault) || items.revision != c.items;
    }
    if changed {
        if present.len() == revs.len() {
            return Err(Finish::Changed);
        }
        // The copy may be the only one left of a vault that is gone from the account: it stays.
        return Err(Fail::Failed.into());
    }
    let mut deleted = false;
    for c in present {
        if let Err(e) = block_on(client.delete_vault(&c.id, c.vault)) {
            // Only a plain no from the server says that this vault is still there.
            let refused = matches!(
                e,
                PassError::Transport(
                    TransportError::Conflict { .. }
                        | TransportError::Http {
                            status: 400..=499,
                            ..
                        }
                )
            );
            return Err(match e {
                _ if deleted || !refused => Finish::Partly,
                PassError::Transport(TransportError::Conflict { .. }) => Finish::Changed,
                e => Finish::Fail(fail_write(&e)),
            });
        }
        deleted = true;
    }
    Ok(())
}

/// Save the root file: from here on the copy is the offline vault. Never over another vault.
pub fn save_root(dir: &Path, file: &LocalRootFile) -> Result<(), Fail> {
    super::local::save_new_root(dir, file, false).map_err(|e| match e {
        super::local::NoRoot::Exists => Fail::Failed,
        super::local::NoRoot::Disk => Fail::Disk,
    })
}

/// After the app's sign-out: wait until the session worker has ended the account session (it would drop the
/// local root otherwise), then open the local vault.
pub fn reopen(s: &Shared, dir: &Path, root: LocalRoot) -> Result<Opened, Fail> {
    for _ in 0..1000 {
        if !lock(s).auth().is_signed_in() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let store = block_on(LocalTransport::open(FsBackend::new(dir))).map_err(|_| Fail::Disk)?;
    let vault = lock(s).open_local(root, store).map_err(|_| Fail::Failed)?;
    Ok(Opened {
        vault,
        keybag: None,
        note: None,
    })
}
