//! Password health: weak (zxcvbn), reused, http, missing 2FA, old and breached (k-anonymity via our own
//! `GET /v1/pass/breach/{prefix}`; the password never leaves the device).
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use uuid::Uuid;

use crate::api::PassTransport;
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::entry_guard::is_protected;
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;
use crate::model::{FieldKind, Item, ItemType};
use crate::sync::SyncClient;

/// A flagged item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flag {
    pub vault_id: Uuid,
    pub item_id: Uuid,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HealthReport {
    pub weak: Vec<Flag>,
    /// Groups of items that share a password.
    pub reused: Vec<Vec<Flag>>,
    pub http: Vec<Flag>,
    #[serde(rename = "missing2fa")]
    pub missing_2fa: Vec<Flag>,
    pub old: Vec<Flag>,
    pub breached: Vec<Flag>,
    /// True when the breach lookup could not run or finished only in part (rate limit, offline, server error):
    /// `breached` then holds what was found, and every other list is complete.
    #[serde(default)]
    pub breach_unavailable: bool,
}

/// An item's breach answer from an earlier report, kept by the host so a new start does not ask the same lists again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    pub item: Uuid,
    pub updated: i64,
    /// When the lookup was answered (ms since the epoch).
    pub at: i64,
    pub breached: bool,
}

/// How long an answer is used, kept by the host or in the breach cache, before the lookup is made again: 7 days.
const KNOWN_FRESH_MS: i64 = 7 * 24 * 3600 * 1000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Strength {
    /// zxcvbn score 0..=4.
    pub score: u8,
    pub bits: f64,
}

const YEAR_MS: i64 = 365 * 24 * 3600 * 1000;
const DOMAINS: &str = include_str!("../data/2fa-domains.txt");

fn tfa_domains() -> HashSet<&'static str> {
    DOMAINS
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// Not in the report: trash, and the Beebeeb Pass entry (its password is not judged or looked up).
fn skipped(item: &Item) -> bool {
    item.trashed.is_some() || is_protected(item)
}

/// The item's password: a hidden field called "password", or for a password item its first hidden field.
fn password_of(item: &Item) -> Option<&str> {
    let by_name = item
        .fields
        .iter()
        .find(|f| f.kind == FieldKind::Hidden && f.name.eq_ignore_ascii_case("password"));
    let f = by_name.or_else(|| {
        (item.item_type == ItemType::Password)
            .then(|| item.fields.iter().find(|f| f.kind == FieldKind::Hidden))
            .flatten()
    })?;
    (!f.value.is_empty()).then_some(f.value.as_str())
}

fn host_of(url: &str) -> Option<String> {
    let u = url.trim();
    let rest = match u.find("://") {
        Some(i) => &u[i + 3..],
        None => u,
    };
    let auth = rest.split(['/', '?', '#']).next()?;
    let auth = auth.rsplit('@').next()?;
    let host = auth
        .split(':')
        .next()?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// True when `host` is a listed domain or a subdomain of one.
fn listed(host: &str, domains: &HashSet<&str>) -> bool {
    let mut h = host;
    loop {
        if domains.contains(h) {
            return true;
        }
        match h.split_once('.') {
            Some((_, rest)) if rest.contains('.') => h = rest,
            _ => return false,
        }
    }
}

fn is_http(url: &str) -> bool {
    url.trim_start()
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
}

/// Pure classification of already-opened items (everything except the breach lookups).
fn classify(items: &[(Uuid, Uuid, Item)], now_ms: i64) -> HealthReport {
    let domains = tfa_domains();
    let mut r = HealthReport::default();
    let mut by_pw: BTreeMap<&str, Vec<Flag>> = BTreeMap::new();
    for (vault_id, item_id, item) in items {
        if skipped(item) {
            continue;
        }
        let flag = Flag {
            vault_id: *vault_id,
            item_id: *item_id,
        };
        if let Some(pw) = password_of(item) {
            if strength(pw).score < 3 {
                r.weak.push(flag.clone());
            }
            by_pw.entry(pw).or_default().push(flag.clone());
        }
        if item.item_type == ItemType::Login {
            if item.urls.iter().any(|u| is_http(u)) {
                r.http.push(flag.clone());
            }
            let has_totp = item.totp.as_deref().is_some_and(|t| !t.trim().is_empty());
            if !has_totp
                && item
                    .urls
                    .iter()
                    .filter_map(|u| host_of(u))
                    .any(|h| listed(&h, &domains))
            {
                r.missing_2fa.push(flag.clone());
            }
        }
        if now_ms.saturating_sub(item.updated) > YEAR_MS {
            r.old.push(flag);
        }
    }
    r.reused = by_pw.into_values().filter(|g| g.len() > 1).collect();
    r
}

/// Health of already-opened items without the breach check (no network): weak, reused, http, missing 2FA, old.
/// `breached` stays empty. For vaults that are local-only or offline.
pub fn local_report(items: &[(Uuid, Uuid, Item)], now_ms: i64) -> HealthReport {
    classify(items, now_ms)
}

/// [`local_report`] over the cache of the given vaults.
pub fn local_report_from_cache<C: PassCache>(
    cache: &C,
    vault_ids: &[Uuid],
    now_ms: i64,
) -> Result<HealthReport, PassError> {
    let mut items = Vec::new();
    for vid in vault_ids {
        for (iid, cached) in cache.list_items(vid)? {
            items.push((*vid, iid, cached.item));
        }
    }
    Ok(classify(&items, now_ms))
}

/// The opened items of the given vaults, read from the cache (sync the vaults first). Cheap and offline: a host that
/// shares its session behind a lock takes it for this call only, then runs [`health_report_for_items`] without it.
pub fn collect_items<C: PassCache>(
    cache: &C,
    vault_ids: &[Uuid],
) -> Result<Vec<(Uuid, Uuid, Item)>, PassError> {
    let mut items = Vec::new();
    for vid in vault_ids {
        for (iid, cached) in cache.list_items(vid)? {
            items.push((*vid, iid, cached.item));
        }
    }
    Ok(items)
}

/// Reads the synced cache (sync the vaults first); only the 5-hex SHA-1 prefix of each distinct
/// password goes to the server, the suffix is compared here.
pub async fn health_report<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    now_ms: i64,
) -> Result<HealthReport, PassError> {
    let items = collect_items(client.cache(), vault_ids)?;
    Ok(health_report_for_items(auth.driver(), &items, now_ms).await)
}

/// Classification plus the breach lookups over already-collected items. Needs only the HTTP driver, so a host can call
/// it with no session lock held (the lookups are network).
pub async fn health_report_for_items<D: HttpDriver>(
    driver: &D,
    items: &[(Uuid, Uuid, Item)],
    now_ms: i64,
) -> HealthReport {
    health_report_for_items_until(driver, items, now_ms, lock_epoch())
        .await
        .unwrap_or_default()
}

/// Bumped on every lock and sign-out (and by [`clear_breach_cache`]). A host reads it while it still holds the
/// session lock, next to the items it collects, and hands it to [`health_report_for_items_until`].
static LOCK_EPOCH: AtomicU64 = AtomicU64::new(0);

pub fn lock_epoch() -> u64 {
    LOCK_EPOCH.load(Ordering::SeqCst)
}

/// Stops every running report (they return `None` and drop their items). Called on lock. The breach cache stays:
/// it holds only public range answers keyed by 5-hex SHA-1 prefixes that already went to the server (k-anonymity,
/// about 20 bits of a hash each, never a suffix of ours), in memory only, so a report after unlock does not repeat up
/// to 250 lookups. It is forgotten on sign-out ([`clear_breach_cache`]) and when the app process ends.
pub fn end_running_reports() {
    LOCK_EPOCH.fetch_add(1, Ordering::SeqCst);
}

/// Stops every running report and forgets every cached breach answer. Called on sign-out, so the next account
/// starts with no trace of this one's prefixes.
pub fn clear_breach_cache() {
    end_running_reports();
    breach_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

/// The person asked for a new check: what is left of the wait after a failed lookup goes, unless the server itself
/// asked to wait (429).
pub fn lookups_again() {
    if !WAIT_ASKED.load(Ordering::Relaxed) {
        COOLDOWN_UNTIL.store(0, Ordering::Relaxed);
    }
}

/// Distinct 5-hex prefixes of the items' passwords, each with its distinct suffixes and the items behind them. One
/// lookup per prefix, never per item: the server allows 600 a hour per user, and each answer is padded to 64 KiB.
type Plan = BTreeMap<String, Vec<(String, Vec<usize>)>>;

fn breach_plan(items: &[(Uuid, Uuid, Item)]) -> Plan {
    breach_plan_except(items, &HashSet::new())
}

fn breach_plan_except(items: &[(Uuid, Uuid, Item)], except: &HashSet<usize>) -> Plan {
    let mut prefixes = Plan::new();
    for (i, (_, _, item)) in items.iter().enumerate() {
        if except.contains(&i) || skipped(item) {
            continue;
        }
        let Some(pw) = password_of(item) else {
            continue;
        };
        let (prefix, suffix) = sha1_split(pw);
        let group = prefixes.entry(prefix).or_default();
        match group.iter_mut().find(|(s, _)| *s == suffix) {
            Some((_, idx)) => idx.push(i),
            None => group.push((suffix, vec![i])),
        }
    }
    prefixes
}

/// The answer in the breach cache with the time it was given, while it is younger than [`KNOWN_FRESH_MS`].
fn cached_range(prefix: &str, now_ms: i64) -> Option<(Range, i64)> {
    breach_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(prefix)
        .filter(|(_, at)| now_ms.saturating_sub(*at) < KNOWN_FRESH_MS)
        .cloned()
}

fn cache_range(prefix: &str, range: &Range, now_ms: i64) {
    breach_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(prefix.to_string(), (range.clone(), now_ms));
}

fn add_hits(group: &[(String, Vec<usize>)], found: &Range, hits: &mut Vec<usize>) {
    for (suffix, idx) in group {
        if found
            .iter()
            .any(|(s, c)| s.eq_ignore_ascii_case(suffix) && *c > 0)
        {
            hits.extend(idx);
        }
    }
}

fn push_hits(report: &mut HealthReport, items: &[(Uuid, Uuid, Item)], mut hits: Vec<usize>) {
    hits.sort_unstable();
    hits.dedup();
    for i in hits {
        report.breached.push(Flag {
            vault_id: items[i].0,
            item_id: items[i].1,
        });
    }
}

/// As [`health_report_for_items`], but stops between steps and returns `None` once the session locked or signed
/// out (the epoch moved past `epoch`): no result for a locked session. The caller then drops `items`.
/// One lookup at a time (wasm has no threads); native hosts use [`health_report_for_items_parallel`].
pub async fn health_report_for_items_until<D: HttpDriver>(
    driver: &D,
    items: &[(Uuid, Uuid, Item)],
    now_ms: i64,
    epoch: u64,
) -> Option<HealthReport> {
    let locked = || lock_epoch() != epoch;
    if locked() {
        return None;
    }
    let mut report = classify(items, now_ms);
    // A failed lookup ends the lookups (no loop of retries); answers held already still count, and the other lists stay.
    let prefixes = breach_plan(items);
    let mut hits: Vec<usize> = Vec::new();
    let mut fresh = 0usize;
    let mut failed = false;
    for (prefix, group) in &prefixes {
        if locked() {
            return None;
        }
        let found = match cached_range(prefix, now_ms) {
            Some((f, _)) => f,
            None => {
                if failed || fresh >= MAX_LOOKUPS || now_ms < COOLDOWN_UNTIL.load(Ordering::Relaxed) {
                    report.breach_unavailable = true;
                    continue;
                }
                fresh += 1;
                match fetch_range(driver, prefix).await {
                    Ok(f) => {
                        cache_range(prefix, &f, now_ms);
                        f
                    }
                    // A lock stops the lookup that runs: that says nothing about the server, so no wait starts.
                    Err(_) if locked() => return None,
                    Err(e) => {
                        WAIT_ASKED.store(
                            matches!(
                                &e,
                                PassError::Transport(TransportError::Http { status: 429, .. })
                            ),
                            Ordering::Relaxed,
                        );
                        COOLDOWN_UNTIL
                            .store(now_ms.saturating_add(cooldown_ms(&e)), Ordering::Relaxed);
                        report.breach_unavailable = true;
                        failed = true;
                        continue;
                    }
                }
            }
        };
        add_hits(group, &found, &mut hits);
    }
    if locked() {
        return None;
    }
    push_hits(&mut report, items, hits);
    Some(report)
}

/// Breach lookups the native report keeps in flight at once. With about 85 ms a lookup, 250 new prefixes take about
/// 3.5 s instead of the 31 s one at a time with a 40 ms gap took (TF 2128). Six also bounds the burst the server sees.
#[cfg(not(target_arch = "wasm32"))]
pub const LOOKUPS_IN_FLIGHT: usize = 6;

/// As [`health_report_for_items_until`], with up to `in_flight` lookups running at once on scoped threads (the
/// native drivers answer synchronously). Cached prefixes need no lookup. A failed lookup (429, 503, offline) starts
/// the cooldown and stops new lookups; those already in flight finish, and the report says `breach_unavailable`.
#[cfg(not(target_arch = "wasm32"))]
pub fn health_report_for_items_parallel<D: HttpDriver + Clone + Send>(
    driver: &D,
    items: &[(Uuid, Uuid, Item)],
    now_ms: i64,
    epoch: u64,
    in_flight: usize,
) -> Option<HealthReport> {
    health_report_with(driver, items, now_ms, epoch, in_flight, &[]).map(|(r, _)| r)
}

/// As [`health_report_for_items_parallel`], told what was looked up before (`known`, from an earlier report). An
/// item whose `updated` is the same as in `known` and whose `at` is less than 7 days ago is not looked up again and
/// counts as `breached` says. Returns the report and the next `known`: the entries still present, plus one for each
/// item whose lookup was answered now (an item whose lookup failed gets none).
#[cfg(not(target_arch = "wasm32"))]
pub fn health_report_with<D: HttpDriver + Clone + Send>(
    driver: &D,
    items: &[(Uuid, Uuid, Item)],
    now_ms: i64,
    epoch: u64,
    in_flight: usize,
    known: &[Checked],
) -> Option<(HealthReport, Vec<Checked>)> {
    use std::sync::atomic::AtomicUsize;
    let locked = || lock_epoch() != epoch;
    if locked() {
        return None;
    }
    let mut report = classify(items, now_ms);
    let present: HashSet<Uuid> = items.iter().map(|(_, id, _)| *id).collect();
    let mut by_item: HashMap<Uuid, &Checked> = HashMap::new();
    for k in known {
        by_item.entry(k.item).or_insert(k);
    }
    let mut fresh_idx: HashSet<usize> = HashSet::new();
    let mut fresh_hits: Vec<usize> = Vec::new();
    for (i, (_, id, item)) in items.iter().enumerate() {
        if skipped(item) {
            continue;
        }
        let Some(k) = by_item.get(id) else {
            continue;
        };
        if k.updated == item.updated && now_ms.saturating_sub(k.at) < KNOWN_FRESH_MS {
            fresh_idx.insert(i);
            if k.breached {
                fresh_hits.push(i);
            }
        }
    }
    push_hits(&mut report, items, fresh_hits);
    let prefixes = breach_plan_except(items, &fresh_idx);
    let mut found: HashMap<&str, (Range, i64)> = HashMap::new();
    let mut todo: Vec<&str> = Vec::new();
    for prefix in prefixes.keys() {
        match cached_range(prefix, now_ms) {
            Some(r) => {
                found.insert(prefix, r);
            }
            None => todo.push(prefix),
        }
    }
    if todo.len() > MAX_LOOKUPS {
        todo.truncate(MAX_LOOKUPS);
        report.breach_unavailable = true;
    }
    if !todo.is_empty() && now_ms < COOLDOWN_UNTIL.load(Ordering::Relaxed) {
        todo.clear();
        report.breach_unavailable = true;
    }
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let got: Mutex<Vec<(&str, (Range, i64))>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..in_flight.max(1).min(todo.len()) {
            let d = driver.clone();
            let (next, failed, got, todo, locked) = (&next, &failed, &got, &todo, &locked);
            s.spawn(move || {
                loop {
                    if failed.load(Ordering::SeqCst) || locked() {
                        break;
                    }
                    let Some(prefix) = todo.get(next.fetch_add(1, Ordering::SeqCst)) else {
                        break;
                    };
                    match block_on(fetch_range(&d, prefix)) {
                        Ok(r) => {
                            cache_range(prefix, &r, now_ms);
                            got.lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .push((prefix, (r, now_ms)));
                        }
                        Err(e) => {
                            WAIT_ASKED.store(
                                matches!(
                                    &e,
                                    PassError::Transport(TransportError::Http { status: 429, .. })
                                ),
                                Ordering::Relaxed,
                            );
                            COOLDOWN_UNTIL
                                .store(now_ms.saturating_add(cooldown_ms(&e)), Ordering::Relaxed);
                            failed.store(true, Ordering::SeqCst);
                        }
                    }
                }
            });
        }
    });
    if locked() {
        return None;
    }
    if failed.load(Ordering::SeqCst) {
        report.breach_unavailable = true;
    }
    found.extend(got.into_inner().unwrap_or_else(|e| e.into_inner()));
    let mut hits = Vec::new();
    for (prefix, group) in &prefixes {
        if let Some((r, _)) = found.get(prefix.as_str()) {
            add_hits(group, r, &mut hits);
        }
    }
    let hit_set: HashSet<usize> = hits.iter().copied().collect();
    let mut newly: HashMap<Uuid, Checked> = HashMap::new();
    for (i, (_, id, item)) in items.iter().enumerate() {
        if fresh_idx.contains(&i) || skipped(item) {
            continue;
        }
        let Some(pw) = password_of(item) else {
            continue;
        };
        let (prefix, _) = sha1_split(pw);
        let Some((_, at)) = found.get(prefix.as_str()) else {
            continue;
        };
        newly.insert(
            *id,
            Checked {
                item: *id,
                updated: item.updated,
                at: *at,
                breached: hit_set.contains(&i),
            },
        );
    }
    push_hits(&mut report, items, hits);
    let mut out: Vec<Checked> = Vec::new();
    let mut seen: HashSet<Uuid> = HashSet::new();
    for k in known {
        if present.contains(&k.item) && !newly.contains_key(&k.item) && seen.insert(k.item) {
            out.push(k.clone());
        }
    }
    for (_, id, _) in items {
        if let Some(k) = newly.get(id)
            && seen.insert(*id)
        {
            out.push(k.clone());
        }
    }
    Some((report, out))
}

/// Polls a future that completes without waiting (the native drivers answer synchronously).
#[cfg(not(target_arch = "wasm32"))]
fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

/// New lookups one report may make (the server's limit is 600 an hour; the rest is cached and finished next time).
const MAX_LOOKUPS: usize = 250;
/// No lookups before this time (ms) after a failed one.
static COOLDOWN_UNTIL: AtomicI64 = AtomicI64::new(0);
/// The last failed lookup was a 429: the server asked for that wait.
static WAIT_ASKED: AtomicBool = AtomicBool::new(false);

type Range = Vec<(String, u32)>;

/// Each prefix's range with the time it was answered (ms since the epoch).
type Ranges = HashMap<String, (Range, i64)>;

fn breach_cache() -> &'static Mutex<Ranges> {
    static C: OnceLock<Mutex<Ranges>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// How long to leave the endpoint alone after a failed lookup: the server's `retry_after` (seconds) on a 429,
/// else 30 minutes for a 429, 10 minutes for anything else (503 `unavailable`: no corpus on that node).
fn cooldown_ms(e: &PassError) -> i64 {
    match e {
        PassError::Transport(TransportError::Http { status: 429, body }) => {
            let secs = serde_json::from_str::<serde_json::Value>(body)
                .ok()
                .and_then(|v| v.get("retry_after").and_then(|r| r.as_i64()))
                .unwrap_or(30 * 60);
            secs.clamp(60, 3600) * 1000
        }
        _ => 10 * 60 * 1000,
    }
}

fn sha1_split(password: &str) -> (String, String) {
    let hex: String = Sha1::digest(password.as_bytes())
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    let (p, s) = hex.split_at(5);
    (p.to_string(), s.to_string())
}

/// The non-zero rows of one prefix's range; `404 no_data` reads as an empty range.
async fn fetch_range<D: HttpDriver>(driver: &D, prefix: &str) -> Result<Range, PassError> {
    let (status, body) = driver
        .request("GET", &format!("/v1/pass/breach/{prefix}"), None)
        .await?;
    // 404 `no_data`: the corpus is loaded and has no row for this prefix. A 503 is NOT an empty range: the node has
    // no corpus, so "not breached" would be a false answer; it is an error and ends the check.
    if status == 404 && body.contains("no_data") {
        return Ok(Vec::new());
    }
    if !(200..300).contains(&status) {
        return Err(PassError::Transport(TransportError::Http { status, body }));
    }
    Ok(body
        .lines()
        .filter_map(|line| {
            let (s, count) = line.trim().split_once(':').unwrap_or((line.trim(), "1"));
            let c = count.trim().parse::<u32>().unwrap_or(1);
            (c > 0).then(|| (s.to_string(), c))
        })
        .collect())
}

/// Number of times `password` appears in the breach corpus (0 = not found). Sends only the first five
/// hex characters of its SHA-1.
pub async fn breach_check<D: HttpDriver>(
    auth: &AuthSession<D>,
    password: &str,
) -> Result<u32, PassError> {
    let hex: String = Sha1::digest(password.as_bytes())
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    let (prefix, suffix) = hex.split_at(5);
    let (status, body) = auth
        .driver()
        .request("GET", &format!("/v1/pass/breach/{prefix}"), None)
        .await?;
    // 404 `no_data` (no row for this prefix) reads as "not breached"; a 503 (no corpus on this node) is an error.
    if status == 404 && body.contains("no_data") {
        return Ok(0);
    }
    if !(200..300).contains(&status) {
        return Err(PassError::Transport(TransportError::Http { status, body }));
    }
    for line in body.lines() {
        let (s, count) = line.trim().split_once(':').unwrap_or((line.trim(), "1"));
        if s.eq_ignore_ascii_case(suffix) {
            // Padding rows carry a count of 0.
            return Ok(count.trim().parse::<u32>().unwrap_or(1));
        }
    }
    Ok(0)
}

pub fn strength(password: &str) -> Strength {
    let e = zxcvbn::zxcvbn(password, &[]);
    Strength {
        score: u8::from(e.score()),
        bits: e.guesses_log10() * std::f64::consts::LOG2_10,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Answers every lookup with `status` and counts them.
    struct Fails {
        status: u16,
        calls: Cell<usize>,
    }

    impl HttpDriver for Fails {
        async fn request(
            &self,
            _: &str,
            _: &str,
            _: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            self.calls.set(self.calls.get() + 1);
            Ok((self.status, "{}".into()))
        }
    }

    #[test]
    fn a_new_check_asks_again_after_a_503_and_waits_after_a_429() {
        let mut item = Item::new(ItemType::Login, "Mail", 1_000_000);
        item.fields.push(crate::model::Field::new(
            "Password",
            FieldKind::Hidden,
            "k9#Vq!2mZr$Lw8@xPt5&Nb",
        ));
        let items = [(Uuid::new_v4(), Uuid::new_v4(), item)];
        let driver = |status| Fails {
            status,
            calls: Cell::new(0),
        };
        // A test beside this one may lock a session, which ends a report: then it runs once more.
        let check = |d: &Fails| loop {
            let run = health_report_for_items_until(d, &items, 1_000_000, lock_epoch());
            if let Some(r) = block_on(run) {
                assert!(r.breach_unavailable);
                break;
            }
        };

        let down = driver(503);
        check(&down);
        check(&down);
        assert_eq!(down.calls.get(), 1, "the wait after a 503 holds by itself");
        lookups_again();
        let busy = driver(429);
        check(&busy);
        assert_eq!(busy.calls.get(), 1, "a new check asks again after a 503");
        lookups_again();
        check(&busy);
        assert_eq!(busy.calls.get(), 1, "the wait after a 429 stays");
    }
}
