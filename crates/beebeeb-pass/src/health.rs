//! Password health: weak (zxcvbn), reused, http, missing 2FA, old and breached (k-anonymity via our own
//! `GET /v1/pass/breach/{prefix}`; the password never leaves the device).
use std::collections::{BTreeMap, HashMap, HashSet};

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

/// Reads the synced cache (sync the vaults first); only the 5-hex SHA-1 prefix of each distinct
/// password goes to the server, the suffix is compared here.
pub async fn health_report<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    now_ms: i64,
) -> Result<HealthReport, PassError> {
    let mut items = Vec::new();
    for vid in vault_ids {
        for (iid, cached) in client.cache().list_items(vid)? {
            items.push((*vid, iid, cached.item));
        }
    }
    let mut report = classify(&items, now_ms);
    let mut verdict: HashMap<&str, bool> = HashMap::new();
    for (vault_id, item_id, item) in &items {
        if item.trashed.is_some() {
            continue;
        }
        let Some(pw) = password_of(item) else {
            continue;
        };
        let hit = match verdict.get(pw) {
            Some(h) => *h,
            None => {
                let h = breach_check(auth, pw).await? > 0;
                verdict.insert(pw, h);
                h
            }
        };
        if hit {
            report.breached.push(Flag {
                vault_id: *vault_id,
                item_id: *item_id,
            });
        }
    }
    Ok(report)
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
    // Fail-open: 404 `no_data` (no row for this prefix) and 503 (this node has no corpus loaded) both read as "not breached".
    if (status == 404 && body.contains("no_data")) || status == 503 {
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
