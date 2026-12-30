//! The push queue of an import (and of the import clean-up): saves `(id, item, is_update)` jobs into one
//! vault, chunk by chunk, paced under the server's write limit.
//!
//! The server allows 300 Pass writes per user per sliding minute (`pass_write`) and answers more with
//! `429 {"retry_after": 60, ...}`. An import of 1000 items written back to back got 300 through and 700
//! refused, and every refused one was reported as skipped. Now:
//! - writes to a synced vault are paced to [`PACE_WRITES`] per [`PACE_WINDOW`] (a sliding window, so a
//!   small import still goes at once and a large one runs at about 4.5 writes a second);
//! - a 429 is not a failure: the queue waits `retry_after` (plus jitter) and sends the same items again;
//! - only after [`MAX_REFUSALS`] refusals in a row (the server kept refusing for minutes) does it stop, and
//!   the items not sent yet come back as `pending`, never as skipped: they were not written, and the same
//!   import with "Update matching items" on writes exactly those.
//!
//! [`push_chunk`] is the one function that sends a chunk: a local vault writes its store once per chunk; a
//! synced vault sends `POST .../items/bulk` (up to 200 items, one rate-limit token per call), and falls back
//! to one paced PUT per item when the server answers 404/405 (a server without the route).

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use beebeeb_pass::api::{BULK_MAX_BYTES, BULK_MAX_ITEMS, BulkRequest, PassTransport};
use beebeeb_pass::error::{PassError, TransportError};
use beebeeb_pass::model::Item;
use beebeeb_pass::transport::AnyTransport;
use uuid::Uuid;

use crate::block_on;
use crate::session::Client;
use crate::tools::SkippedItem;

/// Items per chunk: one offline-store write per chunk for a local vault.
pub(crate) const IMPORT_BATCH: usize = 100;
/// Writes allowed per [`PACE_WINDOW`] to a synced vault, below the server's 300 so other devices of the
/// same account keep some room.
pub(crate) const PACE_WRITES: usize = 270;
pub(crate) const PACE_WINDOW: Duration = Duration::from_secs(60);
/// The server refused this many times in a row: stop and report the rest as pending.
pub(crate) const MAX_REFUSALS: u32 = 6;

pub(crate) type Job = (Uuid, Item, bool);

/// Time for the queue: real time in the app, a virtual clock in tests.
pub trait ImportClock: Send + Sync {
    /// Time since an arbitrary fixed start.
    fn now(&self) -> Duration;
    fn sleep(&self, d: Duration);
}

pub(crate) struct RealClock(Instant);

impl RealClock {
    pub(crate) fn new() -> Self {
        Self(Instant::now())
    }
}

impl ImportClock for RealClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
    fn sleep(&self, d: Duration) {
        std::thread::sleep(d)
    }
}

/// Progress of a running import, for the host's "Saving 412 of 973" line.
#[uniffi::export(with_foreign)]
pub trait ImportProgress: Send + Sync {
    /// `saved` of `total` writes are done; `waiting_secs` > 0 while the server asked to wait (syncing).
    fn on_progress(&self, saved: u64, total: u64, waiting_secs: u64);
}

pub(crate) struct NoProgress;

impl ImportProgress for NoProgress {
    fn on_progress(&self, _: u64, _: u64, _: u64) {}
}

#[derive(Default)]
pub(crate) struct Pushed {
    /// The `is_update` flag of every job that reached the vault.
    pub done: Vec<bool>,
    /// The items of the updates among them.
    pub updated: Vec<Uuid>,
    /// Jobs the vault refused for good (too large, store write failed, ...): `label: reason`.
    pub failed: Vec<SkippedItem>,
    /// Jobs not sent because the server kept asking to wait, or Pass was locked. Not written; a re-import writes them.
    pub pending: Vec<SkippedItem>,
}

/// What one chunk did.
#[derive(Default)]
pub(crate) struct ChunkResult {
    pub done: Vec<bool>,
    pub updated: Vec<Uuid>,
    pub failed: Vec<SkippedItem>,
    /// The server asked to wait this many seconds: `retry` (the refused job and the rest of the chunk, in
    /// order) were not written and go back to the front of the queue.
    pub wait: Option<u64>,
    pub retry: Vec<Job>,
    /// Jobs this chunk did not get to (a bulk body was full, or the server has no bulk route): back to
    /// the front of the queue, no wait.
    pub rest: Vec<Job>,
}

/// Seconds to wait before resending a bulk call the server failed (5xx) or the network dropped. The
/// server commits nothing on a 5xx; an entry that did land before a dropped reply comes back as a
/// revision conflict and is saved through the merge.
const SERVER_ERROR_RETRY: u64 = 5;

/// A bulk call the server does not have (older server: 404 or 405; a transport without it: 501).
fn no_bulk_route(e: &TransportError) -> bool {
    matches!(
        e,
        TransportError::Http {
            status: 404 | 405 | 501,
            ..
        }
    )
}

/// One `POST .../items/bulk` with as many jobs of `chunk` as fit (count and body size). `Err` hands every
/// job back when the server has no bulk route.
fn push_bulk(client: &mut Client, vid: &Uuid, chunk: Vec<Job>) -> Result<ChunkResult, Vec<Job>> {
    let mut r = ChunkResult::default();
    let (mut entries, mut sent) = (Vec::new(), Vec::new());
    let mut size = 16usize;
    let mut jobs = chunk.into_iter();
    for job in jobs.by_ref() {
        if entries.len() == BULK_MAX_ITEMS {
            r.rest.push(job);
            break;
        }
        match client.bulk_entry(vid, &job.0, &job.1) {
            Ok(e) => {
                let n = e.ciphertext.len() + 96;
                if !entries.is_empty() && size + n > BULK_MAX_BYTES {
                    r.rest.push(job);
                    break;
                }
                size += n;
                entries.push(e);
                sent.push(job);
            }
            Err(e) => r.failed.push(SkippedItem {
                label: job.1.title.clone(),
                reason: e.to_string(),
                kept: false,
            }),
        }
    }
    r.rest.extend(jobs);
    if entries.is_empty() {
        return Ok(r);
    }
    let reply = block_on(
        client
            .transport()
            .put_items_bulk(vid, &BulkRequest { items: entries }),
    );
    let resp = match reply {
        Ok(resp) => resp,
        Err(e) if no_bulk_route(&e) => {
            sent.append(&mut r.rest);
            return Err(sent);
        }
        Err(e) => {
            let wait = rate_limited(&PassError::Transport(e)).unwrap_or(SERVER_ERROR_RETRY);
            r.wait = Some(wait);
            sent.append(&mut r.rest);
            r.retry = sent;
            return Ok(r);
        }
    };
    let mut results = resp.results.into_iter();
    let mut sent = sent.into_iter();
    while let Some((id, item, upd)) = sent.next() {
        let res = results.next().filter(|x| x.id == id);
        match res {
            Some(x) if matches!(x.status.as_str(), "created" | "updated" | "unchanged") => {
                let rev = x.revision.unwrap_or(0);
                match client.bulk_saved(vid, &id, item.clone(), rev) {
                    Ok(()) => {
                        r.done.push(upd);
                        if upd {
                            r.updated.push(id);
                        }
                    }
                    Err(e) => r.failed.push(SkippedItem {
                        label: item.title.clone(),
                        reason: e.to_string(),
                        kept: false,
                    }),
                }
            }
            // Changed elsewhere since the pull: the single write pulls, merges and retries.
            Some(x) if x.error.as_deref() == Some("revision_conflict") => {
                match block_on(client.save_item(vid, &id, item.clone())) {
                    Ok(_) => {
                        r.done.push(upd);
                        if upd {
                            r.updated.push(id);
                        }
                    }
                    Err(e) => match rate_limited(&e) {
                        Some(secs) => {
                            r.wait = Some(secs);
                            r.retry.push((id, item, upd));
                        }
                        None => r.failed.push(SkippedItem {
                            label: item.title.clone(),
                            reason: e.to_string(),
                            kept: false,
                        }),
                    },
                }
            }
            Some(x) => r.failed.push(SkippedItem {
                label: item.title.clone(),
                reason: format!("rejected: {}", x.error.unwrap_or(x.status)),
                kept: false,
            }),
            // A reply that does not line up with the request: send the rest again.
            None => {
                r.retry.push((id, item, upd));
                r.retry.extend(sent.by_ref());
                r.wait.get_or_insert(SERVER_ERROR_RETRY);
            }
        }
    }
    let mut rest = std::mem::take(&mut r.rest);
    if r.wait.is_some() {
        r.retry.append(&mut rest);
    } else {
        r.rest = rest;
    }
    Ok(r)
}

/// The server's rate-limit answer: seconds to wait.
pub(crate) fn rate_limited(e: &PassError) -> Option<u64> {
    match e {
        PassError::Transport(TransportError::Http { status: 429, body }) => {
            Some(beebeeb_pass::patient::retry_after(body))
        }
        _ => None,
    }
}

/// Sends one chunk. Local vault: one store write for the chunk (all or nothing on disk). Synced vault: one
/// bulk call while `*bulk` (cleared, and the chunk handed back in `rest`, when the server has no bulk
/// route), else one PUT per item, stopping at the first 429 (that job and the rest come back in `retry`).
pub(crate) fn push_chunk(
    client: &mut Client,
    vid: &Uuid,
    chunk: Vec<Job>,
    bulk: &mut bool,
) -> ChunkResult {
    let remote = !matches!(client.transport(), AnyTransport::Local(_));
    if remote && *bulk {
        match push_bulk(client, vid, chunk) {
            Ok(r) => return r,
            Err(jobs) => {
                *bulk = false;
                return ChunkResult {
                    rest: jobs,
                    ..Default::default()
                };
            }
        }
    }
    let local = match client.transport() {
        AnyTransport::Local(t) => t.begin_batch().is_ok(),
        _ => false,
    };
    let mut r = ChunkResult::default();
    let mut jobs = chunk.into_iter();
    let mut written = Vec::new();
    while let Some((id, item, upd)) = jobs.next() {
        match block_on(client.save_item(vid, &id, item.clone())) {
            Ok(_) => {
                r.done.push(upd);
                if upd {
                    r.updated.push(id);
                }
                written.push(item.title.clone());
            }
            Err(e) => match rate_limited(&e) {
                Some(secs) => {
                    r.wait = Some(secs);
                    r.retry.push((id, item, upd));
                    r.retry.extend(jobs.by_ref());
                }
                None => r.failed.push(SkippedItem {
                    label: item.title.clone(),
                    reason: e.to_string(),
                    kept: false,
                }),
            },
        }
    }
    let flushed = match (local, client.transport()) {
        (true, AnyTransport::Local(t)) => block_on(t.commit_batch()).map_err(|e| e.to_string()),
        _ => Ok(()),
    };
    if let Err(why) = flushed {
        // The cache goes back to what is on disk, or the next import would find these items "here" and write none of them.
        let _ = block_on(async {
            let (revision, rows) = client.fetch_live(vid, 0).await?;
            client.record_full_fetch(vid, revision, &rows)
        });
        // The chunk did not reach the disk: none of its items counts as written.
        r.done.clear();
        r.updated.clear();
        r.failed
            .extend(written.into_iter().map(|label| SkippedItem {
                label,
                reason: why.clone(),
                kept: false,
            }));
    }
    r
}

/// Client-side sliding window: at most [`PACE_WRITES`] writes in any [`PACE_WINDOW`].
pub(crate) struct Pacer {
    sent: VecDeque<Duration>,
    /// The server takes `POST .../items/bulk` (until it answers 404/405: an older server).
    pub(crate) bulk: bool,
}

impl Pacer {
    pub(crate) fn new() -> Self {
        Self {
            sent: VecDeque::new(),
            bulk: true,
        }
    }

    /// How long to wait before `n` more writes fit (0 when they fit now).
    pub(crate) fn wait_for(&mut self, now: Duration, n: usize) -> Duration {
        while self.sent.front().is_some_and(|t| now >= *t + PACE_WINDOW) {
            self.sent.pop_front();
        }
        let n = n.min(PACE_WRITES);
        let over = (self.sent.len() + n).saturating_sub(PACE_WRITES);
        if over == 0 {
            return Duration::ZERO;
        }
        // The `over`-th oldest write leaves the window at this time.
        (self.sent[over - 1] + PACE_WINDOW).saturating_sub(now)
    }

    pub(crate) fn record(&mut self, now: Duration, n: usize) {
        for _ in 0..n {
            self.sent.push_back(now);
        }
    }
}

/// 0..=max milliseconds, from fresh random bytes (no RNG state to carry).
fn jitter(max_ms: u64) -> Duration {
    let b = Uuid::new_v4().into_bytes();
    let r = u64::from(u16::from_le_bytes([b[0], b[1]]));
    Duration::from_millis(r % (max_ms + 1))
}

/// Gives the session's client to the closure, under the session lock. The one of [`push_all`] does not call it any
/// more once Pass was locked since its jobs were made.
pub(crate) type WithClient<'a> = dyn Fn(&mut dyn FnMut(&mut Client)) + 'a;

/// Runs the queue. `with_client` gives the session's client for one chunk; the session lock is held only
/// while a chunk is sent, never across a wait, so the app stays usable during a long import.
pub(crate) fn push_all(
    with_client: &WithClient<'_>,
    vid: &Uuid,
    jobs: Vec<Job>,
    clock: &dyn ImportClock,
    pacer: &mut Pacer,
    progress: &Arc<dyn ImportProgress>,
) -> Pushed {
    let total = jobs.len() as u64;
    let mut queue: VecDeque<Job> = jobs.into();
    let mut out = Pushed::default();
    let mut refusals = 0u32;
    let mut remote = false;
    with_client(&mut |c| remote = !matches!(c.transport(), AnyTransport::Local(_)));
    progress.on_progress(0, total, 0);
    while !queue.is_empty() {
        // A bulk call or a single PUT is one write to the server's limit.
        let n = match (remote, pacer.bulk) {
            (false, _) => IMPORT_BATCH,
            (true, true) => BULK_MAX_ITEMS,
            (true, false) => 1,
        }
        .min(queue.len());
        if remote {
            let wait = pacer.wait_for(clock.now(), 1);
            if !wait.is_zero() {
                clock.sleep(wait + jitter(250));
            }
            pacer.record(clock.now(), 1);
        }
        let chunk: Vec<Job> = queue.drain(..n).collect();
        let mut r = ChunkResult::default();
        let mut chunk = Some(chunk);
        let mut bulk = pacer.bulk;
        with_client(&mut |c| {
            if let Some(ch) = chunk.take() {
                r = push_chunk(c, vid, ch, &mut bulk);
            }
        });
        if let Some(ch) = chunk {
            // Pass was locked. It can be open again by now, and the same file imported again: that import wrote what was missing
            // then, so going on here would add it twice.
            out.pending = ch
                .into_iter()
                .chain(queue.drain(..))
                .map(|(_, item, _)| SkippedItem {
                    label: item.title,
                    reason: "not saved yet: Pass was locked, import the same file again".into(),
                    kept: false,
                })
                .collect();
            break;
        }
        pacer.bulk = bulk;
        out.done.append(&mut r.done);
        out.updated.append(&mut r.updated);
        out.failed.append(&mut r.failed);
        for j in r.rest.into_iter().rev() {
            queue.push_front(j);
        }
        let saved = (out.done.len() + out.failed.len()) as u64;
        let Some(secs) = r.wait else {
            refusals = 0;
            progress.on_progress(saved, total, 0);
            continue;
        };
        for j in r.retry.into_iter().rev() {
            queue.push_front(j);
        }
        refusals += 1;
        if refusals >= MAX_REFUSALS {
            out.pending = queue
                .drain(..)
                .map(|(_, item, _)| SkippedItem {
                    label: item.title,
                    reason: "not saved yet: the server asked to wait, import the same file again"
                        .into(),
                    kept: false,
                })
                .collect();
            progress.on_progress(saved, total, 0);
            break;
        }
        progress.on_progress(saved, total, secs);
        clock.sleep(Duration::from_secs(secs) + jitter(2_000));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacer_lets_a_window_through_then_waits_for_the_oldest_write() {
        let mut p = Pacer::new();
        let t0 = Duration::from_secs(100);
        for _ in 0..PACE_WRITES {
            assert_eq!(p.wait_for(t0, 1), Duration::ZERO);
            p.record(t0, 1);
        }
        assert_eq!(p.wait_for(t0, 1), PACE_WINDOW);
        let later = t0 + Duration::from_secs(59);
        assert_eq!(p.wait_for(later, 1), Duration::from_secs(1));
        assert_eq!(p.wait_for(t0 + PACE_WINDOW, 1), Duration::ZERO);
    }

    #[test]
    fn a_429_body_gives_its_retry_after_and_other_errors_are_not_rate_limits() {
        let e = |status: u16, body: &str| {
            PassError::Transport(TransportError::Http {
                status,
                body: body.into(),
            })
        };
        let body = r#"{"error":"rate_limited","message":"Too many requests. Try again in 60 seconds.","retry_after":60,"scope":"pass_write"}"#;
        assert_eq!(rate_limited(&e(429, body)), Some(60));
        assert_eq!(
            rate_limited(&e(429, "not json")),
            Some(beebeeb_pass::patient::DEFAULT_RETRY)
        );
        assert_eq!(rate_limited(&e(429, r#"{"retry_after":0}"#)), Some(1));
        assert_eq!(rate_limited(&e(500, body)), None);
    }
}
