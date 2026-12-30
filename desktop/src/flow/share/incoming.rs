//! Shared with me: the invites, the vaults of others and the single items, opened to look at, and leaving a vault.

use std::path::Path;

use beebeeb_pass::access::PassState;
use beebeeb_pass::api::Role;
use beebeeb_pass::model::Item;
use beebeeb_pass::share::{self as crate_share, Invite, SharedItem};

use super::*;

/// A vault of somebody else that this account is in.
pub struct SharedVault {
    pub id: Uuid,
    pub name: String,
    pub role: Role,
    /// The owner's address; empty when it is not known.
    pub owner: String,
}

/// One item that somebody shared. `None`: it could not be opened.
pub struct SharedEntry {
    pub share: SharedItem,
    pub item: Option<Item>,
    /// The sender has another key than the one this device knows: the number of the old one.
    pub key_changed: Option<String>,
}

/// What the Shared with me screen lists. The items are held in memory only, and go with the page's state at a lock.
pub struct Incoming {
    pub invites: Vec<Invite>,
    pub vaults: Vec<SharedVault>,
    /// How many vaults of others could not be read, and are not in `vaults`.
    pub vaults_unread: usize,
    pub items: Vec<SharedEntry>,
    /// The server gives no items while the plan has ended: an empty list then does not mean that there are none.
    pub items_unread: bool,
    /// The vaults were read again for this page: the first one, for a window whose own vault is gone.
    pub loaded: Option<OpenVault>,
}

/// The address, or `None` when only the id of the person is known.
pub fn known(address: &str) -> Option<&str> {
    Some(address).filter(|a| a.contains('@'))
}

/// Why the page could not be read. These calls are about no address, so a 404 is not "nobody with that address".
fn list_fail(e: &PassError) -> ShareFail {
    if is_offline(e) {
        return ShareFail::Unreachable;
    }
    match fail(e) {
        // Its own words are about opening a vault.
        Fail::Failed | Fail::NoPassApi => ShareFail::ListUnread,
        f => ShareFail::Other(f),
    }
}

/// Read the vaults again, so the page never lists one that is gone. `None`: the server gives none while the plan has ended,
/// and what is held stays.
fn reload(s: &Shared, dir: &Path) -> Result<Option<OpenVault>, ShareFail> {
    let mut sess = lock(s);
    if sess.pass_state() == Some(PassState::Offline) {
        return Ok(None);
    }
    match sess.load_online() {
        Ok((first, snap)) => {
            let _ = snap.save(dir);
            Ok(Some(first))
        }
        Err(e) if e.plan_refusal().is_some() => Ok(None),
        Err(e) => Err(list_fail(&e)),
    }
}

pub fn incoming(s: &Shared, dir: &Path) -> Result<Incoming, ShareFail> {
    let loaded = reload(s, dir)?;
    let store = peers_copy(s);
    let invites = lock(s)
        .with_parts(|auth, _| block_on(crate_share::invites(auth, &store)))
        .map_err(|e| list_fail(&e))?;
    let held: Vec<_> = lock(s)
        .vaults_shown()
        .into_iter()
        .filter(|v| v.3 != Role::Owner)
        .collect();
    let mut vaults: Vec<SharedVault> = held
        .into_iter()
        .map(|(id, name, _, role)| SharedVault {
            owner: owner_of(s, id),
            id,
            name,
            role,
        })
        .collect();
    vaults.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    // Offline the server gives the invites and refuses only the items: the page still shows the rest, so Leave stays.
    let shares = lock(s).with_parts(|auth, _| block_on(crate_share::shared_items(auth, &store)));
    let (shares, items_unread) = match shares {
        Ok(items) => (items, false),
        Err(e) if e.plan_refusal().is_some() => (Vec::new(), true),
        Err(e) => return Err(list_fail(&e)),
    };
    let items = shares
        .into_iter()
        .map(|mut share| {
            // One that does not open is said on its row; the others still open.
            let opened = lock(s).with_parts(|auth, _| {
                block_on(crate_share::open_shared_item(auth, &store, &share.share_id))
            });
            let (item, key_changed) = match opened {
                Ok((_, item)) => (Some(item), None),
                Err(e) => match share_fail(&e) {
                    ShareFail::PeerChanged { old_digits, .. } => (None, Some(old_digits)),
                    _ => (None, None),
                },
            };
            // What was compared was the old key.
            share.from_compared &= key_changed.is_none();
            SharedEntry {
                share,
                item,
                key_changed,
            }
        })
        .collect();
    let vaults_unread = lock(s).unread_shared();
    Ok(Incoming {
        invites,
        vaults,
        vaults_unread,
        items,
        items_unread,
        loaded,
    })
}

/// The owner's address as the server or this device knows it. Empty when it is not known: the row still shows.
fn owner_of(s: &Shared, vault: Uuid) -> String {
    members(s, vault)
        .ok()
        .and_then(|m| m.into_iter().find(|m| m.role == Role::Owner))
        .map(|m| m.email)
        .unwrap_or_default()
}

/// Accept an invite; when the owner has already wrapped the key, finish it in the same go. The page is read apart: when
/// that fails it went through all the same.
pub fn accept(s: &Shared, invite: &Invite) -> Result<(), ShareFail> {
    let mut store = peers_copy(s);
    let mut sess = lock(s);
    let r = match invite.status.as_str() {
        "pending" => sess
            .with_parts(|auth, _| {
                block_on(crate_share::accept_invite(auth, &mut store, &invite.id))
            })
            .map_err(|e| share_fail(&e)),
        "ready" => sess
            .with_parts(|auth, client| {
                block_on(crate_share::finish_invite(
                    auth, client, &mut store, &invite.id,
                ))
            })
            .map_err(|e| share_fail(&e)),
        _ => Ok(()),
    };
    // Before the session is let go: only a device that knows it accepted can finish the invite.
    peers_keep(&mut sess, &mut store);
    r
}

/// Why leaving did not go through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveFail {
    /// No answer came, so nobody knows whether it went through.
    Lost,
    /// The server answered with an error.
    Refused,
    /// The server refused it because of the plan: trying again does not help.
    NeedsPlan,
    /// Travel mode is on and hides the vault: the server does nothing with it until it is off.
    Travelling,
}

/// A 404 is an earlier try that went through.
fn left(r: Result<(), PassError>) -> Result<(), LeaveFail> {
    match r {
        Ok(()) | Err(PassError::Transport(TransportError::Http { status: 404, .. })) => Ok(()),
        Err(e) if e.plan_refusal().is_some() => Err(LeaveFail::NeedsPlan),
        Err(PassError::Transport(TransportError::Http { .. })) => Err(LeaveFail::Refused),
        Err(_) => Err(LeaveFail::Lost),
    }
}

/// Leave a vault of somebody else; its copy on this computer goes too.
pub fn leave_vault(s: &Shared, dir: &Path, vault: Uuid) -> Result<(), LeaveFail> {
    let r = lock(s).with_parts(|auth, _| block_on(crate_share::leave_vault(auth, &vault)));
    // A vault that travel mode hides gives the same 404, and then you are still in it. Travel mode may have been turned on
    // from another device.
    if let Err(PassError::Transport(TransportError::Http { status: 404, .. })) = &r {
        let on = lock(s).with_parts(|auth, _| block_on(beebeeb_pass::travel::travel_state(auth)));
        match on {
            Ok(true) => return Err(LeaveFail::Travelling),
            // 404: a server without travel mode.
            Ok(false) | Err(PassError::Transport(TransportError::Http { status: 404, .. })) => {}
            Err(_) => return Err(LeaveFail::Lost),
        }
    }
    left(r)?;
    lock(s).leave_behind(&vault, dir);
    Ok(())
}

/// Leave a vault whose invite is accepted but not finished. This person is no member yet, so the invite itself goes.
pub fn leave_invite(s: &Shared, invite_id: &str) -> Result<(), LeaveFail> {
    let mut store = peers_copy(s);
    let mut sess = lock(s);
    let r = sess
        .with_parts(|auth, _| block_on(crate_share::decline_invite(auth, &mut store, invite_id)));
    peers_keep(&mut sess, &mut store);
    left(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_tells_no_answer_from_an_error_and_not_found_is_left() {
        let http = |status| {
            Err(PassError::Transport(TransportError::Http {
                status,
                body: String::new(),
            }))
        };
        assert_eq!(left(Ok(())), Ok(()));
        assert_eq!(left(http(404)), Ok(()));
        assert_eq!(left(http(500)), Err(LeaveFail::Refused));
        let off = Err(PassError::Transport(TransportError::Network("x".into())));
        assert_eq!(left(off), Err(LeaveFail::Lost));
    }

    #[test]
    fn an_id_is_not_an_address() {
        assert_eq!(known("mara@x.eu"), Some("mara@x.eu"));
        assert_eq!(known("2b6f1c1e-5d52-4a2b-9a57-3f6b0c2a9d12"), None);
        assert_eq!(known(""), None);
    }
}
