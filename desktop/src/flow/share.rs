//! The share jobs: vault and item invites, who has access (with each person's key fingerprint), revoking with
//! the password asked again, and Shared with me. Every call is `beebeeb_pass::share`; nothing is sealed here.

use beebeeb_pass::api::Role;
use beebeeb_pass::share::{self as crate_share, Invite, Member, SharedItem};

use crate::net::block_on;

use super::*;

/// Why a share job failed. `NotFound` is the server saying nobody has that Beebeeb address.
#[derive(Debug, PartialEq, Eq)]
pub enum ShareFail {
    NotFound,
    Other(Fail),
}

impl ShareFail {
    pub fn words(&self) -> &'static str {
        match self {
            ShareFail::NotFound => "No Beebeeb account uses that address. Ask them to sign up first.",
            ShareFail::Other(f) => f.words(),
        }
    }
}

fn share_fail(e: &PassError) -> ShareFail {
    match e {
        PassError::Transport(TransportError::Http { status: 404, .. }) => ShareFail::NotFound,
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
    (!user.is_empty() && host.contains('.') && !host.starts_with('.') && !host.ends_with('.') && !e.contains(char::is_whitespace))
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
    lock(s).with_parts(|auth, _| block_on(crate_share::members(auth, &vault))).map_err(|e| share_fail(&e))
}

pub fn share_vault(s: &Shared, vault: Uuid, email: &str, role: Role) -> Result<Vec<Member>, ShareFail> {
    let mut sess = lock(s);
    sess.with_parts(|auth, _| block_on(crate_share::invite(auth, &vault, email, role))).map_err(|e| share_fail(&e))?;
    sess.with_parts(|auth, _| block_on(crate_share::members(auth, &vault))).map_err(|e| share_fail(&e))
}

pub fn share_one_item(s: &Shared, vault: Uuid, item: Uuid, email: &str, role: Role) -> Result<(), ShareFail> {
    lock(s)
        .with_parts(|auth, client| block_on(crate_share::share_item(auth, client, &vault, &item, email, role)))
        .map_err(|e| share_fail(&e))
}

pub fn fingerprint(s: &Shared, user_id: &str) -> Result<String, ShareFail> {
    lock(s).with_parts(|auth, _| block_on(crate_share::fingerprint(auth, user_id))).map_err(|e| share_fail(&e))
}

/// Revokes one person from the vault, then reads who is left.
pub fn revoke(s: &Shared, vault: Uuid, user_id: &str) -> Result<Vec<Member>, ShareFail> {
    let mut sess = lock(s);
    sess.with_parts(|auth, _| block_on(crate_share::remove_member(auth, &vault, user_id))).map_err(|e| share_fail(&e))?;
    sess.with_parts(|auth, _| block_on(crate_share::members(auth, &vault))).map_err(|e| share_fail(&e))
}

pub fn incoming(s: &Shared) -> Result<Incoming, ShareFail> {
    let mut sess = lock(s);
    let invites = sess.with_parts(|auth, _| block_on(crate_share::invites(auth))).map_err(|e| share_fail(&e))?;
    let items = sess.with_parts(|auth, _| block_on(crate_share::shared_items(auth))).map_err(|e| share_fail(&e))?;
    Ok(Incoming { invites, items })
}

/// Accept an invite; when the owner has already wrapped the key, finish it in the same go.
pub fn accept(s: &Shared, invite: &Invite) -> Result<Incoming, ShareFail> {
    {
        let mut sess = lock(s);
        match invite.status.as_str() {
            "pending" => {
                sess.with_parts(|auth, _| block_on(crate_share::accept_invite(auth, &invite.id))).map_err(|e| share_fail(&e))?
            }
            "ready" => sess
                .with_parts(|auth, client| block_on(crate_share::finish_invite(auth, client, &invite.id)))
                .map_err(|e| share_fail(&e))?,
            _ => {}
        }
    }
    incoming(s)
}

pub fn leave(s: &Shared, vault: Uuid) -> Result<Incoming, ShareFail> {
    lock(s).with_parts(|auth, _| block_on(crate_share::leave_vault(auth, &vault))).map_err(|e| share_fail(&e))?;
    incoming(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_trimmed_lowercased_and_checked() {
        assert_eq!(clean_email("  Mara@Northwind.Studio "), Some("mara@northwind.studio".into()));
        for bad in ["", "mara", "@x.io", "mara@", "mara@x", "a b@x.io", "mara@.io", "mara@x."] {
            assert_eq!(clean_email(bad), None, "{bad}");
        }
    }

    #[test]
    fn owner_cannot_be_revoked_and_roles_have_words() {
        assert!(!can_revoke(Role::Owner));
        assert!([Role::Manager, Role::Editor, Role::Viewer].into_iter().all(can_revoke));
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
        let e = PassError::Transport(TransportError::Http { status: 404, body: String::new() });
        assert_eq!(share_fail(&e), ShareFail::NotFound);
        let off = PassError::Transport(TransportError::Network("x".into()));
        assert_eq!(share_fail(&off), ShareFail::Other(Fail::NotSaved));
    }
}
