//! The share jobs: vault and item invites, who has access (with each person's key fingerprint), revoking with
//! the password asked again, and Shared with me. Every call is `beebeeb_pass::share`; nothing is sealed here.

use beebeeb_pass::api::Role;
use beebeeb_pass::peers::{self, PeerStore};
use beebeeb_pass::share::{self as crate_share, Invite, Member, SharedItem};

use crate::net::block_on;

use super::*;

/// The pin store, opened from `peers.json` with the session's master key (empty when there is none yet). The clock is set.
pub(crate) fn peers_copy(s: &Shared) -> PeerStore {
    lock(s)
        .with_parts(|auth, _| auth.master_key().map(crate::pins::load))
        .unwrap_or_default()
}

/// Writes the store back when a call changed it (a pin, an accepted invite, a compare).
pub(crate) fn peers_put(s: &Shared, mut p: PeerStore) {
    lock(s).with_parts(|auth, _| {
        if let Some(m) = auth.master_key() {
            crate::pins::save(m, &mut p);
        }
    });
}

/// A number to compare out loud: the 12 groups of 5 digits and the fingerprint of the key they cover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Safety {
    pub digits: String,
    pub key_fp: String,
}

/// What a share job needs to carry on after a compare: the fingerprint that was shown, and whether the pin of a changed
/// key is replaced first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compared {
    pub key_fp: String,
    /// The account the new key belongs to (empty when not a key change).
    pub user_id: String,
    pub repin: bool,
}

/// Why a share job failed. `NotFound` is the server saying nobody has that Beebeeb address.
#[derive(Debug, PartialEq, Eq)]
pub enum ShareFail {
    NotFound,
    /// First contact: the safety number must be compared before a key is sealed.
    CompareRequired(Safety),
    /// The server named a different key or account than the one pinned: compare the new number, then trust it.
    PeerChanged {
        user_id: String,
        old_digits: String,
        new: Safety,
    },
    /// An invite this device did not accept.
    NotAccepted,
    Other(Fail),
}

impl ShareFail {
    pub fn words(&self) -> &'static str {
        match self {
            ShareFail::NotFound => {
                "No Beebeeb account uses that address. Ask them to sign up first."
            }
            ShareFail::CompareRequired(_) => "Compare the safety number with them before sharing.",
            ShareFail::PeerChanged { .. } => {
                "Their key changed. Compare the new safety number with them before sharing."
            }
            ShareFail::NotAccepted => "This invite was not accepted on this device.",
            ShareFail::Other(f) => f.words(),
        }
    }
}

fn body_of(e: &PassError, code: &str) -> serde_json::Value {
    peers::code_of(e)
        .filter(|(c, _)| *c == code)
        .and_then(|(_, j)| serde_json::from_str(j).ok())
        .unwrap_or_default()
}

fn text(v: &serde_json::Value, k: &str) -> String {
    v.get(k)
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string()
}

fn share_fail(e: &PassError) -> ShareFail {
    match e {
        PassError::Transport(TransportError::Http { status: 404, .. }) => ShareFail::NotFound,
        e if peers::code_of(e).is_some_and(|(c, _)| c == peers::UNKNOWN_RECIPIENT) => {
            ShareFail::NotFound
        }
        e if peers::code_of(e).is_some_and(|(c, _)| c == peers::COMPARE_REQUIRED) => {
            let b = body_of(e, peers::COMPARE_REQUIRED);
            ShareFail::CompareRequired(Safety {
                digits: text(&b, "digits"),
                key_fp: text(&b, "key_fp"),
            })
        }
        e if peers::code_of(e).is_some_and(|(c, _)| c == peers::PEER_KEY_CHANGED) => {
            let b = body_of(e, peers::PEER_KEY_CHANGED);
            ShareFail::PeerChanged {
                user_id: text(&b, "user_id"),
                old_digits: text(&b, "old_digits"),
                new: Safety {
                    digits: text(&b, "new_digits"),
                    key_fp: text(&b, "new_key_fp"),
                },
            }
        }
        e if peers::code_of(e).is_some_and(|(c, _)| c == peers::INVITE_NOT_ACCEPTED) => {
            ShareFail::NotAccepted
        }
        _ => ShareFail::Other(fail_write(e)),
    }
}

/// What the Shared with me screen lists.
pub struct Incoming {
    pub invites: Vec<Invite>,
    pub items: Vec<SharedItem>,
}

/// A trimmed address that looks like one (`a@b.c`); the server decides whether it belongs to anyone.
pub fn clean_email(raw: &str) -> Option<String> {
    let e = raw.trim().to_lowercase();
    let (user, host) = e.split_once('@')?;
    (!user.is_empty()
        && host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && !e.contains(char::is_whitespace))
    .then_some(e)
}

/// The words on a role pill.
pub fn role_words(role: Role) -> &'static str {
    match role {
        Role::Owner => "Owner",
        Role::Manager => "Can manage",
        Role::Editor => "Can edit",
        Role::Viewer => "Can view",
    }
}

/// Who may be revoked: everyone but the owner (the owner can only transfer or leave).
pub fn can_revoke(role: Role) -> bool {
    role != Role::Owner
}

/// `abcd efgh` → rows of four groups, as the board lays the fingerprint out.
pub fn fingerprint_rows(groups: &str, per_row: usize) -> Vec<String> {
    let parts: Vec<&str> = groups.split_whitespace().collect();
    parts.chunks(per_row.max(1)).map(|c| c.join(" ")).collect()
}

pub fn members(s: &Shared, vault: Uuid) -> Result<Vec<Member>, ShareFail> {
    lock(s)
        .with_parts(|auth, _| block_on(crate_share::members(auth, &vault)))
        .map_err(|e| share_fail(&e))
}

pub fn share_vault(
    s: &Shared,
    vault: Uuid,
    email: &str,
    role: Role,
) -> Result<Vec<Member>, ShareFail> {
    let mut sess = lock(s);
    sess.with_parts(|auth, client| {
        block_on(crate_share::invite_guarded(
            auth, client, &vault, email, role,
        ))
    })
    .map_err(|e| share_fail(&e))?;
    sess.with_parts(|auth, _| block_on(crate_share::members(auth, &vault)))
        .map_err(|e| share_fail(&e))
}

/// Shares one item. The first share to an address answers `CompareRequired` with the number; the retry carries
/// `Compared` for the fingerprint that was shown. After a changed key (`PeerChanged`) the retry re-pins first.
pub fn share_one_item(
    s: &Shared,
    vault: Uuid,
    item: Uuid,
    email: &str,
    role: Role,
    cmp: Option<&Compared>,
) -> Result<(), ShareFail> {
    let mut store = peers_copy(s);
    let r = lock(s)
        .with_parts(|auth, client| {
            block_on(async {
                if let Some(c) = cmp.filter(|c| c.repin) {
                    crate_share::repin(auth, &mut store, email, &c.user_id, true, &c.key_fp)
                        .await?;
                }
                let (compared, fp) = cmp.map_or((false, ""), |c| (true, c.key_fp.as_str()));
                crate_share::share_item(
                    auth, client, &mut store, &vault, &item, email, role, compared, fp,
                )
                .await
            })
        })
        .map_err(|e| share_fail(&e));
    peers_put(s, store);
    r
}

/// The open invites of the vault (an accepted one waits for approval). A failed read is an empty list: the people
/// list still shows.
pub fn pending(s: &Shared, vault: Uuid) -> Vec<Invite> {
    lock(s)
        .with_parts(|auth, _| block_on(crate_share::vault_invites(auth, &vault)))
        .unwrap_or_default()
}

/// Owner approves an accepted invite: wraps the vault key for the invitee, after the compare. The first call carries
/// no `Compared` and answers `CompareRequired`; the retry carries the fingerprint that was shown (a changed key re-pins).
pub fn approve(
    s: &Shared,
    vault: Uuid,
    invite_id: &str,
    cmp: Option<&Compared>,
) -> Result<(), ShareFail> {
    let mut store = peers_copy(s);
    let r = lock(s)
        .with_parts(|auth, client| {
            block_on(async {
                if let Some(c) = cmp.filter(|c| c.repin) {
                    crate_share::repin(auth, &mut store, "", &c.user_id, true, &c.key_fp).await?;
                }
                let (compared, fp) = cmp.map_or((false, ""), |c| (true, c.key_fp.as_str()));
                crate_share::approve_invite(
                    auth, client, &mut store, &vault, invite_id, "", compared, fp,
                )
                .await
            })
        })
        .map_err(|e| share_fail(&e));
    peers_put(s, store);
    r
}

/// The number of a person known by id, with the fingerprint it covers (one key fetch).
pub fn safety(s: &Shared, user_id: &str) -> Result<Safety, ShareFail> {
    lock(s)
        .with_parts(|auth, _| block_on(crate_share::safety(auth, user_id)))
        .map(|i| Safety {
            digits: i.digits,
            key_fp: i.key_fp,
        })
        .map_err(|e| share_fail(&e))
}

/// The receiving side ticked "the numbers match": pins that exact key as compared. False when no such pin exists.
/// An item-share sender has no pin yet (item shares open without one): then the compared key is pinned now.
pub fn mark_compared(s: &Shared, user_id: &str, key_fp: &str) -> Result<bool, ShareFail> {
    let mut store = peers_copy(s);
    let r = store
        .mark_compared(user_id, key_fp)
        .map_err(|e| share_fail(&e));
    peers_put(s, store);
    if !matches!(r, Ok(false)) {
        return r;
    }
    let mut store = peers_copy(s);
    let r = lock(s)
        .with_parts(|auth, _| {
            block_on(crate_share::repin(
                auth, &mut store, "", user_id, true, key_fp,
            ))
        })
        .map(|()| true)
        .map_err(|e| share_fail(&e));
    peers_put(s, store);
    r
}

pub fn fingerprint(s: &Shared, user_id: &str) -> Result<String, ShareFail> {
    lock(s)
        .with_parts(|auth, _| block_on(crate_share::fingerprint(auth, user_id)))
        .map_err(|e| share_fail(&e))
}

/// Revokes one person from the vault, then reads who is left.
pub fn revoke(s: &Shared, vault: Uuid, user_id: &str) -> Result<Vec<Member>, ShareFail> {
    let mut sess = lock(s);
    sess.with_parts(|auth, _| block_on(crate_share::remove_member(auth, &vault, user_id)))
        .map_err(|e| share_fail(&e))?;
    sess.with_parts(|auth, _| block_on(crate_share::members(auth, &vault)))
        .map_err(|e| share_fail(&e))
}

pub fn incoming(s: &Shared) -> Result<Incoming, ShareFail> {
    let store = peers_copy(s);
    let mut sess = lock(s);
    let invites = sess
        .with_parts(|auth, _| block_on(crate_share::invites(auth, &store)))
        .map_err(|e| share_fail(&e))?;
    let items = sess
        .with_parts(|auth, _| block_on(crate_share::shared_items(auth, &store)))
        .map_err(|e| share_fail(&e))?;
    Ok(Incoming { invites, items })
}

/// Accept an invite; when the owner has already wrapped the key, finish it in the same go.
pub fn accept(s: &Shared, invite: &Invite) -> Result<Incoming, ShareFail> {
    {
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
        drop(sess);
        peers_put(s, store);
        r?
    }
    incoming(s)
}

pub fn leave(s: &Shared, vault: Uuid) -> Result<Incoming, ShareFail> {
    lock(s)
        .with_parts(|auth, _| block_on(crate_share::leave_vault(auth, &vault)))
        .map_err(|e| share_fail(&e))?;
    incoming(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_trimmed_lowercased_and_checked() {
        assert_eq!(
            clean_email("  Mara@Northwind.Studio "),
            Some("mara@northwind.studio".into())
        );
        for bad in [
            "", "mara", "@x.io", "mara@", "mara@x", "a b@x.io", "mara@.io", "mara@x.",
        ] {
            assert_eq!(clean_email(bad), None, "{bad}");
        }
    }

    #[test]
    fn owner_cannot_be_revoked_and_roles_have_words() {
        assert!(!can_revoke(Role::Owner));
        assert!([Role::Manager, Role::Editor, Role::Viewer]
            .into_iter()
            .all(can_revoke));
        assert_eq!(role_words(Role::Viewer), "Can view");
        assert_eq!(role_words(Role::Editor), "Can edit");
    }

    #[test]
    fn fingerprint_wraps_into_rows() {
        let rows = fingerprint_rows("1 2 3 4 5 6 7 8 9 10", 4);
        assert_eq!(rows, ["1 2 3 4", "5 6 7 8", "9 10"]);
        assert!(fingerprint_rows("", 4).is_empty());
    }

    #[test]
    fn a_404_is_nobody_with_that_address() {
        let e = PassError::Transport(TransportError::Http {
            status: 404,
            body: String::new(),
        });
        assert_eq!(share_fail(&e), ShareFail::NotFound);
        let unknown = PassError::Format(format!("{}:{{}}", peers::UNKNOWN_RECIPIENT));
        assert_eq!(share_fail(&unknown), ShareFail::NotFound);
        let off = PassError::Transport(TransportError::Network("x".into()));
        assert_eq!(share_fail(&off), ShareFail::Other(Fail::NotSaved));
    }
}
