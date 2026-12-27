//! The "Beebeeb Pass" entry through Turn on sync ([`crate::upgrade`]): what of a local entry goes into the account's, which
//! one is copied as an entry of its own, and the proof that nothing of it is only in the local vault.
//!
//! Rule: an entry is taken up in another one only when it holds nothing besides 12 words, account fields and sealed blocks
//! that the other one lacks. Everything else is copied whole; the account then has two entries.
use std::collections::HashSet;

use beebeeb_core::product_keys::ProductKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::api::PassTransport;
use crate::cache::PassCache;
use crate::entry_move::{Tested, same_root};
use crate::entry_seal::{SEALED, blocks, keep_blocks};
use crate::error::PassError;
use crate::model::{
    AccountEntry, F_API, F_EMAIL, F_PASSWORD, F_USER, Field, FieldKind, Item, KeyEntryUpdate,
    add_earlier_words, all_key_entry_words, is_key_entry_field, kept_words, key_entry_identity,
    key_entry_words, merge_key_entry, set_key_entry_words,
};
use crate::sync::SyncClient;
use crate::upgrade::{LocalItem, better, hex, same_file};

/// What the fields of another account are called in this account's entry.
const EARLIER_FIELDS: [(&str, &str); 4] = [
    (F_EMAIL, "Earlier email"),
    (F_PASSWORD, EARLIER_PASSWORD),
    (F_API, "Earlier server"),
    (F_USER, "Earlier user ID"),
];
const EARLIER_PASSWORD: &str = "Earlier password";

/// Whose account an upgrade goes into, as tags under its root, so [`crate::upgrade::Journal`] keeps no plaintext. The run and
/// the check ask the same one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Who {
    user: Option<String>,
    email: Option<String>,
}

impl Who {
    /// An empty `user_id` or `email` (an older server) is not known.
    pub(crate) fn of(account_root: &ProductKey, user_id: &str, email: &str) -> Self {
        let tag = |v: &str| {
            let v = v.trim().to_ascii_lowercase();
            let mut h = Sha256::new();
            h.update(b"beebeeb-pass-upgrade-who-v1");
            h.update(account_root.as_bytes());
            h.update(v.as_bytes());
            (!v.is_empty()).then(|| hex(&h.finalize()[..16]))
        };
        Self {
            user: tag(user_id),
            email: tag(email),
        }
    }

    /// The entry names an account, and it is not this one: by user id, or by email when one has no user id.
    fn is_not(&self, account_root: &ProductKey, item: &Item) -> bool {
        let (user, email) = key_entry_identity(item);
        let named = Self::of(
            account_root,
            user.unwrap_or_default(),
            email.unwrap_or_default(),
        );
        let differ = |a: &Option<String>, b: &Option<String>| Some(a.as_ref()? != b.as_ref()?);
        differ(&self.user, &named.user)
            .or_else(|| differ(&self.email, &named.email))
            .unwrap_or(false)
    }
}

/// The words of a local entry that the account must have before the local vault may go: they may be the only copy. Not the
/// local vault's own, when the account has another master key: they open nothing there.
fn words_to_keep(
    item: &Item,
    local_root: &ProductKey,
    account_root: &ProductKey,
    tested: &mut Tested,
) -> Result<Vec<Zeroizing<String>>, PassError> {
    let mut words = all_key_entry_words(item);
    if !same_root(local_root, account_root) {
        let mut keep = Vec::with_capacity(words.len());
        for w in words {
            if !tested.opens(&w, local_root)? {
                keep.push(w);
            }
        }
        words = keep;
    }
    Ok(words)
}

fn passwords(item: &Item) -> impl Iterator<Item = &str> {
    item.fields
        .iter()
        .filter(|f| f.name == F_PASSWORD && !f.value.is_empty())
        .map(|f| f.value.as_str())
}

/// Both name an account, and not the same one: by user id, or by email when one has no user id.
fn other_account(a: &Item, b: &Item) -> bool {
    let ((user_a, email_a), (user_b, email_b)) = (key_entry_identity(a), key_entry_identity(b));
    let differ =
        |a: Option<&str>, b: Option<&str>| Some(!a?.trim().eq_ignore_ascii_case(b?.trim()));
    differ(user_a, user_b)
        .or_else(|| differ(email_a, email_b))
        .unwrap_or(false)
}

/// Whether `mine` holds something `theirs` lacks besides 12 words, account fields and blocks: notes, a field of the
/// person's own, a website, a one-time code, a passkey, an expiry date, a file (always), or a password that `theirs` has
/// with another value or that is of another account. `None`: whatever it holds counts.
pub(crate) fn has_more(mine: &Item, theirs: Option<&Item>) -> bool {
    let in_sections = |i: &Item, f: &Field| {
        let mut all = i.sections.iter().flat_map(|s| &s.fields);
        all.any(|x| x.name == f.name && x.value == f.value)
    };
    let in_fields = |i: &Item, f: &Field| {
        let mut all = i.fields.iter();
        all.any(|x| x.name == f.name && x.value == f.value)
    };
    let lacks = |yes: bool, same: &dyn Fn(&Item) -> bool| yes && !theirs.is_some_and(same);
    let own_field = mine.fields.iter().any(|f| {
        lacks(!f.value.is_empty() && !is_known(&f.name), &|t| {
            in_fields(t, f)
        })
    });
    let section_field = mine
        .sections
        .iter()
        .flat_map(|s| &s.fields)
        .any(|f| lacks(!f.value.is_empty(), &|t| in_sections(t, f)));
    // One password fits where there is none, unless that entry is of another account.
    let other_password = passwords(mine).enumerate().any(|(n, p)| {
        !theirs.is_some_and(|t| {
            let free = n == 0 && passwords(t).next().is_none() && !other_account(mine, t);
            free || passwords(t).any(|q| q == p)
        })
    });
    own_field
        || section_field
        || other_password
        || !mine.attachments.is_empty()
        || lacks(!mine.notes.trim().is_empty(), &|t| t.notes == mine.notes)
        || lacks(mine.totp.is_some(), &|t| t.totp == mine.totp)
        || lacks(mine.expires.is_some(), &|t| t.expires == mine.expires)
        || mine
            .urls
            .iter()
            .any(|u| lacks(!u.trim().is_empty(), &|t| t.urls.contains(u)))
        || mine
            .passkeys
            .iter()
            .any(|p| lacks(true, &|t| t.passkeys.contains(p)))
        || mine
            .extra
            .iter()
            .filter(|(k, _)| *k != SEALED)
            .any(|(k, v)| lacks(true, &|t| t.extra.get(k) == Some(v)))
}

/// A field that is compared by what it means: words, and those of an account. Not an earlier password: a person may miss it.
fn is_known(name: &str) -> bool {
    let earlier = EARLIER_FIELDS.iter().map(|(_, e)| *e);
    is_key_entry_field(name)
        || earlier
            .filter(|e| *e != EARLIER_PASSWORD)
            .any(|e| e == name)
}

/// It holds the words of the local vault's own key and nothing else to keep: that vault goes, and they open nothing after it.
/// Asked of an entry as [`entries_for_account`] made it.
pub(crate) fn only_local(
    item: &Item,
    local_root: &ProductKey,
    account_root: &ProductKey,
    tested: &mut Tested,
) -> Result<bool, PassError> {
    Ok(key_entry_words(item).is_some()
        && blocks(item).is_empty()
        && !has_more(item, None)
        && words_to_keep(item, local_root, account_root, tested)?.is_empty())
}

/// Local entries as the account gets them: opened with the account's key too, with the words of the account as their own, the
/// others as earlier ones, and without what [`words_to_keep`] leaves out. In one that names another account than `who` the
/// fields of that account are called earlier ones; not known: they keep their names. Everything else on it stays. One that is [`only_local`] is left as it is.
pub(crate) fn entries_for_account<R: PassTransport, RC: PassCache>(
    remote: &SyncClient<R, RC>,
    items: &mut [LocalItem],
    local_root: &ProductKey,
    account_root: &ProductKey,
    who: Option<&Who>,
    tested: &mut Tested,
) -> Result<(), PassError> {
    let one_root = same_root(local_root, account_root);
    for l in items.iter_mut().filter(|l| l.item.is_key_entry()) {
        remote.opened_entry(&mut l.item);
        if only_local(&l.item, local_root, account_root, tested)? {
            continue;
        }
        let keep = words_to_keep(&l.item, local_root, account_root, tested)?;
        let mut own = None;
        for w in &keep {
            if tested.opens(w, account_root)? {
                own = Some(w);
                break;
            }
        }
        let is_own = key_entry_words(&l.item).map(|w| kept_words(&w)).as_ref() == own;
        if !is_own || keep != all_key_entry_words(&l.item) {
            set_key_entry_words(&mut l.item, own.map(|w| w.as_str()), &keep);
        }
        let other = who.is_some_and(|w| w.is_not(account_root, &l.item));
        if own.is_none() && !one_root && other {
            for f in &mut l.item.fields {
                if let Some((_, earlier)) = EARLIER_FIELDS.iter().find(|(n, _)| *n == f.name) {
                    f.name = (*earlier).into();
                    if f.name == EARLIER_PASSWORD {
                        f.kind = FieldKind::Hidden;
                    }
                }
            }
        }
        l.item.trashed = None;
    }
    Ok(())
}

/// Takes `from` up in the entry `into`; `false`, with nothing changed, when it has more than that one can take. Words and
/// blocks are never removed; the account fields and the password only where `into` lacks them.
pub(crate) fn fold_into(into: &mut Item, from: &Item, one_root: bool) -> bool {
    if has_more(from, Some(into)) {
        return false;
    }
    let at = from.updated.max(into.updated);
    if one_root
        && AccountEntry::from_item(into).is_none()
        && !other_account(from, into)
        && let Some(account) = AccountEntry::from_item(from)
    {
        merge_key_entry(into, &KeyEntryUpdate::account(&account), at);
    }
    if passwords(into).next().is_none()
        && let Some(p) = passwords(from).next()
    {
        let up = KeyEntryUpdate {
            password: Some(p),
            ..Default::default()
        };
        merge_key_entry(into, &up, at);
    }
    if key_entry_words(into).is_none()
        && let Some(own) = key_entry_words(from)
    {
        let up = KeyEntryUpdate {
            words: Some(&own),
            ..Default::default()
        };
        merge_key_entry(into, &up, at);
    }
    let mut changed = false;
    for w in all_key_entry_words(from) {
        changed |= add_earlier_words(into, &w);
    }
    changed |= keep_blocks(into, &blocks(from));
    if changed {
        into.updated = at;
    }
    true
}

/// With more than one key entry left to copy, the best one takes up the others where it can ([`fold_into`]), and those count
/// as folded.
pub(crate) fn join_key_entries(
    items: &mut [LocalItem],
    folded: &mut HashSet<(Uuid, Uuid)>,
    one_root: bool,
) {
    let left = |l: &LocalItem| l.item.is_key_entry() && !folded.contains(&(l.vault, l.id));
    let left: Vec<usize> = (0..items.len()).filter(|n| left(&items[*n])).collect();
    let Some(best) = left.iter().copied().reduce(|b, n| {
        if better(&items[n].item, &items[b].item) {
            n
        } else {
            b
        }
    }) else {
        return;
    };
    let mut one = items[best].item.clone();
    for l in left.iter().filter(|n| **n != best).map(|n| &items[*n]) {
        if fold_into(&mut one, &l.item, one_root) {
            folded.insert((l.vault, l.id));
        }
    }
    items[best].item = one;
}

/// Where the account has what a local entry holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Proof {
    Missing,
    /// It has nothing for the account.
    NotNeeded,
    /// In this one of the account's entries. Its files still have to be read.
    In(usize),
}

/// Looks for what `mine`, as [`entries_for_account`] made it, holds in the account's entries: every word of
/// [`words_to_keep`] and every block in any of them, and all the rest in one. An entry in the Trash proves nothing.
pub(crate) fn entry_proven(
    mine: &Item,
    theirs: &[&Item],
    local_root: &ProductKey,
    account_root: &ProductKey,
    tested: &mut Tested,
) -> Result<Proof, PassError> {
    if only_local(mine, local_root, account_root, tested)? {
        return Ok(Proof::NotNeeded);
    }
    let words = words_to_keep(mine, local_root, account_root, tested)?;
    let live = || theirs.iter().filter(|t| t.trashed.is_none());
    let held: Vec<_> = live().flat_map(|t| all_key_entry_words(t)).collect();
    let there: Vec<_> = live().flat_map(|t| blocks(t)).collect();
    if !words.iter().all(|w| held.contains(w)) || !blocks(mine).iter().all(|b| there.contains(b)) {
        return Ok(Proof::Missing);
    }
    let one_root = same_root(local_root, account_root);
    let account = |i: &Item| AccountEntry::from_item(i).is_some();
    let mut rest = mine.clone();
    let files = std::mem::take(&mut rest.attachments);
    let found = theirs.iter().position(|t| {
        t.trashed.is_none()
            && !has_more(&rest, Some(t))
            && passwords(mine).all(|p| passwords(t).any(|q| q == p))
            && (!one_root || !account(mine) || account(t))
            && files
                .iter()
                .all(|a| t.attachments.iter().any(|b| same_file(a, b)))
    });
    Ok(found.map_or(Proof::Missing, Proof::In))
}
