//! Password health: weak (zxcvbn), reused, http, missing 2FA, old and breached (k-anonymity via our own
//! `GET /v1/pass/breach/{prefix}`; the password never leaves the device).
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use uuid::Uuid;

use crate::api::PassTransport;
use crate::auth::AuthSession;
use crate::cache::PassCache;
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
        if item.trashed.is_some() {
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
/// it with no session lock held (the lookups are network and paced).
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

/// Forgets every cached breach answer and marks the session as locked for running reports. Called on lock and
/// sign-out (the cache holds the 5-hex SHA-1 prefixes of the user's passwords).
pub fn clear_breach_cache() {
    LOCK_EPOCH.fetch_add(1, Ordering::SeqCst);
    breach_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

/// As [`health_report_for_items`], but stops between steps and returns `None` once the session locked or signed
/// out (the epoch moved past `epoch`): no result for a locked session. The caller then drops `items`.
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
    // One lookup per distinct 5-hex prefix, never per item: the server allows 600 a hour per user, and each answer
    // is padded to 64 KiB. A failed lookup ends the breach check (no loop of retries); the other lists stay.
    let mut prefixes: BTreeMap<String, Vec<(String, Vec<usize>)>> = BTreeMap::new();
    for (i, (_, _, item)) in items.iter().enumerate() {
        if item.trashed.is_some() {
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
    let mut hits: Vec<usize> = Vec::new();
    let mut fresh = 0usize;
    for (prefix, group) in &prefixes {
        if locked() {
            return None;
        }
        let cached = breach_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(prefix)
            .cloned();
        let found = match cached {
            Some(f) => f,
            None => {
                if fresh >= MAX_LOOKUPS || now_ms < COOLDOWN_UNTIL.load(Ordering::Relaxed) {
                    report.breach_unavailable = true;
                    break;
                }
                if fresh > 0 {
                    pace();
                }
                fresh += 1;
                match fetch_range(driver, prefix).await {
                    Ok(f) => {
                        if locked() {
                            // Do not refill the cache a lock just cleared.
                            return None;
                        }
                        breach_cache()
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(prefix.clone(), f.clone());
                        f
                    }
                    Err(e) => {
                        COOLDOWN_UNTIL
                            .store(now_ms.saturating_add(cooldown_ms(&e)), Ordering::Relaxed);
                        report.breach_unavailable = true;
                        break;
                    }
                }
            }
        };
        for (suffix, idx) in group {
            if found
                .iter()
                .any(|(s, c)| s.eq_ignore_ascii_case(suffix) && *c > 0)
            {
                hits.extend(idx);
            }
        }
    }
    if locked() {
        return None;
    }
    hits.sort_unstable();
    for i in hits {
        report.breached.push(Flag {
            vault_id: items[i].0,
            item_id: items[i].1,
        });
    }
    Some(report)
}

/// New lookups one report may make (the server's limit is 600 an hour; the rest is cached and finished next time).
const MAX_LOOKUPS: usize = 250;
/// No lookups before this time (ms) after a failed one.
static COOLDOWN_UNTIL: AtomicI64 = AtomicI64::new(0);

type Range = Vec<(String, u32)>;

fn breach_cache() -> &'static Mutex<HashMap<String, Range>> {
    static C: OnceLock<Mutex<HashMap<String, Range>>> = OnceLock::new();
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

/// A short gap between lookups, so 250 of them do not arrive as one burst.
fn pace() {
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::sleep(std::time::Duration::from_millis(40));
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
