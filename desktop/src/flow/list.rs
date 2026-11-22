//! The list jobs.

#[allow(unused_imports)]
use super::*;

/// Retry the server from an offline copy.
pub fn resync(s: &Shared, dir: &Path) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    let (vault, snap) = sess.load_online().map_err(|e| fail(&e))?;
    let _ = snap.save(dir);
    Ok(vault)
}

/// Save an item changed in place (favourite, archive, trash, restore), then show the vault as the server has it.
pub fn update_item(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    id: Uuid,
    item: Item,
) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    sess.put(&vault, id, item).map_err(|e| fail_write(&e))?;
    persist(dir, sess.current(true))
}
