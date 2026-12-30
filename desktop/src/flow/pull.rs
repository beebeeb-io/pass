//! Reading the server beside the session: short listings for the vaults shown, applied under the session's lock.

use std::sync::PoisonError;

use beebeeb_pass::api::{ItemsResponse, PassTransport, VaultList, VaultRow};
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::error::{PassError, TransportError};
use beebeeb_pass::http::HttpTransport;
use uuid::Uuid;

use crate::flow::Shared;
use crate::net::{Net, block_on};
use crate::session::now_ms;

/// What a read beside the session found.
pub enum Read {
    /// Nothing new: the vaults are as they were.
    Same,
    /// Something changed in a vault (and was applied to the session's cache).
    New,
    /// The list itself has to be read again (`load_online`): a vault vanished, appeared, or changed its key.
    LongWay,
    /// The server could not be asked (offline or refused), and nothing was applied.
    Away(PassError),
    /// The session was locked. Nothing was applied.
    Over,
}

/// Ask the server for what changed in the selected vaults without holding the session during the requests, then apply
/// the answers to the session's cache. `wanted`: these vaults, or all rows when `None`. `list`: also read the vault
/// list in the first round and, when it still matches the rows here, settle the plan/sync state.
pub fn read_beside(s: &Shared, wanted: Option<&[Uuid]>, list: bool) -> Read {
    // Take the session: check that it is unlocked and copy out what the requests need. Let it go before asking.
    let (net, since): (Net, Vec<(Uuid, u64)>) = {
        let sess = s.lock().unwrap_or_else(PoisonError::into_inner);
        if !sess.auth.is_unlocked() {
            return Read::Over;
        }
        let net = sess.until_lock();
        let cache = sess.sync.cache();
        let since = sess
            .rows
            .iter()
            .filter(|r| match wanted {
                Some(w) => w.contains(&r.id),
                None => true,
            })
            .map(|r| (r.id, cache.vault_revision(&r.id).unwrap_or(0)))
            .collect();
        (net, since)
    };

    // Ask without the session: at most four requests at a time, the vault list in the same first round.
    let listed: std::sync::Mutex<Option<Result<VaultList, TransportError>>> = std::sync::Mutex::new(None);
    #[allow(clippy::type_complexity)]
    let answers: std::sync::Mutex<Vec<(Uuid, u64, Result<ItemsResponse, TransportError>)>> =
        std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        if list {
            let net = net.clone();
            let listed = &listed;
            scope.spawn(move || {
                let r = block_on(HttpTransport(net).list_vaults());
                *listed.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
            });
        }
        for chunk in since.chunks(4) {
            let net = net.clone();
            let answers = &answers;
            scope.spawn(move || {
                let mut got = Vec::new();
                for &(id, rev) in chunk {
                    let r = block_on(HttpTransport(net.clone()).list_items(&id, rev));
                    got.push((id, rev, r));
                }
                answers
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend(got);
            });
        }
    });

    // Take the session again to apply the answers.
    let mut sess = s.lock().unwrap_or_else(PoisonError::into_inner);
    if !sess.auth.is_unlocked() {
        return Read::Over;
    }
    if since.iter().any(|(id, _)| sess.sync.vault_key(id).is_none()) {
        return Read::Over;
    }

    let classify = |e: PassError, applied: bool| -> Read {
        if e.plan_refusal().is_none()
            && matches!(
                &e,
                PassError::Transport(TransportError::Http {
                    status: 403 | 404,
                    ..
                }) | PassError::UnknownVault(_)
            )
        {
            Read::LongWay
        } else if applied {
            Read::New
        } else {
            Read::Away(e)
        }
    };

    let mut applied = false;
    let mut new = false;
    let answers = answers.into_inner().unwrap_or_else(PoisonError::into_inner);
    for (id, since_rev, ans) in answers {
        let resp = match ans {
            Ok(r) => r,
            Err(te) => return classify(PassError::Transport(te), applied),
        };
        let cached = sess.sync.cache().vault_revision(&id).unwrap_or(0);
        if cached != since_rev {
            // Saved or synced here meanwhile: pull this vault only when the answer is newer than what is cached.
            if resp.revision > cached {
                match block_on(sess.sync.pull(&id)) {
                    Ok(r) => {
                        if !r.updated.is_empty() || !r.deleted.is_empty() {
                            new = true;
                        }
                        applied = true;
                    }
                    Err(e) => return classify(e, applied),
                }
            }
            continue;
        }
        let more = match sess.sync.says_more(&id, &resp) {
            Ok(m) => m,
            Err(e) => return classify(e, applied),
        };
        new |= more;
        if let Err(e) = sess.sync.apply_pull(&id, since_rev, resp) {
            return classify(e, applied);
        }
        applied = true;
    }

    if list {
        let got = listed.into_inner().unwrap_or_else(PoisonError::into_inner);
        let listed = match got {
            Some(Ok(l)) => l,
            Some(Err(te)) => return classify(PassError::Transport(te), applied),
            None => return Read::LongWay,
        };
        if listed.vaults.is_empty() || !same_rows(&sess.rows, &listed.vaults) {
            return Read::LongWay;
        }
        sess.settle_entries();
        sess.sync.set_last_synced(now_ms());
        sess.online.set(true);
    }

    if new { Read::New } else { Read::Same }
}

/// The server's list matches the rows here in ids and in the fields that decide what a session may open.
fn same_rows(a: &[VaultRow], b: &[VaultRow]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().all(|r| {
        b.iter().any(|o| {
            o.id == r.id
                && o.role == r.role
                && o.wrapped_key == r.wrapped_key
                && o.encrypted_meta == r.encrypted_meta
                && o.travel_safe == r.travel_safe
        })
    })
}
