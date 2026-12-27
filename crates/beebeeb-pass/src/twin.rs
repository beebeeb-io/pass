//! Two vaults "Personal" made within seconds of each other (a first vault created twice at once): the empty one is
//! dropped by itself, so the account is left with one. Only when nothing is uncertain: any doubt keeps both.
use uuid::Uuid;

use crate::api::{PassTransport, Role};
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::error::PassError;
use crate::http::HttpDriver;
use crate::share::has_others;
use crate::sync::{SyncClient, VaultInfo};
use crate::travel::{TRAVEL_MODE, refuse_travelling};

/// The name a new account's first vault has.
pub const PERSONAL: &str = "Personal";
/// Two vaults are twins when made at most this far apart (milliseconds).
pub const TWIN_WINDOW_MS: i64 = 10_000;

/// Deletes an empty second "Personal" vault, or returns `Ok(None)` and keeps both. Asks the list fresh, and deletes
/// one vault only when: travel mode is off; exactly two vaults are owned and both are named "Personal"; both have a
/// creation time, at most [`TWIN_WINDOW_MS`] apart; neither has others in it or invited; the one that goes is empty in a
/// full pull from the start (no item, no tombstone) and still has the revision it was made with. Of two empty ones the
/// younger goes (on the same second, the one listed second). Any doubt or error: `Ok(None)`, keep both, say nothing.
pub async fn drop_empty_twin<T: PassTransport, C: PassCache, D: HttpDriver>(
    client: &mut SyncClient<T, C>,
    auth: &AuthSession<D>,
) -> Result<Option<Uuid>, PassError> {
    Ok(try_drop(client, auth).await.unwrap_or(None))
}

fn created_ms(v: &VaultInfo) -> Option<i64> {
    v.created_at.as_deref().and_then(parse_rfc3339_ms)
}

async fn try_drop<T: PassTransport, C: PassCache, D: HttpDriver>(
    client: &mut SyncClient<T, C>,
    auth: &AuthSession<D>,
) -> Result<Option<Uuid>, PassError> {
    refuse_travelling(auth, TRAVEL_MODE).await?;
    let root = auth.pass_root()?;
    let listed = client.list_vaults(root).await?;
    if !client.vault_rows_live() {
        return Ok(None);
    }
    let owned: Vec<&VaultInfo> = listed.iter().filter(|v| v.role == Role::Owner).collect();
    if owned.len() != 2 || owned.iter().any(|v| v.name != PERSONAL) {
        return Ok(None);
    }
    let (Some(a), Some(b)) = (created_ms(owned[0]), created_ms(owned[1])) else {
        return Ok(None);
    };
    if (a - b).abs() > TWIN_WINDOW_MS {
        return Ok(None);
    }
    for v in &owned {
        if has_others(auth, &v.id).await? {
            return Ok(None);
        }
    }
    // Younger first, then the older: the first empty one goes; of two empty ones that is the younger.
    let order: [usize; 2] = if a > b { [0, 1] } else { [1, 0] };
    for i in order {
        let v = owned[i];
        if v.revision != 1 {
            continue;
        }
        let (rev, rows) = client.fetch_live(&v.id, 0).await?;
        if rev != 1 || !rows.is_empty() {
            continue;
        }
        client.delete_vault(&v.id, v.revision).await?;
        return Ok(Some(v.id));
    }
    Ok(None)
}

/// RFC 3339 (`2026-12-23T22:15:04Z`, `2026-12-23T22:15:04.5+01:00`) to unix milliseconds; `None` when unreadable.
fn parse_rfc3339_ms(s: &str) -> Option<i64> {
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
