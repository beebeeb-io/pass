//! Writes the own "Beebeeb Pass" entries in the form of [`crate::entry_seal`], and names their words by what they open:
//! the 12 words of this master key are called "Master key", all others "Earlier master key".
use beebeeb_core::CoreError;
use beebeeb_core::product_keys::{Product, ProductKey, derive_product_key};
use beebeeb_core::recovery::recover_from_phrase;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::api::PassTransport;
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::entry_seal::has_secrets;
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;
use crate::model::{
    Item, all_key_entry_words, count_own_words, kept_words, key_entry_identity, key_entry_open,
    key_entry_words, normalize_words, set_key_entry_words,
};
use crate::share::{has_others, own_user_id};
use crate::sync::{Seen, SyncClient};

/// Off: every app opens, carries and writes the form, and leaves an entry that is not in it alone.
pub const MOVE_BY_ITSELF: bool = true;

/// How often one entry is read again after another device wrote it first.
const READ_AGAIN: usize = 3;

#[derive(Default)]
pub struct Sealed {
    /// Vault, item, new revision.
    pub done: Vec<(Uuid, Uuid, u64)>,
    /// Own entries that still are to be written, and vaults that could not be read.
    pub left: u32,
    /// Why, of the last one left.
    pub last: Option<PassError>,
}

impl Sealed {
    fn missed(&mut self, count: u32, why: PassError) {
        self.left += count;
        self.last = Some(why);
    }
}

/// What 12 words open, each asked once: the derivation takes 256 MiB and about a second.
#[derive(Default)]
pub(crate) struct Tested(Vec<(Zeroizing<String>, Option<ProductKey>)>);

impl Tested {
    /// Whether these 12 words open `root`. `Ok(false)` only for words that do not; a derivation that could not run is an
    /// error, never "no".
    pub(crate) fn opens(&mut self, words: &str, root: &ProductKey) -> Result<bool, PassError> {
        let words = normalize_words(words);
        let at = match self.0.iter().position(|(w, _)| *w == words) {
            Some(at) => at,
            None => {
                let failed = |e: CoreError| PassError::Encrypt(e.to_string());
                let opens = match recover_from_phrase(&words) {
                    Ok(master) => Some(derive_product_key(&master, Product::Pass).map_err(failed)?),
                    Err(CoreError::InvalidRecoveryPhrase) => None,
                    Err(e) => return Err(failed(e)),
                };
                self.0.push((words, opens));
                self.0.len() - 1
            }
        };
        Ok(self.0[at].1.as_ref().is_some_and(|r| same_root(r, root)))
    }
}

pub(crate) fn same_root(a: &ProductKey, b: &ProductKey) -> bool {
    let pairs = a.as_bytes().iter().zip(b.as_bytes());
    pairs.fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// [`Tested::opens`] for one question.
pub(crate) fn words_test(words: &str, root: &ProductKey) -> Result<bool, PassError> {
    Tested::default().opens(words, root)
}

/// Whose words an entry holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Named {
    Own,
    Other,
    NoWords,
}

/// Own words are called "Master key", all others "Earlier master key", the same words once. Nothing changes when the names
/// are right already.
pub(crate) fn name_words(
    item: &mut Item,
    root: &ProductKey,
    tested: &mut Tested,
) -> Result<Named, PassError> {
    let all = all_key_entry_words(item);
    if all.is_empty() {
        return Ok(Named::NoWords);
    }
    let mut own = None;
    for w in &all {
        if tested.opens(w, root)? {
            own = Some(w);
            break;
        }
    }
    let called = key_entry_words(item).map(|w| kept_words(&w));
    let once = (1..all.len()).all(|n| !all[..n].contains(&all[n]));
    // `all` has every "Master key" first, so a second one would stand before the earlier ones.
    let single = count_own_words(item) <= 1;
    if !(once && single && called.as_ref() == own) {
        set_key_entry_words(item, own.map(|w| w.as_str()), &all);
    }
    Ok(if own.is_some() {
        Named::Own
    } else {
        Named::Other
    })
}

/// Writes every entry that is marked ([`SyncClient::to_seal`]) in its own envelope, out of the Trash, with its words named.
///
/// `vaults`: owned ones only. `all`: pull each of them first; false: only those with a mark, so no request when there are
/// none. `auth: None` = offline vault. Never fails as a call.
pub async fn seal_open_entries<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: Option<&AuthSession<D>>,
    client: &mut SyncClient<T, C>,
    root: &ProductKey,
    vaults: &[Uuid],
    all: bool,
) -> Sealed {
    let mut out = Sealed::default();
    let mut tested = Tested::default();
    for vault in vaults {
        let unknown = client
            .to_seal(vault)
            .iter()
            .any(|(_, s)| *s == Seen::Unknown);
        if (all || unknown)
            && let Err(e) = read_again(client, vault, unknown).await
        {
            out.missed(1, e);
            continue;
        }
        let marks = client.to_seal(vault);
        if marks.is_empty() {
            continue;
        }
        let others = match auth {
            Some(auth) => match has_others(auth, vault).await {
                Ok(yes) => yes.then_some(auth),
                Err(e) => {
                    let open = marks.iter().filter(|(_, s)| *s != Seen::Trashed);
                    out.missed(open.count() as u32, e);
                    continue;
                }
            },
            None => None,
        };
        for (id, _) in marks {
            match seal_one(others, client, root, vault, &id, &mut tested).await {
                Ok(Some(revision)) => out.done.push((*vault, id, revision)),
                Ok(None) => {}
                Err(e) => {
                    let trashed = client.seen(vault, &id) == Some(Seen::Trashed);
                    out.missed(!trashed as u32, e);
                }
            }
        }
    }
    out
}

/// Before a person's save of `id`: an entry of an own vault that still is to be looked at is tested and written first, as
/// [`seal_open_entries`] does. `Some`: its new revision. `None`, with no request, for any other item. An error: it could not be
/// done, and the save would be refused.
pub async fn settle_entry<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: Option<&AuthSession<D>>,
    client: &mut SyncClient<T, C>,
    root: &ProductKey,
    vault: &Uuid,
    id: &Uuid,
) -> Result<Option<u64>, PassError> {
    if !client.is_untested(vault, id) || client.is_received(vault) {
        return Ok(None);
    }
    let sealed = seal_open_entries(auth, client, root, &[*vault], false).await;
    if client.is_untested(vault, id) {
        return Err(sealed.last.unwrap_or_else(key_entry_open));
    }
    let written = sealed.done.iter().find(|(_, i, _)| i == id);
    Ok(written.map(|(_, _, revision)| *revision))
}

/// Pulls the vault; `whole`: all of it, not only what changed since.
async fn read_again<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    vault: &Uuid,
    whole: bool,
) -> Result<(), PassError> {
    let held = client.cache().vault_revision(vault)?;
    if whole {
        client.cache_mut().set_vault_revision(vault, 0)?;
    }
    if let Err(e) = client.pull(vault).await {
        // Nothing was read: the items held still count as the copy they were.
        client.cache_mut().set_vault_revision(vault, held)?;
        return Err(e);
    }
    if whole {
        // Every live row was read, so what is still not known is no longer there.
        for (id, seen) in client.to_seal(vault) {
            if seen == Seen::Unknown {
                client.mark(vault, &id, None);
            }
        }
    }
    Ok(())
}

/// Whether the entry is this account's, in a vault that others are in: it may be the entry of a former owner. Its words say
/// so, or the user id in it. `sealed`: nothing stood readable, so a secret in it came out of a block of this master key.
async fn is_ours<D: HttpDriver>(
    auth: &AuthSession<D>,
    item: &Item,
    sealed: bool,
    root: &ProductKey,
    tested: &mut Tested,
) -> Result<bool, PassError> {
    if sealed && has_secrets(item) {
        return Ok(true);
    }
    if name_words(&mut item.clone(), root, tested)? == Named::Own {
        return Ok(true);
    }
    match key_entry_identity(item).0 {
        Some(id) => Ok(own_user_id(auth).await?.eq_ignore_ascii_case(id.trim())),
        None => Ok(false),
    }
}

/// `others`: the session, for a vault that others are in. `None`: there was nothing to write (any more), or it is not ours.
async fn seal_one<D: HttpDriver, T: PassTransport, C: PassCache>(
    others: Option<&AuthSession<D>>,
    client: &mut SyncClient<T, C>,
    root: &ProductKey,
    vault: &Uuid,
    id: &Uuid,
    tested: &mut Tested,
) -> Result<Option<u64>, PassError> {
    let mut tries = 0;
    loop {
        let Some(seen) = client.seen(vault, id).filter(|s| *s != Seen::NotOurs) else {
            return Ok(None);
        };
        let held = client.cache().get_item(vault, id)?.map(|c| c.revision);
        let read = match held {
            Some(revision) => client.item_at(vault, id, revision).await,
            // The host holds the items itself and dropped this one here.
            None => Err(TransportError::Conflict {
                current_revision: 0,
            }
            .into()),
        };
        let written = match (read, held) {
            (Ok(mut item), Some(revision)) if item.is_key_entry() => {
                if let Some(auth) = others
                    && !is_ours(auth, &item, seen == Seen::Trashed, root, tested).await?
                {
                    client.mark(vault, id, Some((Seen::NotOurs, revision)));
                    return Ok(None);
                }
                if seen != Seen::Trashed {
                    name_words(&mut item, root, tested)?;
                }
                item.trashed = None;
                let put = client.put_tested(vault, id, &item, revision).await;
                put.map(|rev| (rev, item))
            }
            // Gone, or no entry any more.
            (Ok(_) | Err(PassError::Format(_)), _) => {
                client.mark(vault, id, None);
                return Ok(None);
            }
            (Err(e), _) => Err(e),
        };
        match written {
            Ok((revision, item)) => {
                client.bulk_saved(vault, id, item, revision)?;
                return Ok(Some(revision));
            }
            // Another device wrote it first.
            Err(PassError::Transport(TransportError::Conflict { .. })) if tries < READ_AGAIN => {
                tries += 1;
                read_again(client, vault, held.is_none() || tries > 1).await?;
                if client.cache().get_item(vault, id)?.is_none() {
                    client.mark(vault, id, None);
                }
            }
            Err(e) => return Err(e),
        }
    }
}
