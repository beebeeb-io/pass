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

/// A save went through, but the people the item is shared with still have the version before it.
pub const SHARES_BEHIND: &str = "Saved, but the shared copies were not updated.";

/// The people an item is shared with, one by one, hold a copy of it: bring those up to what was just saved. A copy
/// that still has an older key of the item gets the current one, when that person was compared here. True when it
/// failed. The save itself stands either way.
pub fn refresh_shares(sess: &mut Session, vault: &Uuid, id: &Uuid) -> bool {
    let entry = matches!(sess.full_item(vault, id), Ok(Some(i)) if beebeeb_pass::entry_guard::is_protected(&i));
    if sess.is_local() || entry {
        return false;
    }
    let pushed = sess.with_parts(|auth, c| {
        // Not `peers_copy`: the session is held here already.
        let store = auth.master_key().map(crate::pins::load).unwrap_or_default();
        crate::net::block_on(beebeeb_pass::share::push_item_shares_with(
            auth, c, &store, vault, id,
        ))
    });
    // 404: a server without item shares, or one that was taken back meanwhile.
    !matches!(
        pushed,
        Ok(_)
            | Err(PassError::Transport(TransportError::Http {
                status: 404,
                ..
            }))
    )
}

/// Write an item changed from `base` to the server and return the vault as the session now holds it. The shared
/// copies and the copy on disk come after, on the same worker (`app::item::after_save`).
pub fn update_now(
    s: &Shared,
    _dir: &Path,
    vault: Uuid,
    id: Uuid,
    item: Item,
    base: &Item,
) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    sess.put_edit(&vault, id, item, base)
        .map_err(|e| fail_write(&e))?;
    sess.view_vault(&vault).map_err(|e| fail_write(&e))
}
