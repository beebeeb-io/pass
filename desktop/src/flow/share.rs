//! The share jobs: vault and item invites, who has access (with each person's key fingerprint), revoking with
//! the password asked again, and Shared with me. Every call is `beebeeb_pass::share`; nothing is sealed here.

use beebeeb_pass::api::Role;
use beebeeb_pass::peers::{self, PeerStore};
use beebeeb_pass::share::{self as crate_share, Invite, Member, OutgoingShare};

use crate::net::block_on;

use super::*;

mod incoming;
pub use incoming::*;

/// No answer from the server while something was read or taken back.
pub const UNREACHABLE: &str = "Pass couldn't reach Beebeeb. Try again when you're online.";
/// The server refused to take something back because of the plan.
pub const NEEDS_PLAN: &str = "Taking this back needs a Beebeeb plan right now.";
/// The server does not take the address that was typed.
pub(crate) const ADDRESS_REFUSED: &str =
    "Beebeeb can't use that address. Check it for a typing mistake.";

/// The pin store, opened from `peers.json` with the session's master key (empty when there is none yet). The clock is set.
pub(crate) fn peers_copy(s: &Shared) -> PeerStore {
    lock(s)
        .with_parts(|auth, _| auth.master_key().map(crate::pins::load))
        .unwrap_or_default()
}

/// Writes the store back when a call changed it (a pin, an accepted invite, a compare).
pub(crate) fn peers_put(s: &Shared, mut p: PeerStore) {
    peers_keep(&mut lock(s), &mut p);
}

/// `peers_put` while the session is still held after the call: a lock that waits for it takes the key of the store out, and
/// what the call changed would be lost.
pub(crate) fn peers_keep(sess: &mut Session, p: &mut PeerStore) {
    sess.with_parts(|auth, _| {
        if let Some(m) = auth.master_key() {
            crate::pins::save(m, p);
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
    /// The server does not take the address.
    BadAddress,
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
    /// The vault holds the Beebeeb Pass entry: a member would read the 12 words.
    HoldsKeyEntry,
    /// The numbers match, but nothing of this person was accepted yet.
    AcceptFirst,
    /// Shared with me could not be read: no answer.
    Unreachable,
    /// The same, with an answer that was an error.
    ListUnread,
    /// Taking access back was refused because of the plan.
    NeedsPlan,
    /// The person is out of the vault, but the single items they got from it may still be open.
    ItemsLeft,
    Other(Fail),
}

impl ShareFail {
    pub fn words(&self) -> &'static str {
        match self {
            ShareFail::NotFound => {
                "No Beebeeb account uses that address. Ask them to sign up first."
            }
            ShareFail::BadAddress => ADDRESS_REFUSED,
            ShareFail::CompareRequired(_) => "Compare the safety number with them before sharing.",
            ShareFail::PeerChanged { .. } => {
                "Their key changed. Compare the new safety number with them before sharing."
            }
            ShareFail::NotAccepted => "This invite was not accepted on this device.",
            ShareFail::HoldsKeyEntry => {
                "This vault holds your Beebeeb Pass entry with your 12 words, so it can't be shared."
            }
            ShareFail::AcceptFirst => "Accept what they shared first, then compare.",
            ShareFail::Unreachable => UNREACHABLE,
            ShareFail::ListUnread => "Couldn't load what is shared with you.",
            ShareFail::NeedsPlan => NEEDS_PLAN,
            ShareFail::ItemsLeft => {
                "They no longer have this vault. Single items you shared with them from it may still be open. Try again."
            }
            ShareFail::Other(Fail::Failed) => super::COULDNT,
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

/// Whether the server refused the address itself. It answers other faults in a request with the same status.
pub(crate) fn address_refused(e: &PassError) -> bool {
    matches!(e, PassError::Transport(TransportError::Http { status: 400, body }) if body.contains("invalid email"))
}

fn share_fail(e: &PassError) -> ShareFail {
    match e {
        // Of the vault, the item or the invite: an address nobody has comes with its own code.
        PassError::Transport(TransportError::Http { status: 404, .. }) => {
            ShareFail::Other(Fail::VaultGone)
        }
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
        PassError::Auth(c) if c == beebeeb_pass::model::KEY_ENTRY_PROTECTED => {
            ShareFail::HoldsKeyEntry
        }
        e if address_refused(e) => ShareFail::BadAddress,
        _ => ShareFail::Other(fail_write(e)),
    }
}

/// `share_fail` for reading the key of one person: a 404 is that person.
fn person_fail(e: &PassError) -> ShareFail {
    match e {
        PassError::Transport(TransportError::Http { status: 404, .. }) => ShareFail::NotFound,
        e => share_fail(e),
    }
}

/// Reading who has access changes nothing, so without a network it does not speak of a change that wasn't saved.
fn read_fail(e: &PassError) -> ShareFail {
    if is_offline(e) {
        ShareFail::Other(Fail::NoNetwork)
    } else {
        share_fail(e)
    }
}

/// `share_fail` for taking access back.
fn revoke_fail(e: &PassError) -> ShareFail {
    if e.plan_refusal().is_some() {
        ShareFail::NeedsPlan
    } else if is_offline(e) {
        // The answer may have been lost after it went through: never "that wasn't saved".
        ShareFail::Unreachable
    } else {
        share_fail(e)
    }
}

/// An open invite of a vault, with the address it was typed for when this device sent it.
#[derive(Debug, Clone)]
pub struct Waiting {
    pub invite: Invite,
    pub email: Option<String>,
}

impl Waiting {
    /// The address. When somebody else or another device sent the invite: "Member xxxxxxxx" once it was accepted, and
    /// "Unknown person" before that, as the server does not say yet whom it is for.
    pub fn who(&self) -> String {
        match &self.email {
            Some(e) => e.clone(),
            None if self.invite.invitee_id.is_empty() => "Unknown person".to_string(),
            None => member_words(&self.invite.invitee_id),
        }
    }
}

/// A person whose address is not known on this device.
pub fn member_words(user_id: &str) -> String {
    format!("Member {}", user_id.chars().take(8).collect::<String>())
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

/// Whom this account may let in or take out: the owner everyone but the owner, a manager who can edit or view. The server
/// refuses the others.
pub fn can_revoke(mine: Role, theirs: Role) -> bool {
    match mine {
        Role::Owner => theirs != Role::Owner,
        Role::Manager => matches!(theirs, Role::Editor | Role::Viewer),
        Role::Editor | Role::Viewer => false,
    }
}

/// `abcd efgh` → rows of four groups, as the board lays the fingerprint out.
pub fn fingerprint_rows(groups: &str, per_row: usize) -> Vec<String> {
    let parts: Vec<&str> = groups.split_whitespace().collect();
    parts.chunks(per_row.max(1)).map(|c| c.join(" ")).collect()
}

/// The people of a vault. The server names only the owner; the other addresses come from this device, where it has them.
pub fn members(s: &Shared, vault: Uuid) -> Result<Vec<Member>, ShareFail> {
    let store = peers_copy(s);
    let mut list = lock(s)
        .with_parts(|auth, _| block_on(crate_share::members(auth, &vault)))
        .map_err(|e| read_fail(&e))?;
    for m in list.iter_mut().filter(|m| m.email.is_empty()) {
        if let Some(p) = store.by_user_id(&m.user_id) {
            m.email = p.email.clone();
        }
    }
    Ok(list)
}

/// The single-item shares of one item in one vault: own ones and those a manager shared out of the vault.
pub fn item_people(s: &Shared, vault: Uuid, item: Uuid) -> Result<Vec<OutgoingShare>, ShareFail> {
    let store = peers_copy(s);
    let members = lock(s)
        .with_parts(|auth, _| block_on(crate_share::members(auth, &vault)))
        .unwrap_or_default();
    let member_email = |user_id: &str| {
        members
            .iter()
            .find(|m| m.user_id == user_id)
            .map(|m| m.email.clone())
            .filter(|e| !e.is_empty())
    };
    let pin_or_words = |user_id: &str| {
        store
            .by_user_id(user_id)
            .map(|p| p.email.clone())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| member_words(user_id))
    };
    lock(s)
        .with_parts(|auth, _| block_on(crate_share::all_item_shares(auth, &store)))
        .map(|all| {
            all.into_iter()
                .filter(|o| o.vault_id == vault && o.item_id == item)
                .map(|mut o| {
                    if let Some(email) = member_email(&o.recipient_id) {
                        o.recipient_email = email;
                    } else if o.recipient_email.is_empty() {
                        o.recipient_email = pin_or_words(&o.recipient_id);
                    }
                    if !o.shared_by.is_empty() {
                        let uid = o.shared_by.clone();
                        o.shared_by = member_email(&uid).unwrap_or_else(|| pin_or_words(&uid));
                    }
                    o
                })
                .collect()
        })
        .map_err(|e| read_fail(&e))
}

/// Takes back one item share (404: an earlier try did that already), then reads the item's shares again. `None`: it is taken
/// back, but the list could not be read.
pub fn revoke_item(
    s: &Shared,
    vault: Uuid,
    item: Uuid,
    share_id: &str,
) -> Result<Option<Vec<OutgoingShare>>, ShareFail> {
    let gone = |r: Result<(), PassError>| match r {
        Err(PassError::Transport(TransportError::Http { status: 404, .. })) => Ok(()),
        r => r,
    };
    lock(s)
        .with_parts(|auth, _| gone(block_on(crate_share::revoke_item_share(auth, share_id))))
        .map_err(|e| revoke_fail(&e))?;
    Ok(item_people(s, vault, item).ok())
}

/// Cancels a pending invite of the vault (already gone counts as done), then reads the open invites again.
pub fn cancel_invite(s: &Shared, vault: Uuid, invite_id: &str) -> Result<Vec<Waiting>, ShareFail> {
    let gone = |r: Result<(), PassError>| match r {
        Err(PassError::Transport(TransportError::Http { status: 404, .. })) => Ok(()),
        Err(PassError::Format(m)) if m == "unknown invite" => Ok(()),
        r => r,
    };
    lock(s)
        .with_parts(|auth, _| gone(block_on(crate_share::cancel_invite(auth, &vault, invite_id))))
        .map_err(|e| read_fail(&e))?;
    Ok(pending(s, vault))
}

/// Invites a person to the vault. The server keeps no address, so the invite that is new afterwards is noted on this device
/// with the one that was typed. `None`: it is sent, but the people could not be read.
pub fn share_vault(
    s: &Shared,
    vault: Uuid,
    email: &str,
    role: Role,
) -> Result<Option<Vec<Member>>, ShareFail> {
    let invites = || {
        lock(s)
            .with_parts(|auth, _| block_on(crate_share::vault_invites(auth, &vault)))
            .ok()
    };
    let before = invites();
    lock(s)
        .with_parts(|auth, client| {
            block_on(crate_share::invite_guarded(
                auth, client, &vault, email, role,
            ))
        })
        .map_err(|e| share_fail(&e))?;
    if let (Some(before), Some(after)) = (before, invites())
        && let Some(id) = the_new_one(&before, &after)
    {
        let mut store = peers_copy(s);
        store.note_invited(id, email);
        peers_put(s, store);
    }
    Ok(members(s, vault).ok())
}

/// The one invite that was not there before. Two new ones: somebody else invited at the same moment, and which is whose is
/// not known.
fn the_new_one<'a>(before: &[Invite], after: &'a [Invite]) -> Option<&'a str> {
    let mut new = after
        .iter()
        .filter(|a| !before.iter().any(|b| b.id == a.id));
    let one = new.next()?;
    new.next().is_none().then_some(one.id.as_str())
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
    let mut sess = lock(s);
    let r = sess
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
    peers_keep(&mut sess, &mut store);
    r
}

/// The open invites of the vault (an accepted one waits for approval). A failed read is an empty list: the people
/// list still shows.
pub fn pending(s: &Shared, vault: Uuid) -> Vec<Waiting> {
    let store = peers_copy(s);
    lock(s)
        .with_parts(|auth, _| block_on(crate_share::vault_invites(auth, &vault)))
        .unwrap_or_default()
        .into_iter()
        .map(|invite| Waiting {
            email: store.invited_email(&invite.id).map(str::to_string),
            invite,
        })
        .collect()
}

/// Owner approves an accepted invite: wraps the vault key for the invitee, after the compare. The first call carries
/// no `Compared` and answers `CompareRequired`; the retry carries the fingerprint that was shown (a changed key re-pins).
/// `email`: the address the invite was typed for, empty when this device does not know it.
pub fn approve(
    s: &Shared,
    vault: Uuid,
    invite_id: &str,
    email: &str,
    cmp: Option<&Compared>,
) -> Result<(), ShareFail> {
    let mut store = peers_copy(s);
    let mut sess = lock(s);
    let r = sess
        .with_parts(|auth, client| {
            block_on(async {
                if let Some(c) = cmp.filter(|c| c.repin) {
                    crate_share::repin(auth, &mut store, email, &c.user_id, true, &c.key_fp)
                        .await?;
                }
                let (compared, fp) = cmp.map_or((false, ""), |c| (true, c.key_fp.as_str()));
                crate_share::approve_invite(
                    auth, client, &mut store, &vault, invite_id, email, compared, fp,
                )
                .await
            })
        })
        .map_err(|e| share_fail(&e));
    peers_keep(&mut sess, &mut store);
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
        .map_err(|e| person_fail(&e))
}

/// The receiving side ticked "the numbers match": pins that exact key as compared. False when no such pin exists.
/// An item-share sender has no pin yet (item shares open without one), or the one of an earlier key: then the compared key
/// is pinned now.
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
    let email = store
        .by_user_id(user_id)
        .map(|p| p.email.clone())
        .unwrap_or_default();
    let r = lock(s)
        .with_parts(|auth, _| {
            block_on(crate_share::repin(
                auth, &mut store, &email, user_id, true, key_fp,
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
        .map_err(|e| person_fail(&e))
}

/// Takes one person out of the vault, with the single items I shared with them from it, then reads who is left. `None`: it
/// is taken back, but the list could not be read. 404: an earlier try did that part already, or travel mode hides the vault;
/// only the list of people tells those two apart.
pub fn revoke(s: &Shared, vault: Uuid, user_id: &str) -> Result<Option<Vec<Member>>, ShareFail> {
    let gone = |r: Result<(), PassError>| match r {
        Err(PassError::Transport(TransportError::Http { status: 404, .. })) => Ok(()),
        r => r,
    };
    let store = peers_copy(s);
    let out =
        lock(s).with_parts(|auth, _| block_on(crate_share::remove_member(auth, &vault, user_id)));
    match out {
        Ok(()) => {}
        Err(PassError::Transport(TransportError::Http { status: 404, .. })) => {
            let still = members(s, vault).map(|m| m.iter().any(|m| m.user_id == user_id));
            if still != Ok(false) {
                return Err(ShareFail::Other(Fail::Unfinished));
            }
        }
        Err(e) => return Err(revoke_fail(&e)),
    }
    lock(s)
        .with_parts(|auth, _| {
            let items = block_on(crate_share::member_item_shares(
                auth, &store, &vault, user_id,
            ))?;
            items
                .iter()
                .try_for_each(|x| gone(block_on(crate_share::revoke_item_share(auth, &x.share_id))))
        })
        .map_err(|_| ShareFail::ItemsLeft)?;
    Ok(members(s, vault).ok())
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
        let all = [Role::Owner, Role::Manager, Role::Editor, Role::Viewer];
        let by = |mine| all.map(|theirs| can_revoke(mine, theirs));
        assert_eq!(by(Role::Owner), [false, true, true, true]);
        assert_eq!(by(Role::Manager), [false, false, true, true]);
        assert_eq!(by(Role::Editor), [false; 4]);
        assert_eq!(by(Role::Viewer), [false; 4]);
        assert_eq!(role_words(Role::Viewer), "Can view");
        assert_eq!(role_words(Role::Editor), "Can edit");
    }

    #[test]
    fn fingerprint_wraps_into_rows() {
        let rows = fingerprint_rows("1 2 3 4 5 6 7 8 9 10", 4);
        assert_eq!(rows, ["1 2 3 4", "5 6 7 8", "9 10"]);
        assert!(fingerprint_rows("", 4).is_empty());
    }

    fn invite(id: &str) -> Invite {
        Invite {
            id: id.into(),
            vault_id: Uuid::nil(),
            vault_name: None,
            role: Role::Viewer,
            inviter_email: String::new(),
            status: "accepted".into(),
            inviter_id: String::new(),
            invitee_id: "a26974e3-5d52-4a2b-9a57-3f6b0c2a9d12".into(),
            accepted_here: false,
            inviter_compared: false,
            created_at: String::new(),
        }
    }

    #[test]
    fn an_invite_keeps_its_address_only_when_it_is_the_one_that_is_new() {
        let (a, b, c) = (invite("a"), invite("b"), invite("c"));
        let before = [a.clone()];
        assert_eq!(the_new_one(&before, &[a.clone(), b.clone()]), Some("b"));
        assert_eq!(the_new_one(&before, &[a.clone(), b.clone(), c]), None);
        assert_eq!(the_new_one(&before, &before), None);
        let mut store = PeerStore::default();
        store.note_invited("b", " Mara@X.eu ");
        let known = Waiting {
            email: store.invited_email("b").map(str::to_string),
            invite: b,
        };
        assert_eq!(known.who(), "mara@x.eu");
        let other = Waiting {
            email: store.invited_email("a").map(str::to_string),
            invite: a,
        };
        assert_eq!(other.who(), "Member a26974e3");
    }

    #[test]
    fn only_an_unknown_address_is_nobody() {
        let e = PassError::Transport(TransportError::Http {
            status: 404,
            body: String::new(),
        });
        assert_eq!(share_fail(&e), ShareFail::Other(Fail::VaultGone));
        assert_eq!(person_fail(&e), ShareFail::NotFound);
        let unknown = PassError::Format(format!("{}:{{}}", peers::UNKNOWN_RECIPIENT));
        assert_eq!(share_fail(&unknown), ShareFail::NotFound);
        let off = PassError::Transport(TransportError::Network("x".into()));
        assert_eq!(share_fail(&off), ShareFail::Other(Fail::NotSaved));
    }
}
