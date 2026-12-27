//! Sessions, devices and the activity log; the `revoke` secret that lets a locked browser sign itself out.
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::auth::AuthSession;
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub device_name: String,
    pub client: String,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityEntry {
    pub id: String,
    pub kind: String,
    pub at: i64,
    pub device_name: Option<String>,
    pub ip_region: Option<String>,
}

/// One page of activity plus the cursor for the next (None = end).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityPage {
    pub entries: Vec<ActivityEntry>,
    pub next: Option<String>,
}

const SESSIONS: &str = "/v1/account/sessions";

fn bad(what: &str) -> PassError {
    PassError::Transport(TransportError::Network(format!("bad response: {what}")))
}

fn ok(status: u16, body: &str) -> Result<String, PassError> {
    if (200..300).contains(&status) {
        Ok(body.to_string())
    } else {
        Err(PassError::Transport(TransportError::Http {
            status,
            body: body.to_string(),
        }))
    }
}

async fn get<D: HttpDriver>(auth: &AuthSession<D>, path: &str) -> Result<Value, PassError> {
    let (st, text) = auth.driver().request("GET", path, None).await?;
    let text = ok(st, &text)?;
    serde_json::from_str(&text).map_err(|_| bad(path))
}

async fn send<D: HttpDriver>(
    auth: &AuthSession<D>,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> Result<(), PassError> {
    let (st, text) = auth
        .driver()
        .request(method, path, body.map(|b| b.to_string()))
        .await?;
    ok(st, &text).map(|_| ())
}

/// RFC 3339 (`2026-11-18T10:20:30.123+01:00`, `Z`) or a number (ms) to unix milliseconds; 0 if absent.
fn millis(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(s)) => parse_rfc3339(s).unwrap_or(0),
        _ => 0,
    }
}

pub(crate) fn parse_rfc3339(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, sec) = (
        n(0..4)?,
        n(5..7)?,
        n(8..10)?,
        n(11..13)?,
        n(14..16)?,
        n(17..19)?,
    );
    let mut i = 19;
    let mut ms = 0i64;
    if b.get(i) == Some(&b'.') {
        let start = i + 1;
        i = start;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let frac = &s[start..i.min(start + 3)];
        ms = frac.parse::<i64>().ok()? * 10i64.pow(3 - frac.len() as u32);
    }
    let off = match b.get(i) {
        None | Some(b'Z') | Some(b'z') => 0,
        Some(c @ (b'+' | b'-')) => {
            let oh = n(i + 1..i + 3)?;
            let om = n(i + 4..i + 6).unwrap_or(0);
            let o = oh * 3600 + om * 60;
            if *c == b'+' { o } else { -o }
        }
        _ => return None,
    };
    // days from civil (Howard Hinnant)
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(((days * 86400 + h * 3600 + mi * 60 + sec - off) * 1000) + ms)
}

fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

fn list<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>, PassError> {
    v.get(key).and_then(Value::as_array).ok_or_else(|| bad(key))
}

fn session_of(r: &Value) -> Result<SessionInfo, PassError> {
    Ok(SessionInfo {
        id: text(r, "id").ok_or_else(|| bad("id"))?,
        device_name: text(r, "device_name")
            .or_else(|| text(r, "name"))
            .unwrap_or_default(),
        client: text(r, "client")
            .or_else(|| text(r, "device_kind"))
            .or_else(|| text(r, "kind"))
            .unwrap_or_default(),
        created_at: millis(r.get("created_at")),
        last_seen_at: millis(r.get("last_active_at").or_else(|| r.get("last_seen_at"))),
        current: r
            .get("is_current")
            .or_else(|| r.get("current"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

pub async fn sessions<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<SessionInfo>, PassError> {
    let v = get(auth, SESSIONS).await?;
    list(&v, "sessions")?.iter().map(session_of).collect()
}

pub async fn revoke_session<D: HttpDriver>(
    auth: &AuthSession<D>,
    id: &str,
) -> Result<(), PassError> {
    if id.is_empty() || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
        return Err(PassError::Format("bad session id".into()));
    }
    send(auth, "DELETE", &format!("{SESSIONS}/{id}"), None).await
}

/// Revokes every session except this one (`POST /account/sessions/revoke-all-others`).
pub async fn revoke_others<D: HttpDriver>(auth: &AuthSession<D>) -> Result<(), PassError> {
    send(auth, "POST", "/v1/account/sessions/revoke-all-others", None).await
}

/// Revokes every session including this one (`POST /auth/logout-all`); the caller then signs out locally.
pub async fn revoke_all<D: HttpDriver>(auth: &AuthSession<D>) -> Result<(), PassError> {
    send(auth, "POST", "/v1/auth/logout-all", None).await
}

pub async fn devices<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<SessionInfo>, PassError> {
    let v = get(auth, "/v1/account/devices").await?;
    list(&v, "devices")?.iter().map(session_of).collect()
}

pub async fn activity<D: HttpDriver>(
    auth: &AuthSession<D>,
    cursor: Option<&str>,
) -> Result<ActivityPage, PassError> {
    let path = match cursor {
        Some(c) => {
            let enc: String = c
                .bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                        (b as char).to_string()
                    }
                    _ => format!("%{b:02X}"),
                })
                .collect();
            format!("/v1/account/activity?cursor={enc}")
        }
        None => "/v1/account/activity".to_string(),
    };
    let v = get(auth, &path).await?;
    let entries = list(&v, "events")?
        .iter()
        .map(|r| {
            Ok(ActivityEntry {
                id: text(r, "id").ok_or_else(|| bad("id"))?,
                kind: text(r, "type")
                    .or_else(|| text(r, "kind"))
                    .unwrap_or_default(),
                at: millis(r.get("created_at")),
                device_name: text(r, "device"),
                ip_region: text(r, "country_code"),
            })
        })
        .collect::<Result<Vec<_>, PassError>>()?;
    let next = text(&v, "next").or_else(|| text(&v, "next_cursor"));
    Ok(ActivityPage { entries, next })
}

/// `POST /v1/pass/devices {device_id, revoke_hash}`; returns the 32-byte revoke secret to store in KV `revoke`.
/// Only `revoke_hash` (standard base64 of SHA-256 of the secret) leaves the device.
pub async fn register_device<D: HttpDriver>(
    auth: &AuthSession<D>,
    device_id: &str,
) -> Result<Vec<u8>, PassError> {
    let mut secret = vec![0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut secret);
    let hash = STANDARD.encode(Sha256::digest(&secret));
    send(
        auth,
        "POST",
        "/v1/pass/devices",
        Some(json!({ "device_id": device_id, "revoke_hash": hash })),
    )
    .await?;
    Ok(secret)
}

/// Unauthenticated: signs a locked browser out with its stored secret (`POST /v1/pass/devices/{id}/revoke`).
pub async fn revoke_with_secret<D: HttpDriver>(
    driver: &D,
    device_id: &str,
    secret: &[u8],
) -> Result<(), PassError> {
    if device_id.is_empty()
        || !device_id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err(PassError::Format("bad device id".into()));
    }
    let body = json!({ "secret": STANDARD.encode(secret) }).to_string();
    let (st, text) = driver
        .request_public(
            "POST",
            &format!("/v1/pass/devices/{device_id}/revoke"),
            Some(body),
        )
        .await?;
    ok(st, &text).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::parse_rfc3339;
    #[test]
    fn rfc3339() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339("2026-11-18T10:20:30.5+01:00"),
            Some(1_794_993_630_500)
        );
    }
}
