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

/// The people an item is shared with, one by one, hold a copy of it: bring those up to what was just saved. True when that
/// failed. The save itself stands either way.
pub(super) fn refresh_shares(sess: &mut Session, vault: &Uuid, id: &Uuid) -> bool {
    let entry = matches!(sess.full_item(vault, id), Ok(Some(i)) if beebeeb_pass::entry_guard::is_protected(&i));
    if sess.is_local() || entry {
        return false;
    }
    let pushed = sess.with_parts(|auth, c| {
        crate::net::block_on(beebeeb_pass::share::push_item_shares(auth, c, vault, id))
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

/// Save an item changed from `base` (the editor), then show its vault as the server has it. The flag: see `refresh_shares`.
pub fn update_item(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    id: Uuid,
    item: Item,
    base: &Item,
) -> Result<(OpenVault, bool), Fail> {
    let mut sess = lock(s);
    sess.put_edit(&vault, id, item, base)
        .map_err(|e| fail_write(&e))?;
    let behind = refresh_shares(&mut sess, &vault, &id);
    Ok((persist(dir, sess.current_of(&vault, true))?, behind))
}
