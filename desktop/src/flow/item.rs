//! The item jobs.

#[allow(unused_imports)]
use super::*;
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::entry_guard::is_protected;

/// Why a write to an item failed. A 404 is about the vault here, not about a server without Pass.
fn fail_item(e: &PassError) -> Fail {
    match fail_write(e) {
        Fail::NoPassApi => Fail::VaultGone,
        f => f,
    }
}

/// Save one item, then show the vault as the server now has it.
#[cfg(test)]
pub fn save(s: &Shared, dir: &Path, vault: Uuid, id: Uuid, item: Item) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    sess.put(&vault, id, item).map_err(|e| fail_item(&e))?;
    persist(dir, sess.current_of(&vault, true))
}

/// Write one item to the server and return the vault as the session now holds it. The copy on disk and the shared
/// copies come after, on the same worker (`app::item::after_save`), so the list shows the item after this one request.
pub fn save_now(s: &Shared, _dir: &Path, vault: Uuid, id: Uuid, item: Item) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    sess.put(&vault, id, item).map_err(|e| fail_item(&e))?;
    sess.view_vault(&vault).map_err(|e| fail_item(&e))
}

/// Save a favourite, archive, trash or restore made from `base`. The flag is false when the item was deleted for good
/// meanwhile: it stays deleted, and the vault comes back as the server has it.
pub fn move_item(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    id: Uuid,
    item: &Item,
    base: &Item,
) -> Result<(OpenVault, bool), Fail> {
    let mut sess = lock(s);
    let there = sess
        .put_existing(&vault, id, item, base)
        .map_err(|e| fail_item(&e))?;
    Ok((persist(dir, sess.current_of(&vault, true))?, there))
}

/// The vault as the session holds it, for a write that failed: it was pulled first, and what that brought in is not on
/// screen yet (the live pull skips it, it is already here).
pub fn after_failure(s: &Shared, vault: Uuid) -> Option<OpenVault> {
    lock(s).view_vault(&vault).ok()
}

/// Delete an item in Trash for good. Whether it is still in Trash is checked on the server's newest copy, and it goes
/// only at the revision that was read: an item that was restored or changed on another device meanwhile stays, and
/// the flag is false.
pub fn delete_forever(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    id: Uuid,
) -> Result<(OpenVault, bool), Fail> {
    let mut sess = lock(s);
    let gone = sess
        .with_parts(|_, c| crate::net::block_on(erase_trashed(c, vault, id)))
        .map_err(|e| fail_item(&e))?;
    Ok((persist(dir, sess.current_of(&vault, true))?, gone))
}

async fn erase_trashed(
    c: &mut crate::session::Client,
    vault: Uuid,
    id: Uuid,
) -> Result<bool, PassError> {
    c.pull(&vault).await?;
    let Some(now) = c.cache().get_item(&vault, &id)? else {
        // Another device deleted it already.
        return Ok(true);
    };
    if now.item.trashed.is_none() || is_protected(&now.item) {
        return Ok(false);
    }
    match c.delete_at(&vault, &id, now.revision).await {
        Ok(_) => {
            c.cache_mut().remove_item(&vault, &id)?;
            Ok(true)
        }
        // Changed or gone since the pull: show what is there now.
        Err(PassError::Transport(
            TransportError::Conflict { .. } | TransportError::Http { status: 404, .. },
        )) => {
            c.pull(&vault).await?;
            Ok(c.cache().get_item(&vault, &id)?.is_none())
        }
        Err(e) => Err(e),
    }
}
