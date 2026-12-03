//! Erase all items: deletes every item (live and in the trash) of one vault this account owns, or of every
//! vault it owns, for good. The vaults themselves stay. Vaults shared with the account are never touched.
//!
//! A synced vault has no bulk delete route: every item is one `DELETE` and one token of the server's
//! `pass_write` limit (300 per user per minute), so the deletes go through the import queue's pacer (270 a
//! minute, shared with imports) and a 429 is waited out, never reported as failed. After [`MAX_REFUSALS`]
//! refusals in a row the rest comes back as `pending` (not deleted; running the erase again finishes it).
//! An offline vault deletes in chunks of [`IMPORT_BATCH`], one store write per chunk.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use beebeeb_pass::api::Role;
use beebeeb_pass::error::{PassError, TransportError};
use beebeeb_pass::transport::AnyTransport;
use uuid::Uuid;

use crate::import_push::{
    IMPORT_BATCH, ImportClock, ImportProgress, MAX_REFUSALS, Pacer, WithClient, rate_limited,
};
use crate::session::{Inner, PassSession, live_items, uuid};
use crate::tools::SkippedItem;
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

/// One delete: (vault, item, title for the report).
pub(crate) type Del = (Uuid, Uuid, String);

/// What an erase would delete.
#[derive(uniffi::Record, Debug)]
pub struct EraseScan {
    /// Items (live and trashed) in the scope.
    pub items: u64,
    /// Vaults in the scope.
    pub vaults: u64,
    /// The scope is synced: the deletes reach the server and every device of the account.
    pub synced: bool,
}

/// What an erase did. Every item of the scan is one of deleted, failed or pending.
#[derive(uniffi::Record, Debug)]
pub struct EraseOutcome {
    pub deleted: u64,
    /// Items the vault refused for good, `label: reason`. Still there.
    pub failed: Vec<SkippedItem>,
    /// Items not deleted because the server kept asking to wait. Still there; erasing again deletes them.
    pub pending: Vec<SkippedItem>,
}

/// The vaults in scope: `vault_id` (which this account must own), or every vault it owns.
fn scope(g: &mut Inner, vault_id: Option<String>) -> R<Vec<Uuid>> {
    let root = Inner::root_in(&g.auth, &g.local)?;
    let listed = block_on(g.client.list_vaults(root))?;
    let owned = listed
        .iter()
        .filter(|v| v.role == Role::Owner)
        .map(|v| v.id);
    match vault_id {
        None => Ok(owned.collect()),
        Some(v) => {
            let id = uuid(&v)?;
            if owned.into_iter().any(|o| o == id) {
                Ok(vec![id])
            } else {
                Err(PassFfiError::msg("not_owner"))
            }
        }
    }
}

/// Every item of `vaults` after a pull, as deletes.
fn collect(g: &mut Inner, vaults: &[Uuid]) -> R<Vec<Del>> {
    let mut out = Vec::new();
    for v in vaults {
        out.extend(
            live_items(&mut g.client, v)?
                .into_iter()
                .map(|(id, i)| (*v, id, i.title)),
        );
    }
    Ok(out)
}

/// The item is not there (any more): deleted elsewhere, which is what the erase wants.
fn gone(e: &PassError) -> bool {
    matches!(
        e,
        PassError::Transport(TransportError::Http { status: 404, .. })
    )
}

#[uniffi::export]
impl PassSession {
    /// Counts what `erase_items` would delete. `vault_id`: one vault this account owns; `None`: every vault
    /// it owns (vaults shared with it are never in scope).
    pub fn erase_scan(&self, vault_id: Option<String>) -> R<EraseScan> {
        let mut g = self.g();
        let vaults = scope(&mut g, vault_id)?;
        let items = collect(&mut g, &vaults)?.len() as u64;
        let synced = !matches!(g.client.transport(), AnyTransport::Local(_));
        Ok(EraseScan {
            items,
            vaults: vaults.len() as u64,
            synced,
        })
    }

    /// Deletes for good every item (live and trashed) of `vault_id` (owned by this account), or of every
    /// vault it owns when `None`. The vaults stay. A synced vault's deletes reach the server and so every
    /// device; they are paced under the server's write limit (about 270 a minute), and `progress` hears
    /// done / total after every delete (and the seconds the server asked to wait). Works offline too.
    pub fn erase_items(
        &self,
        vault_id: Option<String>,
        progress: Arc<dyn ImportProgress>,
    ) -> R<EraseOutcome> {
        let jobs = {
            let mut g = self.g();
            let vaults = scope(&mut g, vault_id)?;
            collect(&mut g, &vaults)?
        };
        Ok(self.delete_queue(jobs, &progress))
    }
}

/// Runs the deletes. The session lock is held per delete (synced) or per chunk (offline), never across a
/// wait.
pub(crate) fn delete_all(
    with_client: &WithClient<'_>,
    jobs: Vec<Del>,
    clock: &dyn ImportClock,
    pacer: &mut Pacer,
    progress: &Arc<dyn ImportProgress>,
) -> EraseOutcome {
    let total = jobs.len() as u64;
    let mut queue: VecDeque<Del> = jobs.into();
    let mut out = EraseOutcome {
        deleted: 0,
        failed: Vec::new(),
        pending: Vec::new(),
    };
    let mut refusals = 0u32;
    let mut remote = false;
    with_client(&mut |c| remote = !matches!(c.transport(), AnyTransport::Local(_)));
    progress.on_progress(0, total, 0);
    while !queue.is_empty() {
        let n = if remote { 1 } else { IMPORT_BATCH }.min(queue.len());
        if remote {
            let wait = pacer.wait_for(clock.now(), 1);
            if !wait.is_zero() {
                clock.sleep(wait);
            }
            pacer.record(clock.now(), 1);
        }
        let mut chunk = Some(queue.drain(..n).collect::<Vec<Del>>());
        let mut wait: Option<u64> = None;
        let mut retry: Vec<Del> = Vec::new();
        with_client(&mut |c| {
            let Some(chunk) = chunk.take() else { return };
            let local = match c.transport() {
                AnyTransport::Local(t) => t.begin_batch().is_ok(),
                _ => false,
            };
            let mut done: Vec<String> = Vec::new();
            let mut it = chunk.into_iter();
            while let Some((v, id, label)) = it.next() {
                match block_on(c.delete_item(&v, &id)) {
                    Ok(_) => done.push(label),
                    Err(e) if gone(&e) => done.push(label),
                    Err(e) => match rate_limited(&e) {
                        Some(secs) => {
                            wait = Some(secs);
                            retry.push((v, id, label));
                            retry.extend(it.by_ref());
                        }
                        None => out.failed.push(SkippedItem {
                            label,
                            reason: e.to_string(),
                        }),
                    },
                }
            }
            let flushed = match (local, c.transport()) {
                (true, AnyTransport::Local(t)) => {
                    block_on(t.commit_batch()).map_err(|e| e.to_string())
                }
                _ => Ok(()),
            };
            match flushed {
                Ok(()) => out.deleted += done.len() as u64,
                // The chunk did not reach the disk: none of it counts as deleted.
                Err(why) => out.failed.extend(done.into_iter().map(|label| SkippedItem {
                    label,
                    reason: why.clone(),
                })),
            }
        });
        let saved = out.deleted + out.failed.len() as u64;
        let Some(secs) = wait else {
            refusals = 0;
            progress.on_progress(saved, total, 0);
            continue;
        };
        for d in retry.into_iter().rev() {
            queue.push_front(d);
        }
        refusals += 1;
        if refusals >= MAX_REFUSALS {
            out.pending = queue
                .drain(..)
                .map(|(_, _, label)| SkippedItem {
                    label,
                    reason: "not deleted yet: the server asked to wait, erase again".into(),
                })
                .collect();
            progress.on_progress(saved, total, 0);
            break;
        }
        progress.on_progress(saved, total, secs);
        clock.sleep(Duration::from_secs(secs));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::{FetchError, HttpBytesReply, HttpFetch, HttpReply, NativeDriver};
    use crate::session::{Client, new_client};
    use std::sync::Mutex;

    /// Virtual time: `sleep` only moves it forward.
    #[derive(Clone, Default)]
    struct Clock(Arc<Mutex<Duration>>);

    impl ImportClock for Clock {
        fn now(&self) -> Duration {
            *self.0.lock().unwrap()
        }
        fn sleep(&self, d: Duration) {
            *self.0.lock().unwrap() += d;
        }
    }

    /// A Pass server's DELETE with the production `pass_write` limit (`limit` per sliding minute).
    struct Server {
        clock: Clock,
        limit: usize,
        st: Mutex<(
            Vec<Duration>,
            usize,
            usize,
            std::collections::HashSet<String>,
        )>,
    }

    impl HttpFetch for Server {
        fn request(
            &self,
            m: String,
            p: String,
            _: Option<String>,
            _: Option<String>,
        ) -> Result<HttpReply, FetchError> {
            assert_eq!(m, "DELETE", "{p}");
            let now = self.clock.now();
            let mut st = self.st.lock().unwrap();
            st.0.retain(|t| now < *t + Duration::from_secs(60));
            if st.0.len() >= self.limit {
                st.2 += 1;
                return Ok(HttpReply {
                    status: 429,
                    body: r#"{"error":"rate_limited","retry_after":60,"scope":"pass_write"}"#
                        .into(),
                });
            }
            st.0.push(now);
            let id = p
                .split('?')
                .next()
                .unwrap()
                .rsplit('/')
                .next()
                .unwrap()
                .to_string();
            if !st.3.insert(id) {
                return Ok(HttpReply {
                    status: 404,
                    body: r#"{"error":"not_found"}"#.into(),
                });
            }
            st.1 += 1;
            Ok(HttpReply {
                status: 200,
                body: format!(r#"{{"revision":{}}}"#, st.1),
            })
        }
        fn request_with_headers(
            &self,
            m: String,
            p: String,
            b: Option<String>,
            t: Option<String>,
            _: std::collections::HashMap<String, String>,
        ) -> Result<HttpReply, FetchError> {
            self.request(m, p, b, t)
        }
        fn request_bytes(
            &self,
            _: String,
            _: String,
            _: Option<Vec<u8>>,
            _: Option<String>,
            _: Option<String>,
        ) -> Result<HttpBytesReply, FetchError> {
            unreachable!()
        }
    }

    struct Seen(Mutex<Vec<(u64, u64, u64)>>);

    impl ImportProgress for Seen {
        fn on_progress(&self, a: u64, b: u64, c: u64) {
            self.0.lock().unwrap().push((a, b, c));
        }
    }

    fn run(limit: usize, n: usize) -> (EraseOutcome, Arc<Server>, Duration, Arc<Seen>) {
        let clock = Clock::default();
        let server = Arc::new(Server {
            clock: clock.clone(),
            limit,
            st: Mutex::new(Default::default()),
        });
        let client: Mutex<Client> = Mutex::new(new_client(&NativeDriver::new(server.clone())));
        let with = |f: &mut dyn FnMut(&mut Client)| f(&mut client.lock().unwrap());
        let vault = Uuid::new_v4();
        let jobs: Vec<Del> = (0..n)
            .map(|i| (vault, Uuid::new_v4(), format!("Item {i}")))
            .collect();
        // One item already deleted elsewhere: it counts as deleted.
        server.st.lock().unwrap().3.insert(jobs[0].1.to_string());
        let seen = Arc::new(Seen(Mutex::new(Vec::new())));
        let p: Arc<dyn ImportProgress> = seen.clone();
        let out = delete_all(&with, jobs, &clock, &mut Pacer::new(), &p);
        (out, server, clock.now(), seen)
    }

    #[test]
    fn a_thousand_deletes_are_paced_under_the_write_limit() {
        let (out, server, took, seen) = run(300, 1000);
        assert_eq!(
            (out.deleted, out.failed.len(), out.pending.len()),
            (1000, 0, 0)
        );
        let st = server.st.lock().unwrap();
        assert_eq!((st.1, st.2), (999, 0), "999 deleted here, none refused");
        assert!(took >= Duration::from_secs(180), "{took:?}");
        assert_eq!(seen.0.lock().unwrap().last(), Some(&(1000, 1000, 0)));
    }

    #[test]
    fn a_tighter_limit_is_waited_out_and_nothing_is_lost() {
        let (out, server, _, seen) = run(100, 400);
        assert_eq!(
            (out.deleted, out.failed.len(), out.pending.len()),
            (400, 0, 0)
        );
        assert!(server.st.lock().unwrap().2 > 0, "the server did refuse");
        assert!(seen.0.lock().unwrap().iter().any(|(_, _, w)| *w == 60));
    }

    #[test]
    fn a_server_that_keeps_refusing_leaves_the_rest_pending() {
        let (out, _, _, _) = run(0, 50);
        assert_eq!(
            (out.deleted, out.failed.len(), out.pending.len()),
            (0, 0, 50)
        );
    }
}
