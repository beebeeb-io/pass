//! Erase all items: deletes every item (live and in the trash) of one vault this account owns, or of every
//! vault it owns, for good. The vaults themselves stay. Vaults shared with the account are never touched.
//!
//! A synced vault deletes through `POST .../items/bulk-delete`: up to [`BULK_DELETE_MAX_IDS`] ids of one
//! vault per call, one call is one token of the server's `pass_write` limit (300 per user per minute), so
//! 1000 items are five calls. The calls go through the import queue's pacer (270 tokens a minute, shared
//! with imports) and a 429 is waited out, never reported as failed; a 5xx or a dropped connection is
//! resent after a short wait (the server commits nothing on a 5xx, and an id that did land answers
//! `not_found`, which counts as deleted). A server without the route (404/405) gets the old path for the
//! rest of the run: one paced `DELETE` per item. After [`MAX_REFUSALS`] refusals in a row the rest comes
//! back as `pending` (not deleted; running the erase again finishes it). An offline vault deletes in
//! chunks of [`IMPORT_BATCH`], one store write per chunk.
//!
//! The Trash screen's Restore and Delete for good live here too: a clean-up or a merge trashes many items at once,
//! so taking them out again goes through the same paced queues.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use beebeeb_pass::api::{BULK_DELETE_MAX_IDS, Role};
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::error::{PassError, TransportError};
use beebeeb_pass::model::Item;
use beebeeb_pass::transport::AnyTransport;
use uuid::Uuid;

use crate::import_push::{
    IMPORT_BATCH, ImportClock, ImportProgress, MAX_REFUSALS, Pacer, WithClient, rate_limited,
};
use crate::key_entry::settle;
use crate::session::{Client, Inner, PassSession, all_items, live_items, uuid};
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
    let listed = block_on(g.client.list_vaults_live(root))?;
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

/// What a restore from the trash did. Every item asked for that was in the trash is one of these.
#[derive(uniffi::Record, Debug)]
pub struct TrashRestoreOutcome {
    pub restored: u64,
    pub failed: Vec<SkippedItem>,
    /// Not restored because the server kept asking to wait. Still in the trash; restoring again finishes it.
    pub pending: Vec<SkippedItem>,
}

/// Those of `items` that are in the trash and in `item_ids`.
fn in_trash(items: Vec<(Uuid, Item)>, item_ids: &[String]) -> R<Vec<(Uuid, Item)>> {
    let want = item_ids
        .iter()
        .map(|i| uuid(i))
        .collect::<R<HashSet<Uuid>>>()?;
    Ok(items
        .into_iter()
        .filter(|(id, i)| i.trashed.is_some() && want.contains(id))
        .collect())
}

/// Each Beebeeb Pass entry of `wanted` that was not looked at yet is written in its own envelope first, else its restore would
/// be refused. That takes an own one out of the trash. Answers what still is to be restored, and how many are out already; one
/// that could not be written goes in `failed`.
fn settle_wanted(
    g: &mut Inner,
    vid: &Uuid,
    wanted: Vec<(Uuid, Item)>,
    failed: &mut Vec<SkippedItem>,
) -> R<(Vec<(Uuid, Item)>, u64)> {
    let (mut rest, mut out) = (Vec::with_capacity(wanted.len()), 0);
    for (id, item) in wanted {
        if !item.is_key_entry() {
            rest.push((id, item));
            continue;
        }
        if let Err(e) = settle(g, vid, &id) {
            failed.push(SkippedItem {
                label: item.title,
                reason: e.to_string(),
                kept: false,
            });
            continue;
        }
        let now = g
            .client
            .cache()
            .get_item(vid, &id)?
            .map_or(item, |c| c.item);
        if now.trashed.is_none() {
            out += 1;
        } else {
            rest.push((id, now));
        }
    }
    Ok((rest, out))
}

#[uniffi::export]
impl PassSession {
    /// Takes `item_ids` of one vault out of the trash, each as it was. Items that are not in the trash (any more)
    /// are left alone. A Beebeeb Pass entry that was not looked at yet is written in its own envelope first, which takes it out
    /// of the trash. Paced as an import; works offline too.
    pub fn trash_restore(
        &self,
        vault_id: String,
        item_ids: Vec<String>,
        progress: Arc<dyn ImportProgress>,
    ) -> R<TrashRestoreOutcome> {
        let vid = uuid(&vault_id)?;
        // With the Beebeeb Pass entry: another device may have put it in the trash.
        let (mut failed, mut out) = (Vec::new(), 0);
        let mut wanted;
        let planned;
        {
            let mut g = self.g();
            planned = g.locks;
            wanted = in_trash(all_items(&mut g.client, &vid)?, &item_ids)?;
            if wanted.iter().any(|(_, i)| i.is_key_entry()) {
                (wanted, out) = settle_wanted(&mut g, &vid, wanted, &mut failed)?;
            }
        }
        let jobs = wanted
            .into_iter()
            .map(|(id, mut item)| {
                item.trashed = None;
                (id, item, true)
            })
            .collect();
        let pushed = self.push(&vid, jobs, planned, &progress);
        failed.extend(pushed.failed);
        Ok(TrashRestoreOutcome {
            restored: out + pushed.done.len() as u64,
            failed,
            pending: pushed.pending,
        })
    }

    /// Deletes `item_ids` of one vault for good. Only items in the trash: one restored meanwhile stays.
    /// The Beebeeb Pass entry stays too.
    pub fn trash_delete(
        &self,
        vault_id: String,
        item_ids: Vec<String>,
        progress: Arc<dyn ImportProgress>,
    ) -> R<EraseOutcome> {
        let vid = uuid(&vault_id)?;
        let items = live_items(&mut self.g().client, &vid)?;
        let jobs = in_trash(items, &item_ids)?
            .into_iter()
            .map(|(id, i)| (vid, id, i.title))
            .collect();
        Ok(self.delete_queue(jobs, &progress))
    }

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

/// Seconds to wait before resending a bulk delete the server failed (5xx), the network dropped, or
/// answered with results that do not line up with the request.
const SERVER_ERROR_RETRY: u64 = 5;

/// What one bulk delete call did with its chunk.
enum Bulk {
    /// Every id of the chunk is settled: deleted (or already gone), or failed for good.
    Done,
    /// The server has no bulk route (older server: 404 or 405; a transport without it: 501).
    NoRoute(Vec<Del>),
    /// Wait this many seconds, then send these again.
    Wait(u64, Vec<Del>),
}

/// A bulk call worth sending again: the server failed (5xx) or the reply never came.
fn retryable(e: &PassError) -> bool {
    matches!(
        e,
        PassError::Transport(TransportError::Network(_))
            | PassError::Transport(TransportError::Http { status: 500.., .. })
    )
}

/// One `POST .../items/bulk-delete` for `chunk` (ids of one vault, at most [`BULK_DELETE_MAX_IDS`]).
fn bulk_delete(c: &mut Client, chunk: Vec<Del>, out: &mut EraseOutcome) -> Bulk {
    let vault = chunk[0].0;
    let ids: Vec<Uuid> = chunk.iter().map(|d| d.1).collect();
    let resp = match block_on(c.delete_items_bulk(&vault, &ids)) {
        Ok(resp) => resp,
        Err(PassError::Transport(TransportError::Http {
            status: 404 | 405 | 501,
            ..
        })) => return Bulk::NoRoute(chunk),
        Err(e) => {
            if let Some(secs) = rate_limited(&e) {
                return Bulk::Wait(secs, chunk);
            }
            if retryable(&e) {
                return Bulk::Wait(SERVER_ERROR_RETRY, chunk);
            }
            let reason = e.to_string();
            out.failed
                .extend(chunk.into_iter().map(|(_, _, label)| SkippedItem {
                    label,
                    reason: reason.clone(),
                    kept: false,
                }));
            return Bulk::Done;
        }
    };
    let mut results = resp.results.into_iter();
    let mut jobs = chunk.into_iter();
    while let Some(job) = jobs.next() {
        match results.next().filter(|r| r.id == job.1) {
            Some(r) if matches!(r.status.as_str(), "deleted" | "not_found") => out.deleted += 1,
            Some(r) => out.failed.push(SkippedItem {
                label: job.2,
                reason: format!("rejected: {}", r.status),
                kept: false,
            }),
            // A reply that does not line up with the request: send the rest again (a resend is safe).
            None => {
                let mut rest = vec![job];
                rest.extend(jobs);
                return Bulk::Wait(SERVER_ERROR_RETRY, rest);
            }
        }
    }
    Bulk::Done
}

/// Runs the deletes. The session lock is held per call (synced) or per chunk (offline), never across a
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
    // Until the server answers 404/405 to the bulk route (an older server).
    let mut bulk = true;
    with_client(&mut |c| remote = !matches!(c.transport(), AnyTransport::Local(_)));
    progress.on_progress(0, total, 0);
    while !queue.is_empty() {
        let use_bulk = remote && bulk;
        let n = if use_bulk {
            // One vault per call.
            let vault = queue[0].0;
            queue
                .iter()
                .take(BULK_DELETE_MAX_IDS)
                .take_while(|d| d.0 == vault)
                .count()
        } else if remote {
            1
        } else {
            IMPORT_BATCH.min(queue.len())
        };
        if remote {
            let wait = pacer.wait_for(clock.now(), 1);
            if !wait.is_zero() {
                clock.sleep(wait);
            }
            pacer.record(clock.now(), 1);
        }
        let mut chunk = Some(queue.drain(..n).collect::<Vec<Del>>());
        let vaults: HashSet<Uuid> = chunk.iter().flatten().map(|d| d.0).collect();
        let mut wait: Option<u64> = None;
        let mut retry: Vec<Del> = Vec::new();
        if use_bulk {
            let mut step = Bulk::Done;
            with_client(&mut |c| {
                if let Some(chunk) = chunk.take() {
                    step = bulk_delete(c, chunk, &mut out);
                }
            });
            match step {
                Bulk::Done => {}
                Bulk::NoRoute(back) => {
                    bulk = false;
                    for d in back.into_iter().rev() {
                        queue.push_front(d);
                    }
                    continue;
                }
                Bulk::Wait(secs, back) => {
                    wait = Some(secs);
                    retry = back;
                }
            }
        } else {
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
                                kept: false,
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
                    Err(why) => {
                        // The cache goes back to what is on disk, or these items look deleted until the next lock.
                        for v in &vaults {
                            let _ = block_on(async {
                                let (revision, rows) = c.fetch_live(v, 0).await?;
                                c.record_full_fetch(v, revision, &rows)
                            });
                        }
                        out.failed.extend(done.into_iter().map(|label| SkippedItem {
                            label,
                            reason: why.clone(),
                            kept: false,
                        }));
                    }
                }
            });
        }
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
                    kept: false,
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

    /// A Pass server's DELETE (and, when `bulk`, its `POST .../items/bulk-delete`) with the production
    /// `pass_write` limit (`limit` tokens per sliding minute, one per call). Without `bulk` the POST answers
    /// 405, as an older server does (its `/items/{item_id}` route takes PUT and DELETE only).
    struct Server {
        clock: Clock,
        limit: usize,
        bulk: bool,
        /// The next this-many bulk calls answer 500 (and change nothing).
        fail: Mutex<usize>,
        /// Every POST: (vault in the path, ids in the body).
        posts: Mutex<Vec<(String, Vec<Uuid>)>>,
        singles: Mutex<usize>,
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
            body: Option<String>,
            _: Option<String>,
        ) -> Result<HttpReply, FetchError> {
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
            if m == "POST" {
                let vault = p.split('/').nth(4).unwrap().to_string();
                assert!(p.ends_with("/items/bulk-delete"), "{p}");
                let ids: Vec<Uuid> = serde_json::from_value(
                    serde_json::from_str::<serde_json::Value>(&body.unwrap()).unwrap()["ids"]
                        .clone(),
                )
                .unwrap();
                self.posts.lock().unwrap().push((vault, ids.clone()));
                if !self.bulk {
                    return Ok(HttpReply {
                        status: 405,
                        body: String::new(),
                    });
                }
                assert!((1..=200).contains(&ids.len()), "{}", ids.len());
                let mut fail = self.fail.lock().unwrap();
                if *fail > 0 {
                    *fail -= 1;
                    return Ok(HttpReply {
                        status: 500,
                        body: r#"{"error":"internal"}"#.into(),
                    });
                }
                let mut results = Vec::new();
                for id in ids {
                    if st.3.insert(id.to_string()) {
                        st.1 += 1;
                        results.push(
                            serde_json::json!({"id": id, "status": "deleted", "revision": st.1}),
                        );
                    } else {
                        results.push(serde_json::json!({"id": id, "status": "not_found"}));
                    }
                }
                return Ok(HttpReply {
                    status: 200,
                    body: serde_json::json!({"revision": st.1, "results": results}).to_string(),
                });
            }
            assert_eq!(m, "DELETE", "{p}");
            *self.singles.lock().unwrap() += 1;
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

    /// An erase of `n` items (spread over `vaults` vaults, grouped by vault as `collect` lists them) against
    /// a server with or without the bulk route. One item is already deleted elsewhere: it counts as deleted.
    fn erase(
        limit: usize,
        n: usize,
        bulk: bool,
        fail: usize,
        vaults: usize,
    ) -> (EraseOutcome, Arc<Server>, Duration, Arc<Seen>, Vec<Del>) {
        let clock = Clock::default();
        let server = Arc::new(Server {
            clock: clock.clone(),
            limit,
            bulk,
            fail: Mutex::new(fail),
            posts: Mutex::new(Vec::new()),
            singles: Mutex::new(0),
            st: Mutex::new(Default::default()),
        });
        let client: Mutex<Client> = Mutex::new(new_client(
            &NativeDriver::new(server.clone()),
            Default::default(),
        ));
        let with = |f: &mut dyn FnMut(&mut Client)| f(&mut client.lock().unwrap());
        let ids: Vec<Uuid> = (0..vaults).map(|_| Uuid::new_v4()).collect();
        let jobs: Vec<Del> = (0..n)
            .map(|i| (ids[i * vaults / n], Uuid::new_v4(), format!("Item {i}")))
            .collect();
        server.st.lock().unwrap().3.insert(jobs[0].1.to_string());
        let seen = Arc::new(Seen(Mutex::new(Vec::new())));
        let p: Arc<dyn ImportProgress> = seen.clone();
        let out = delete_all(&with, jobs.clone(), &clock, &mut Pacer::new(), &p);
        (out, server, clock.now(), seen, jobs)
    }

    /// The old server (no bulk route): every delete is one paced DELETE.
    fn run(limit: usize, n: usize) -> (EraseOutcome, Arc<Server>, Duration, Arc<Seen>) {
        let (out, server, took, seen, _) = erase(limit, n, false, 0, 1);
        (out, server, took, seen)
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

    #[test]
    fn a_thousand_items_are_five_bulk_calls() {
        let (out, server, took, seen, jobs) = erase(300, 1000, true, 0, 1);
        assert_eq!(
            (out.deleted, out.failed.len(), out.pending.len()),
            (1000, 0, 0)
        );
        let posts = server.posts.lock().unwrap();
        assert_eq!(posts.len(), 5, "200 ids a call");
        assert_eq!(*server.singles.lock().unwrap(), 0, "no single DELETE");
        let sent: Vec<Uuid> = posts.iter().flat_map(|(_, ids)| ids.clone()).collect();
        assert_eq!(
            sent,
            jobs.iter().map(|d| d.1).collect::<Vec<_>>(),
            "every id once, in order"
        );
        let st = server.st.lock().unwrap();
        assert_eq!(
            (st.1, st.2),
            (999, 0),
            "999 deleted here, the other was already gone"
        );
        assert_eq!(st.0.len(), 5, "one pass_write token per call");
        assert!(took < Duration::from_secs(1), "no pacing wait: {took:?}");
        assert_eq!(seen.0.lock().unwrap().last(), Some(&(1000, 1000, 0)));
    }

    #[test]
    fn a_bulk_call_holds_the_ids_of_one_vault() {
        let (out, server, _, _, jobs) = erase(300, 500, true, 0, 2);
        assert_eq!((out.deleted, out.failed.len()), (500, 0));
        let posts = server.posts.lock().unwrap();
        // 250 per vault: 200 + 50 each.
        assert_eq!(
            posts.iter().map(|(_, i)| i.len()).collect::<Vec<_>>(),
            [200, 50, 200, 50]
        );
        for (vault, ids) in posts.iter() {
            for id in ids {
                let job = jobs.iter().find(|d| d.1 == *id).unwrap();
                assert_eq!(
                    job.0.to_string(),
                    *vault,
                    "an id is sent to its own vault's route"
                );
            }
        }
    }

    #[test]
    fn an_old_server_falls_back_to_paced_single_deletes() {
        let (out, server, took, seen) = run(300, 1000);
        assert_eq!(
            (out.deleted, out.failed.len(), out.pending.len()),
            (1000, 0, 0)
        );
        assert_eq!(
            server.posts.lock().unwrap().len(),
            1,
            "asked once, then the old path for the rest"
        );
        assert_eq!(*server.singles.lock().unwrap(), 1000);
        assert!(took >= Duration::from_secs(180), "paced: {took:?}");
        assert_eq!(seen.0.lock().unwrap().last(), Some(&(1000, 1000, 0)));
    }

    #[test]
    fn a_bulk_429_is_waited_out_and_nothing_is_lost() {
        // Two calls a minute: the pacer does not know, so the server refuses and the erase waits.
        let (out, server, took, seen, _) = erase(2, 1000, true, 0, 1);
        assert_eq!(
            (out.deleted, out.failed.len(), out.pending.len()),
            (1000, 0, 0)
        );
        assert!(server.st.lock().unwrap().2 > 0, "the server did refuse");
        assert_eq!(
            *server.singles.lock().unwrap(),
            0,
            "a 429 is not an old server"
        );
        assert!(seen.0.lock().unwrap().iter().any(|(_, _, w)| *w == 60));
        assert!(took >= Duration::from_secs(120), "{took:?}");
    }

    #[test]
    fn a_bulk_server_error_is_resent() {
        let (out, server, _, _, _) = erase(300, 400, true, 2, 1);
        assert_eq!(
            (out.deleted, out.failed.len(), out.pending.len()),
            (400, 0, 0)
        );
        assert_eq!(
            server.posts.lock().unwrap().len(),
            4,
            "two 500s, then 200 + 200"
        );
    }

    #[test]
    fn a_bulk_server_that_keeps_refusing_leaves_the_rest_pending() {
        let (out, server, _, _, _) = erase(0, 50, true, 0, 1);
        assert_eq!(
            (out.deleted, out.failed.len(), out.pending.len()),
            (0, 0, 50)
        );
        assert_eq!(*server.singles.lock().unwrap(), 0);
    }
}
