//! Health slow (TF 2128/2129): the breach lookups ran one at a time with a 40 ms gap, and a lock emptied their cache,
//! so every unlock repeated up to 250 of them (~31 s at 85 ms each). Now up to six run at once, the local lists come
//! first, and a lock keeps the cache (sign-out empties it).
//!
//! One `#[test]` per binary on purpose: the lock epoch, the cooldown and the cache are process-wide, and parallel
//! tests in one binary would move them under each other. The timing bench is `#[ignore]`d:
//! `cargo test -p beebeeb-pass --test health_speed -- --ignored --nocapture`.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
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

const NOW: i64 = 1_000_000_000_000;

#[test]
fn breach_lookups_run_six_at_once_survive_a_lock_and_stop_on_429() {
    // 1. Six in flight, the same flags as the serial report.
    let it = items("par", 40);
    let hit = [pw(&it[3]), pw(&it[17]), pw(&it[39])];
    let stub = Stub::new(15, &hit.iter().map(String::as_str).collect::<Vec<_>>());
    let r = health::health_report_for_items_parallel(&stub, &it, NOW, health::lock_epoch(), 6)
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
    let r2 = health::health_report_for_items_parallel(&again, &it, NOW, health::lock_epoch(), 6)
        .unwrap();
    assert_eq!(again.calls(), 0, "a lock must not empty the breach cache");
    assert_eq!(r2.breached.len(), 3);

    // 3. A lock while lookups run: no report.
    let fresh = items("lock", 30);
    let slow = Stub::new(30, &[]);
    let epoch = health::lock_epoch();
    let r3 = std::thread::scope(|s| {
        let h = s.spawn(|| health::health_report_for_items_parallel(&slow, &fresh, NOW, epoch, 6));
        std::thread::sleep(Duration::from_millis(45));
        health::end_running_reports();
        h.join().unwrap()
    });
    assert!(r3.is_none(), "a locked session gets no report");
    assert!(slow.calls() < 30, "no new lookups after the lock");

    // 4. Sign-out empties the cache.
    health::clear_breach_cache();
    let after = Stub::new(1, &[]);
    health::health_report_for_items_parallel(&after, &it, NOW, health::lock_epoch(), 6).unwrap();
    assert_eq!(after.calls(), 40, "sign-out forgets the cached answers");

    // 5. A 429 stops new lookups (those in flight finish), starts the cooldown, and the report says so.
    health::clear_breach_cache();
    let many = items("rate", 60);
    let mut limited = Stub::new(5, &[]);
    limited.fail_from = Some(10);
    let r5 =
        health::health_report_for_items_parallel(&limited, &many, NOW, health::lock_epoch(), 6)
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
        NOW + 1000,
        health::lock_epoch(),
        6,
    )
    .unwrap();
    assert_eq!(cooled.calls(), 0, "no lookups during the cooldown");
    assert!(r6.breach_unavailable);
    assert_eq!(r6.old.len(), 5, "the local lists stay");
}

/// Time to the first report and to the full one: 250 new prefixes, 85 ms a lookup (the server time measured on a production node).
#[test]
#[ignore]
fn bench_250_prefixes_at_85_ms() {
    let it = items("bench", 250);
    let t = Instant::now();
    let local = health::local_report(&it, NOW);
    let first = t.elapsed();
    assert_eq!(local.old.len(), 250);

    health::clear_breach_cache();
    let stub = Stub::new(85, &[]);
    let t = Instant::now();
    let r =
        health::health_report_for_items_parallel(&stub, &it, NOW, health::lock_epoch(), 6).unwrap();
    let full = t.elapsed();
    assert_eq!(stub.calls(), 250);
    assert!(!r.breach_unavailable);

    health::clear_breach_cache();
    let serial = Stub::new(85, &[]);
    let t = Instant::now();
    block_on(health::health_report_for_items_until(
        &serial,
        &it,
        NOW,
        health::lock_epoch(),
    ))
    .unwrap();
    let one_at_a_time = t.elapsed();

    health::end_running_reports();
    let warm = Stub::new(85, &[]);
    let t = Instant::now();
    health::health_report_for_items_parallel(&warm, &it, NOW, health::lock_epoch(), 6).unwrap();
    let after_unlock = t.elapsed();
    assert_eq!(warm.calls(), 0);

    println!(
        "local report {first:?}; full, 6 in flight {full:?}; full, one at a time (no gap) {one_at_a_time:?}; \
         full after a lock {after_unlock:?}"
    );
}
