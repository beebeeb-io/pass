//! Health slow (TF 2128/2129): the breach lookups ran one at a time with a 40 ms gap, and a lock emptied their cache,
//! so every unlock repeated up to 250 of them (~31 s at 85 ms each). Now up to six run at once, the local lists come
//! first, and a lock keeps the cache (sign-out empties it).
//!
//! The lock epoch, the cooldown and the cache are process-wide, so every test here first takes its [`turn`]: one at a
//! time, each at a time of its own. The timing bench is `#[ignore]`d:
//! `cargo test -p beebeeb-pass --test health_speed -- --ignored --nocapture`.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use beebeeb_pass::TransportError;
use beebeeb_pass::health;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType};
use sha1::{Digest, Sha1};
use uuid::Uuid;

fn hex(pw: &str) -> String {
    Sha1::digest(pw.as_bytes())
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect()
}

/// A stub breach endpoint with a fixed latency. Answers `breached` passwords with a count; counts calls and the
/// most lookups it ever saw at once.
#[derive(Clone)]
struct Stub {
    latency: Duration,
    breached: Arc<HashSet<String>>,
    calls: Arc<AtomicUsize>,
    now: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
    /// Calls with this 1-based number or later answer 429.
    fail_from: Option<usize>,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Stub {
    fn new(latency_ms: u64, breached: &[&str]) -> Self {
        Stub {
            latency: Duration::from_millis(latency_ms),
            breached: Arc::new(breached.iter().map(|p| hex(p)).collect()),
            calls: Arc::default(),
            now: Arc::default(),
            peak: Arc::default(),
            fail_from: None,
            seen: Arc::default(),
        }
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl HttpDriver for Stub {
    async fn request(
        &self,
        _: &str,
        path: &str,
        _: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let cur = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(cur, Ordering::SeqCst);
        std::thread::sleep(self.latency);
        self.now.fetch_sub(1, Ordering::SeqCst);
        let prefix = path.rsplit('/').next().unwrap().to_string();
        self.seen.lock().unwrap().push(prefix.clone());
        if self.fail_from.is_some_and(|f| n >= f) {
            return Ok((429, r#"{"retry_after":120}"#.into()));
        }
        let mut body = String::from("0000000000000000000000000000000000A:0\n");
        for h in self.breached.iter().filter(|h| h.starts_with(&prefix)) {
            body.push_str(&format!("{}:7\n", &h[5..]));
        }
        Ok((200, body))
    }
}

fn login(pw: &str) -> (Uuid, Uuid, Item) {
    let mut i = Item::new(ItemType::Login, "t", 1);
    i.fields.push(Field::new("Password", FieldKind::Hidden, pw));
    (Uuid::new_v4(), Uuid::new_v4(), i)
}

/// `n` items whose passwords all have distinct 5-hex prefixes (so `n` lookups), tagged so tests do not share cache.
fn items(tag: &str, n: usize) -> Vec<(Uuid, Uuid, Item)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut k = 0;
    while out.len() < n {
        let pw = format!("{tag}-Kq7!horse-{k}");
        k += 1;
        if seen.insert(hex(&pw)[..5].to_string()) {
            out.push(login(&pw));
        }
    }
    out
}

fn pw(item: &(Uuid, Uuid, Item)) -> String {
    item.2.fields[0].value.clone()
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// The next test's turn: nobody else runs until the guard drops, the breach cache is empty, and the clock stands 30 days
/// after the test before, so a wait that one started (a 429 is not lifted by `lookups_again`) is over.
fn turn() -> (MutexGuard<'static, i64>, i64) {
    static CLOCK: Mutex<i64> = Mutex::new(1_000_000_000_000);
    let mut clock = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    *clock += 30 * 24 * 3600 * 1000;
    let now = *clock;
    health::clear_breach_cache();
    (clock, now)
}

#[test]
fn breach_lookups_run_six_at_once_survive_a_lock_and_stop_on_429() {
    let (_turn, now) = turn();
    // 1. Six in flight, the same flags as the serial report.
    let it = items("par", 40);
    let hit = [pw(&it[3]), pw(&it[17]), pw(&it[39])];
    let stub = Stub::new(15, &hit.iter().map(String::as_str).collect::<Vec<_>>());
    let r = health::health_report_for_items_parallel(&stub, &it, now, health::lock_epoch(), 6)
        .expect("not locked");
    assert_eq!(stub.calls(), 40, "one lookup per prefix");
    assert_eq!(stub.peak.load(Ordering::SeqCst), 6, "six lookups in flight");
    assert!(!r.breach_unavailable);
    let mut got: Vec<Uuid> = r.breached.iter().map(|f| f.item_id).collect();
    got.sort();
    let mut want = vec![it[3].1, it[17].1, it[39].1];
    want.sort();
    assert_eq!(got, want);

    // 2. A lock keeps the cache: the report after unlock makes no lookup and finds the same hits.
    health::end_running_reports();
    let again = Stub::new(15, &[]);
    let r2 = health::health_report_for_items_parallel(&again, &it, now, health::lock_epoch(), 6)
        .unwrap();
    assert_eq!(again.calls(), 0, "a lock must not empty the breach cache");
    assert_eq!(r2.breached.len(), 3);

    // 3. A lock while lookups run: no report.
    let fresh = items("lock", 30);
    let slow = Stub::new(30, &[]);
    let epoch = health::lock_epoch();
    let r3 = std::thread::scope(|s| {
        let h = s.spawn(|| health::health_report_for_items_parallel(&slow, &fresh, now, epoch, 6));
        std::thread::sleep(Duration::from_millis(45));
        health::end_running_reports();
        h.join().unwrap()
    });
    assert!(r3.is_none(), "a locked session gets no report");
    assert!(slow.calls() < 30, "no new lookups after the lock");

    // 4. Sign-out empties the cache.
    health::clear_breach_cache();
    let after = Stub::new(1, &[]);
    health::health_report_for_items_parallel(&after, &it, now, health::lock_epoch(), 6).unwrap();
    assert_eq!(after.calls(), 40, "sign-out forgets the cached answers");

    // 5. A 429 stops new lookups (those in flight finish), starts the cooldown, and the report says so.
    health::clear_breach_cache();
    let many = items("rate", 60);
    let mut limited = Stub::new(5, &[]);
    limited.fail_from = Some(10);
    let r5 =
        health::health_report_for_items_parallel(&limited, &many, now, health::lock_epoch(), 6)
            .unwrap();
    assert!(r5.breach_unavailable);
    assert!(
        limited.calls() <= 10 + 5,
        "at most the in-flight ones after the 429"
    );
    let cooled = Stub::new(1, &[]);
    let r6 = health::health_report_for_items_parallel(
        &cooled,
        &items("cool", 5),
        now + 1000,
        health::lock_epoch(),
        6,
    )
    .unwrap();
    assert_eq!(cooled.calls(), 0, "no lookups during the cooldown");
    assert!(r6.breach_unavailable);
    assert_eq!(r6.old.len(), 5, "the local lists stay");
}

#[test]
fn what_was_checked_is_not_asked_again() {
    let (_turn, now) = turn();
    let it = items("known", 12);
    let hit = [pw(&it[2]), pw(&it[9])];
    let stub = Stub::new(2, &hit.iter().map(String::as_str).collect::<Vec<_>>());
    let epoch = health::lock_epoch();
    let (r, known) = health::health_report_with(&stub, &it, now, epoch, 6, &[])
        .expect("not locked");
    assert_eq!(stub.calls(), 12);
    assert_eq!(known.len(), 12);
    assert!(known.iter().all(|k| k.at == now && k.updated == it.iter().find(|x| x.1 == k.item).unwrap().2.updated));
    let r_ids = |r: &health::HealthReport| {
        let mut v: Vec<Uuid> = r.breached.iter().map(|f| f.item_id).collect();
        v.sort();
        v
    };
    let mut want = vec![it[2].1, it[9].1];
    want.sort();
    assert_eq!(r_ids(&r), want);

    // Second report after a new start: the breach cache is empty, yet nothing is asked and the same items are breached.
    health::clear_breach_cache();
    let epoch = health::lock_epoch();
    let again = Stub::new(2, &[]);
    let (r2, known2) = health::health_report_with(&again, &it, now + 1000, epoch, 6, &known)
        .expect("not locked");
    assert_eq!(again.calls(), 0, "a kept answer needs no lookup");
    assert!(!r2.breach_unavailable);
    assert_eq!(r_ids(&r2), want, "the same breached items");
    assert_eq!(known2.len(), 12);
}

#[test]
fn a_changed_item_is_asked_again() {
    let (_turn, now) = turn();
    let mut it = items("changed", 5);
    let stub = Stub::new(1, &[]);
    let epoch = health::lock_epoch();
    let (_, known) = health::health_report_with(&stub, &it, now, epoch, 6, &[]).unwrap();
    assert_eq!(stub.calls(), 5);

    // One item changed: its updated moved, and its new password is breached.
    it[1].2.updated += 1;
    it[1].2.fields[0].value = "changed-new-Kq7!horse".into();
    let hit = [pw(&it[1])];
    let again = Stub::new(1, &hit.iter().map(String::as_str).collect::<Vec<_>>());
    let (r, known2) = health::health_report_with(&again, &it, now + 1000, epoch, 6, &known)
        .unwrap();
    assert_eq!(again.calls(), 1, "only the changed item is asked");
    assert_eq!(r.breached.len(), 1);
    assert_eq!(r.breached[0].item_id, it[1].1);
    let k = known2.iter().find(|k| k.item == it[1].1).unwrap();
    assert_eq!(k.updated, it[1].2.updated);
    assert_eq!(k.at, now + 1000);
    assert!(k.breached);
}

#[test]
fn after_seven_days_it_is_asked_again() {
    let (_turn, now) = turn();
    let it = items("week", 4);
    let stub = Stub::new(1, &[]);
    let epoch = health::lock_epoch();
    let (_, known) = health::health_report_with(&stub, &it, now, epoch, 6, &[]).unwrap();
    assert_eq!(stub.calls(), 4);

    // One second short of 7 days: still kept.
    let before = Stub::new(1, &[]);
    health::health_report_with(&before, &it, now + 7 * 24 * 3600 * 1000 - 1000, epoch, 6, &known)
        .unwrap();
    assert_eq!(before.calls(), 0);

    // An answer that comes from memory keeps its own time: it does not count as asked now.
    let day6 = now + 6 * 24 * 3600 * 1000;
    let (_, kept) = health::health_report_with(&before, &it, day6, epoch, 6, &[]).unwrap();
    assert_eq!(before.calls(), 0);
    assert!(kept.len() == 4 && kept.iter().all(|k| k.at == now));

    // 7 days: asked again.
    let day = 24 * 3600 * 1000;
    let after = Stub::new(1, &[]);
    let (_, known2) =
        health::health_report_with(&after, &it, now + 7 * day, epoch, 6, &known).unwrap();
    assert_eq!(after.calls(), 4, "after 7 days every item is asked again");
    assert!(known2.iter().all(|k| k.at == now + 7 * day));
}

#[test]
fn a_failed_lookup_is_not_remembered() {
    let (_turn, now) = turn();
    let it = items("failed", 3);
    let stub = Stub::new(1, &[]);
    let epoch = health::lock_epoch();
    let (_, known) = health::health_report_with(&stub, &it, now, epoch, 6, &[]).unwrap();
    assert_eq!(known.len(), 3);

    // One item changed and its lookup fails: it gets no new entry, the others keep theirs.
    let mut it2 = it.clone();
    it2[0].2.updated += 1;
    it2[0].2.fields[0].value = "failed-new-Kq7!horse".into();
    health::clear_breach_cache();
    let epoch = health::lock_epoch();
    let mut failing = Stub::new(1, &[]);
    failing.fail_from = Some(1);
    let (r, known2) =
        health::health_report_with(&failing, &it2, now + 1000, epoch, 6, &known).unwrap();
    assert!(r.breach_unavailable);
    assert!(failing.calls() >= 1);
    let k = known2.iter().find(|k| k.item == it2[0].1).unwrap();
    assert_eq!(k.updated, it[0].2.updated, "the old entry stays, not the failed lookup");
    assert!(k.at == now);
    // The other two unchanged items are kept as they were.
    assert_eq!(known2.len(), 3);

    // Next time after the cooldown, with the lookup answered: the failed item is asked again and remembered.
    health::clear_breach_cache();
    let epoch = health::lock_epoch();
    let ok = Stub::new(1, &[]);
    let later = now + 1_000_000;
    let (_, known3) =
        health::health_report_with(&ok, &it2, later, epoch, 6, &known2).unwrap();
    assert!(ok.calls() >= 1);
    let k = known3.iter().find(|k| k.item == it2[0].1).unwrap();
    assert_eq!(k.updated, it2[0].2.updated);
    assert_eq!(k.at, later);
}

/// Time to the first report and to the full one: 250 new prefixes, 85 ms a lookup (the server time measured on a production node).
#[test]
#[ignore]
fn bench_250_prefixes_at_85_ms() {
    let (_turn, now) = turn();
    let it = items("bench", 250);
    let t = Instant::now();
    let local = health::local_report(&it, now);
    let first = t.elapsed();
    assert_eq!(local.old.len(), 250);

    health::clear_breach_cache();
    let stub = Stub::new(85, &[]);
    let t = Instant::now();
    let r =
        health::health_report_for_items_parallel(&stub, &it, now, health::lock_epoch(), 6).unwrap();
    let full = t.elapsed();
    assert_eq!(stub.calls(), 250);
    assert!(!r.breach_unavailable);

    health::clear_breach_cache();
    let serial = Stub::new(85, &[]);
    let t = Instant::now();
    block_on(health::health_report_for_items_until(
        &serial,
        &it,
        now,
        health::lock_epoch(),
    ))
    .unwrap();
    let one_at_a_time = t.elapsed();

    health::end_running_reports();
    let warm = Stub::new(85, &[]);
    let t = Instant::now();
    health::health_report_for_items_parallel(&warm, &it, now, health::lock_epoch(), 6).unwrap();
    let after_unlock = t.elapsed();
    assert_eq!(warm.calls(), 0);

    println!(
        "local report {first:?}; full, 6 in flight {full:?}; full, one at a time (no gap) {one_at_a_time:?}; \
         full after a lock {after_unlock:?}"
    );
}
