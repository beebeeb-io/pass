//! Account to local downgrade jobs (po-24): plan, copy and verify, delete the account copies, open the local
//! vault. The account is only read until `delete_vaults`, and sign-out happens in the app after `save_root`.
use std::path::Path;

use beebeeb_pass::downgrade::{self, DowngradePlan};
use beebeeb_pass::local::{LocalRoot, LocalRootFile};
use beebeeb_pass::store::LocalTransport;
use beebeeb_pass::upgrade::{Progress, VerifyReport};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::*;
use crate::local::{erase_local, has_local, FsBackend};
use crate::net::block_on;

/// A finished, verified copy: the new root (in memory until it is saved) and what the check found.
pub struct Copied {
    pub root: LocalRoot,
    pub file: LocalRootFile,
    pub report: VerifyReport,
    pub vaults: Vec<Uuid>,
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
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let (root, file) = LocalRoot::create(&password, now).map_err(|_| Fail::Failed)?;
    let result = (|| {
        let store = block_on(LocalTransport::open(FsBackend::new(dir))).map_err(|_| Fail::Disk)?;
        let sess = lock(s);
        let account_root = sess.auth().pass_root().map_err(|e| fail(&e))?;
        let mut client = sess.account_client();
        block_on(downgrade::run(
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
        Ok(report)
            if report.mismatches.is_empty()
                && report.items_ok == report.items_total
                && report.attachments_ok == report.attachments_total =>
        {
            Ok(Copied {
                root,
                file,
                report,
                vaults: vaults.to_vec(),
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

/// Delete the chosen vaults from the account (still signed in). A vault already gone is not an error, so a
/// retry after a half-done delete finishes the rest.
pub fn delete_vaults(s: &Shared, ids: &[Uuid]) -> Result<(), Fail> {
    let sess = lock(s);
    let root = sess.auth().pass_root().map_err(|e| fail(&e))?;
    let mut client = sess.account_client();
    block_on(client.list_vaults(root)).map_err(|e| fail(&e))?;
    for id in ids {
        let Some(row) = client.vault_rows().iter().find(|r| r.id == *id).cloned() else {
            continue;
        };
        block_on(client.delete_vault(id, row.revision)).map_err(|e| fail_write(&e))?;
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
