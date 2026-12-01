//! Account to local downgrade jobs (po-24): plan, copy and verify, delete the account copies, open the local
//! vault. The account is only read until `delete_vaults`, and sign-out happens in the app after `save_root`.
use std::path::Path;

use beebeeb_pass::TransportError;
use beebeeb_pass::api::PassTransport;
use beebeeb_pass::downgrade::{self, CopiedRevision, DowngradePlan};
use beebeeb_pass::local::{LocalRoot, LocalRootFile};
use beebeeb_pass::store::LocalTransport;
use beebeeb_pass::upgrade::{Progress, VerifyReport};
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
}

/// Why going offline stopped.
#[derive(Debug, PartialEq)]
pub enum Finish {
    /// A vault changed in the account after the copy. Nothing was deleted; copy again.
    Changed,
    Fail(Fail),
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

/// What would move: owned vaults with counts, and the shared ones that stay behind.
pub fn plan(s: &Shared) -> Result<DowngradePlan, Fail> {
    let sess = lock(s);
    let root = sess.auth().pass_root().map_err(|e| fail(&e))?;
    let mut client = sess.account_client();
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
    if has_local(dir) {
        // A local vault is already here; never mix the copy into it.
        return Err(Fail::Failed);
    }
    // Files without a root are strays of a crash or an unused copy; they would be wrapped under a lost root.
    erase_local(dir);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let (root, file) = LocalRoot::create(&password, now).map_err(|_| Fail::Failed)?;
    let result = (|| {
        let store = block_on(LocalTransport::open(FsBackend::new(dir))).map_err(|_| Fail::Disk)?;
        let sess = lock(s);
        let account_root = sess.auth().pass_root().map_err(|e| fail(&e))?;
        let mut client = sess.account_client();
        block_on(downgrade::run_with_revisions(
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
        Ok((report, revisions))
            if report.mismatches.is_empty()
                && report.items_ok == report.items_total
                && report.attachments_ok == report.attachments_total =>
        {
            Ok(Copied {
                root,
                file,
                report,
                vaults: vaults.to_vec(),
                revisions,
            })
        }
        Ok(_) => {
            erase_local(dir);
            Err(Fail::Failed)
        }
        Err(f) => {
            erase_local(dir);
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

/// Go offline: the root is saved first (a saved root beside an intact account is harmless; deleting first and
/// failing to save would lose the only key to the copy), then the account vaults go if chosen.
pub fn finish(
    s: &Shared,
    dir: &Path,
    file: &LocalRootFile,
    delete: Option<&[CopiedRevision]>,
) -> Result<(), Finish> {
    save_root(dir, file)?;
    if let Some(revs) = delete {
        delete_vaults(s, dir, revs)?;
    }
    Ok(())
}

/// Delete the chosen vaults from the account (still signed in), each at the revision that was copied. A vault
/// already gone is not an error, so a retry after a half-done delete finishes the rest. If a vault changed since
/// the copy nothing is deleted: that change was never copied.
fn delete_vaults(s: &Shared, dir: &Path, revs: &[CopiedRevision]) -> Result<(), Finish> {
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
            // Nothing deleted yet: undo the saved root so the next copy starts clean.
            erase_local(dir);
            return Err(Finish::Changed);
        }
        return Err(Fail::Failed.into());
    }
    for c in present {
        block_on(client.delete_vault(&c.id, c.vault)).map_err(|e| match e {
            PassError::Transport(TransportError::Conflict { .. }) => Finish::Changed,
            e => Finish::Fail(fail_write(&e)),
        })?;
    }
    Ok(())
}

/// Save the root file: from here on the copy is the offline vault.
pub fn save_root(dir: &Path, file: &LocalRootFile) -> Result<(), Fail> {
    block_on(file.save(&FsBackend::new(dir))).map_err(|_| Fail::Disk)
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
