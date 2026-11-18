//! The item jobs.

#[allow(unused_imports)]
use super::*;

/// Save one item, then show the vault as the server now has it.
pub fn save(s: &Shared, dir: &Path, vault: Uuid, id: Uuid, item: Item) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    sess.put(&vault, id, item).map_err(|e| fail_write(&e))?;
    persist(dir, sess.current(true))
}

pub fn delete(s: &Shared, dir: &Path, vault: Uuid, id: Uuid) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    sess.remove(&vault, &id).map_err(|e| fail_write(&e))?;
    persist(dir, sess.current(true))
}
