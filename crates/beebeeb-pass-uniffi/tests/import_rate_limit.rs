//! An import into a SYNCED vault against a fake Pass server with the production write limit (300 writes per
//! user per sliding minute, `429 {"retry_after":60,...}` beyond it), on a virtual clock.
//!
//! The bug (real device, 973 items from Proton through Credential Exchange, "Update matching items" on):
//! the import sent one PUT per item back to back, the server took 300 and refused 673, and every refused one
//! was reported as skipped ("1 of 973 imported", 673 report rows, all `http 429 ... pass_write`).
//! All data here is synthetic.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use beebeeb_pass_uniffi::*;
use serde_json::{Value, json};

const RATE_429: &str = r#"{"error":"rate_limited","message":"Too many requests. Try again in 60 seconds.","retry_after":60,"scope":"pass_write"}"#;

/// Virtual time shared by the server's limiter and the import queue: `sleep` only moves it forward.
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

#[derive(Default)]
struct Store {
    revision: u64,
    items: BTreeMap<String, (u64, String)>,
    /// Accepted writes (time) in the sliding window; refused ones do not count (as the server's ZREM).
    window: VecDeque<Duration>,
    limit: usize,
    /// Answer every write with 429 (a server that keeps refusing).
    refuse_all: bool,
    /// The server has `POST .../items/bulk` (else 404, as a server before the route).
    bulk: bool,
    bulk_calls: usize,
    bulk_attempts: usize,
    accepted: usize,
    refused: usize,
    /// The rows of `create_vault`, as `list_vaults` reads them.
    vaults: Vec<Value>,
}

/// A Pass server for one vault: items by id with revisions, the `pass_write` sliding window.
#[derive(Clone)]
struct Server {
    clock: Clock,
    st: Arc<Mutex<Store>>,
}

impl Server {
    fn new(clock: Clock, limit: usize) -> Self {
        Self {
            clock,
            st: Arc::new(Mutex::new(Store {
                limit,
                ..Default::default()
            })),
        }
    }

    fn handle(&self, method: &str, path: &str, body: Option<&str>) -> HttpReply {
        let now = self.clock.now();
        let mut st = self.st.lock().unwrap();
        let reply = |status: u16, body: String| HttpReply { status, body };
        if method == "GET" && path.contains("/items?since=") {
            let since: u64 = path.rsplit('=').next().unwrap().parse().unwrap();
            let items: Vec<Value> = st
                .items
                .iter()
                .filter(|(_, (rev, _))| *rev > since)
                .map(|(id, (rev, ct))| json!({"id": id, "revision": rev, "deleted": false, "ciphertext": ct}))
                .collect();
            return reply(
                200,
                json!({"revision": st.revision, "items": items}).to_string(),
            );
        }
        if path == "/v1/pass/vaults" {
            if method == "GET" {
                return reply(200, json!({"vaults": st.vaults}).to_string());
            }
            let mut row: Value = serde_json::from_str(body.unwrap()).unwrap();
            row["role"] = "owner".into();
            row["revision"] = 1.into();
            st.vaults.push(row.clone());
            return reply(200, row.to_string());
        }
        let is_bulk = method == "POST" && path.ends_with("/items/bulk");
        if is_bulk {
            st.bulk_attempts += 1;
            if !st.bulk {
                return reply(404, r#"{"error":"not_found"}"#.into());
            }
        }
        if is_bulk || (method == "PUT" && path.contains("/items/")) {
            while st
                .window
                .front()
                .is_some_and(|t| now >= *t + Duration::from_secs(60))
            {
                st.window.pop_front();
            }
            if st.refuse_all || st.window.len() >= st.limit {
                st.refused += 1;
                return reply(429, RATE_429.into());
            }
            st.window.push_back(now);
            if is_bulk {
                // One token per call; each entry as the single route, rejected entries change nothing.
                st.bulk_calls += 1;
                let b: Value = serde_json::from_str(body.unwrap()).unwrap();
                let entries = b["items"].as_array().unwrap();
                assert!((1..=200).contains(&entries.len()));
                assert!(body.unwrap().len() <= 1024 * 1024);
                let mut results = Vec::new();
                for e in entries {
                    let id = e["id"].as_str().unwrap().to_string();
                    let base = e["base_revision"].as_u64().unwrap();
                    let cur = st.items.get(&id).map_or(0, |(r, _)| *r);
                    if base != cur {
                        results.push(json!({"id": id, "status": "rejected",
                            "error": "revision_conflict", "current_revision": cur}));
                        continue;
                    }
                    st.accepted += 1;
                    st.revision += 1;
                    let rev = st.revision;
                    let status = if cur == 0 { "created" } else { "updated" };
                    st.items.insert(
                        id.clone(),
                        (rev, e["ciphertext"].as_str().unwrap().to_string()),
                    );
                    results.push(json!({"id": id, "status": status, "revision": rev}));
                }
                return reply(
                    200,
                    json!({"revision": st.revision, "results": results}).to_string(),
                );
            }
            let id = path.rsplit('/').next().unwrap().to_string();
            let b: Value = serde_json::from_str(body.unwrap()).unwrap();
            let base = b["base_revision"].as_u64().unwrap();
            let cur = st.items.get(&id).map_or(0, |(r, _)| *r);
            if base != cur {
                return reply(409, json!({"current_revision": cur}).to_string());
            }
            st.accepted += 1;
            st.revision += 1;
            let rev = st.revision;
            st.items
                .insert(id, (rev, b["ciphertext"].as_str().unwrap().to_string()));
            return reply(200, json!({"revision": rev}).to_string());
        }
        reply(404, r#"{"error":"not_found"}"#.into())
    }
}

impl HttpFetch for Server {
    fn request(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        _: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        Ok(self.handle(&m, &p, b.as_deref()))
    }
    fn request_with_headers(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        t: Option<String>,
        _: HashMap<String, String>,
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
        Ok(HttpBytesReply {
            status: 404,
            body: vec![],
        })
    }
}

#[derive(Default)]
struct Log(Mutex<Vec<(u64, u64, u64)>>);

impl ImportProgress for Log {
    fn on_progress(&self, saved: u64, total: u64, waiting_secs: u64) {
        self.0.lock().unwrap().push((saved, total, waiting_secs));
    }
}

fn login(i: usize, pw: &str) -> Value {
    json!({"id": format!("L{i}"), "creationAt": 1_600_000_000, "modifiedAt": 1_650_000_000,
        "title": format!("Site {i}"),
        "scope": {"urls": [format!("https://site{i}.example.org/login")]},
        "credentials": [{"type": "basic-auth",
            "username": {"fieldType": "string", "value": format!("user{i}@example.org")},
            "password": {"fieldType": "concealed-string", "value": format!("{pw}-{i}")}}]})
}

fn cxf(n: usize, pw: &str) -> Vec<u8> {
    let items: Vec<Value> = (0..n).map(|i| login(i, pw)).collect();
    serde_json::to_vec(&json!({"version": {"major": 1, "minor": 0}, "exporterRpId": "example.org",
        "exporterDisplayName": "Proton Pass", "timestamp": 1_700_000_000,
        "accounts": [{"id": "AAAA", "username": "u", "email": "u@example.org", "collections": [], "items": items}]}))
    .unwrap()
}

/// The pin store is process-global; tests in this file must not interleave.
static PROCESS: Mutex<()> = Mutex::new(());

/// A server without the bulk route (today's production).
fn setup(limit: usize) -> (Arc<PassSession>, Server, Clock, String) {
    setup_with(limit, false)
}

fn setup_with(limit: usize, bulk: bool) -> (Arc<PassSession>, Server, Clock, String) {
    let clock = Clock::default();
    *clock.0.lock().unwrap() = Duration::from_secs(1_000);
    let server = Server::new(clock.clone(), limit);
    server.st.lock().unwrap().bulk = bulk;
    let s = PassSession::with_master_key(Arc::new(server.clone()), vec![7u8; 32]).unwrap();
    s.set_import_clock(Arc::new(clock.clone()));
    let vid = s.create_vault("Personal".into(), String::new()).unwrap().id;
    (s, server, clock, vid)
}

/// Every file item is accounted for exactly once.
fn sums_to(o: &ImportOutcome, n: u64) {
    assert_eq!(
        o.imported
            + o.updated
            + o.unchanged
            + o.identical_in_file
            + o.failed.len() as u64
            + o.pending.len() as u64,
        n
    );
    assert_eq!(o.preview.total, n);
}

#[test]
fn a_thousand_items_twice_into_a_synced_vault_never_hit_the_write_limit() {
    let _g = PROCESS.lock().unwrap_or_else(|e| e.into_inner());
    let (s, server, clock, vid) = setup(300);
    let t0 = clock.now();
    let log = Arc::new(Log::default());
    let o = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(1000, "pw"),
            None,
            true,
            log.clone(),
        )
        .unwrap();
    assert_eq!((o.imported, o.failed.len(), o.pending.len()), (1000, 0, 0));
    sums_to(&o, 1000);
    {
        let st = server.st.lock().unwrap();
        assert_eq!((st.accepted, st.refused, st.items.len()), (1000, 0, 1000));
    }
    // Paced: 1000 writes at 270 a minute take at least 3 windows, not one burst.
    assert!(
        clock.now() - t0 >= Duration::from_secs(180),
        "{:?}",
        clock.now() - t0
    );
    let l = log.0.lock().unwrap();
    assert_eq!(l.last(), Some(&(1000, 1000, 0)));

    // Re-import of the same file with every password changed, "Update matching items" on: the scenario of
    // the bug report. Every item updates in place, nothing is skipped, nothing is refused.
    let o = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(1000, "new"),
            None,
            true,
            Arc::new(Log::default()),
        )
        .unwrap();
    assert_eq!(
        (
            o.imported,
            o.updated,
            o.unchanged,
            o.failed.len(),
            o.pending.len()
        ),
        (0, 1000, 0, 0, 0)
    );
    sums_to(&o, 1000);
    let st = server.st.lock().unwrap();
    assert_eq!((st.refused, st.items.len()), (0, 1000));
}

#[test]
fn a_429_is_waited_out_and_the_same_items_are_sent_again() {
    let _g = PROCESS.lock().unwrap_or_else(|e| e.into_inner());
    // A tighter server (or another device using the same budget): the pacer's 270 is too many.
    let (s, server, _clock, vid) = setup(100);
    let log = Arc::new(Log::default());
    let o = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(973, "pw"),
            None,
            true,
            log.clone(),
        )
        .unwrap();
    assert_eq!((o.imported, o.failed.len(), o.pending.len()), (973, 0, 0));
    sums_to(&o, 973);
    let st = server.st.lock().unwrap();
    assert!(st.refused > 0, "the server did refuse");
    assert_eq!((st.accepted, st.items.len()), (973, 973));
    assert!(
        log.0.lock().unwrap().iter().any(|(_, _, w)| *w == 60),
        "the host heard it is waiting (syncing) for retry_after"
    );
}

#[test]
fn a_server_that_keeps_refusing_leaves_items_pending_and_a_reimport_writes_them() {
    let _g = PROCESS.lock().unwrap_or_else(|e| e.into_inner());
    let (s, server, _clock, vid) = setup(300);
    let first = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(400, "pw"),
            None,
            true,
            Arc::new(Log::default()),
        )
        .unwrap();
    assert_eq!(first.imported, 400);
    server.st.lock().unwrap().refuse_all = true;
    let o = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(973, "new"),
            None,
            true,
            Arc::new(Log::default()),
        )
        .unwrap();
    assert_eq!((o.imported, o.updated, o.failed.len()), (0, 0, 0));
    assert_eq!(o.pending.len(), 973, "not written, and not skipped");
    assert!(o.pending.iter().all(|p| !p.reason.contains("429")));
    sums_to(&o, 973);

    // The server takes writes again: the same file with "Update matching items" picks every one up.
    server.st.lock().unwrap().refuse_all = false;
    let o = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(973, "new"),
            None,
            true,
            Arc::new(Log::default()),
        )
        .unwrap();
    assert_eq!(
        (
            o.imported,
            o.updated,
            o.unchanged,
            o.failed.len(),
            o.pending.len()
        ),
        (573, 400, 0, 0, 0)
    );
    sums_to(&o, 973);
    assert_eq!(server.st.lock().unwrap().items.len(), 973);
}

#[test]
fn an_old_server_without_the_bulk_route_gets_one_bulk_try_then_paced_single_writes() {
    let _g = PROCESS.lock().unwrap_or_else(|e| e.into_inner());
    let (s, server, _clock, vid) = setup(300);
    let o = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(300, "pw"),
            None,
            true,
            Arc::new(Log::default()),
        )
        .unwrap();
    assert_eq!((o.imported, o.failed.len(), o.pending.len()), (300, 0, 0));
    let o = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(300, "new"),
            None,
            true,
            Arc::new(Log::default()),
        )
        .unwrap();
    assert_eq!(o.updated, 300);
    let st = server.st.lock().unwrap();
    assert_eq!(
        (st.bulk_attempts, st.bulk_calls),
        (1, 0),
        "the session remembers the server has no route"
    );
    assert_eq!(st.refused, 0);
}

#[test]
fn with_the_bulk_route_a_thousand_items_twice_take_five_calls_each() {
    let _g = PROCESS.lock().unwrap_or_else(|e| e.into_inner());
    let (s, server, clock, vid) = setup_with(300, true);
    let t0 = clock.now();
    let o = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(1000, "pw"),
            None,
            true,
            Arc::new(Log::default()),
        )
        .unwrap();
    assert_eq!((o.imported, o.failed.len(), o.pending.len()), (1000, 0, 0));
    sums_to(&o, 1000);
    assert_eq!(server.st.lock().unwrap().bulk_calls, 5);
    assert!(
        clock.now() - t0 < Duration::from_secs(1),
        "no pacing wait for 5 calls"
    );

    let o = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(1000, "new"),
            None,
            true,
            Arc::new(Log::default()),
        )
        .unwrap();
    assert_eq!(
        (
            o.imported,
            o.updated,
            o.unchanged,
            o.failed.len(),
            o.pending.len()
        ),
        (0, 1000, 0, 0, 0)
    );
    sums_to(&o, 1000);
    let st = server.st.lock().unwrap();
    assert_eq!((st.bulk_calls, st.refused, st.items.len()), (10, 0, 1000));

    // The vault the client sees matches the server: a third import changes nothing.
    drop(st);
    let o = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(1000, "new"),
            None,
            true,
            Arc::new(Log::default()),
        )
        .unwrap();
    assert_eq!((o.unchanged, o.updated, o.imported), (1000, 0, 0));
}

#[test]
fn a_429_on_a_bulk_call_is_waited_out_and_the_same_chunk_is_sent_again() {
    let _g = PROCESS.lock().unwrap_or_else(|e| e.into_inner());
    // Two calls a minute: the third waits for the window.
    let (s, server, clock, vid) = setup_with(2, true);
    let t0 = clock.now();
    let log = Arc::new(Log::default());
    let o = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(973, "pw"),
            None,
            true,
            log.clone(),
        )
        .unwrap();
    assert_eq!((o.imported, o.failed.len(), o.pending.len()), (973, 0, 0));
    sums_to(&o, 973);
    let st = server.st.lock().unwrap();
    assert!(st.refused > 0);
    assert_eq!((st.bulk_calls, st.items.len()), (5, 973));
    assert!(clock.now() - t0 >= Duration::from_secs(120));
    assert!(log.0.lock().unwrap().iter().any(|(_, _, w)| *w == 60));
}

/// Pass is locked, and opened again, while the import waits for the server.
struct LockMeanwhile(Mutex<Option<Arc<PassSession>>>);

impl ImportProgress for LockMeanwhile {
    fn on_progress(&self, _: u64, _: u64, waiting_secs: u64) {
        if waiting_secs == 0 {
            return;
        }
        let Some(s) = self.0.lock().unwrap().take() else {
            return;
        };
        s.lock();
        s.unlock(vec![7u8; 32]).unwrap();
        s.list_vaults().unwrap();
    }
}

#[test]
fn an_import_that_a_lock_cut_off_stops_and_the_same_file_again_adds_nothing_twice() {
    let _g = PROCESS.lock().unwrap_or_else(|e| e.into_inner());
    // One call a minute: the second half waits.
    let (s, server, _clock, vid) = setup_with(1, true);
    let run = |progress: Arc<dyn ImportProgress>| {
        s.import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(400, "pw"),
            None,
            true,
            progress,
        )
        .unwrap()
    };
    let o = run(Arc::new(LockMeanwhile(Mutex::new(Some(s.clone())))));
    assert_eq!((o.imported, o.failed.len(), o.pending.len()), (200, 0, 200));
    sums_to(&o, 400);
    let o = run(Arc::new(Log::default()));
    assert_eq!((o.imported, o.unchanged, o.pending.len()), (200, 200, 0));
    assert_eq!(server.st.lock().unwrap().items.len(), 400);
}

#[test]
fn a_bulk_revision_conflict_is_saved_through_the_merge() {
    let _g = PROCESS.lock().unwrap_or_else(|e| e.into_inner());
    let (s, server, _clock, vid) = setup_with(300, true);
    s.import_commit_progress(
        vid.clone(),
        "cxf".into(),
        cxf(10, "pw"),
        None,
        true,
        Arc::new(Log::default()),
    )
    .unwrap();
    // Another device wrote item 3 after this client's pull: bump its revision on the server only.
    {
        let mut st = server.st.lock().unwrap();
        st.revision += 1;
        let rev = st.revision;
        let id = st.items.keys().nth(3).unwrap().clone();
        let ct = st.items[&id].1.clone();
        st.items.insert(id, (rev, ct));
    }
    let o = s
        .import_commit_progress(
            vid.clone(),
            "cxf".into(),
            cxf(10, "new"),
            None,
            true,
            Arc::new(Log::default()),
        )
        .unwrap();
    assert_eq!((o.updated, o.failed.len(), o.pending.len()), (10, 0, 0));
    sums_to(&o, 10);
}
