//! The emergency-access jobs: trusted contacts, the invite, the confirm, the request and the answer, and the
//! read-only vaults of a released grant. Every call is `beebeeb_pass::emergency`; nothing is sealed here.

use beebeeb_pass::emergency::{self as crate_em, EmergencyVault, Grant};
use beebeeb_pass::emergency_codes::{confirm_with_codes, list_with_codes, set_codes};
use std::sync::Mutex;

use crate::net::block_on;

use super::*;

/// `12345 67890 …` → rows of four groups, as the share screen lays the safety number out.
pub fn safety_rows(groups: &str) -> Vec<String> {
    crate::flow::share::fingerprint_rows(groups, 4)
}

/// The waits the invite offers, in days.
pub const WAITS: [u32; 4] = [3, 7, 14, 30];

/// `fail` for these screens: a refusal because of the plan says so, and never leads to the page "not enabled".
fn em_fail(e: &PassError) -> Fail {
    if e.plan_refusal().is_some() {
        return Fail::NoPlan;
    }
    fail(e)
}

/// `em_fail` for a change.
fn em_write(e: &PassError) -> Fail {
    if is_offline(e) {
        return Fail::NotSaved;
    }
    match em_fail(e) {
        // Its own words are about opening a vault.
        Fail::Failed => Fail::Unfinished,
        f => f,
    }
}

/// Both sides' grants; your own contacts with whether one-time codes are included.
pub fn list(s: &Shared) -> Result<Vec<Grant>, Fail> {
    lock(s)
        .with_parts(|auth, client| block_on(list_with_codes(auth, client)))
        .map_err(|e| em_fail(&e))
}

/// Invite a contact, then read the list again.
pub fn invite(s: &Shared, email: &str, wait_days: u32) -> Result<Vec<Grant>, Fail> {
    lock(s)
        .with_parts(|auth, _| block_on(crate_em::emergency_invite(auth, email, wait_days)))
        .map_err(|e| em_write(&e))?;
    list(s)
}

/// The key fingerprint behind the number last shown: `(grant id, key_fp)`. The confirm seals only to that key.
static SHOWN: Mutex<Option<(String, String)>> = Mutex::new(None);

/// The safety number (12 groups of 5 digits) of the other party, for either side to compare out loud. One key fetch:
/// the fingerprint it covers is kept for the confirm.
pub fn safety_number(s: &Shared, id: &str) -> Result<String, Fail> {
    let info = lock(s)
        .with_parts(|auth, _| block_on(crate_em::emergency_safety_number(auth, id)))
        .map_err(|e| em_fail(&e))?;
    *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some((id.to_string(), info.key_fp));
    Ok(info.digits)
}

/// Why a confirm did not go out.
#[derive(Debug, PartialEq, Eq)]
pub enum ConfirmFail {
    /// The contact's key is not the one pinned: the new number to compare (the fingerprint is kept for the retry).
    Changed {
        new_digits: String,
        user_id: String,
    },
    Other(Fail),
}

/// The grantor seals the key for an accepted contact, to exactly the key whose number was shown (the app calls this
/// only after "the numbers match", see `EmergencyState::may_confirm`). `repin`: after a key-changed warning and a new
/// compare, the pin of `email` is replaced first. The crate stores the Beebeeb Pass entries first and includes the
/// one-time codes last; when only that last step fails, the contact is confirmed and the list says `codes: false`.
pub fn confirm(
    s: &Shared,
    id: &str,
    email: &str,
    repin: Option<&str>,
) -> Result<Vec<Grant>, ConfirmFail> {
    let key_fp = SHOWN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .filter(|(g, _)| g == id)
        .map(|(_, fp)| fp)
        .ok_or_else(|| {
            ConfirmFail::Other(fail(&beebeeb_pass::PassError::Format(
                "safety number not shown".into(),
            )))
        })?;
    let mut store = crate::flow::share::peers_copy(s);
    let r = lock(s).with_parts(|auth, client| {
        block_on(async {
            if let Some(uid) = repin {
                beebeeb_pass::share::repin(auth, &mut store, email, uid, true, &key_fp).await?;
            }
            confirm_with_codes(auth, client, &mut store, id, true, &key_fp).await
        })
    });
    crate::flow::share::peers_put(s, store);
    if let Err(e) = r {
        return Err(match beebeeb_pass::peers::code_of(&e) {
            Some((c, j)) if c == beebeeb_pass::peers::PEER_KEY_CHANGED => {
                let v: serde_json::Value = serde_json::from_str(j).unwrap_or_default();
                let new_digits = v
                    .get("new_digits")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string();
                let user_id = v
                    .get("user_id")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string();
                let new_fp = v
                    .get("new_key_fp")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string();
                *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some((id.to_string(), new_fp));
                ConfirmFail::Changed {
                    new_digits,
                    user_id,
                }
            }
            _ => ConfirmFail::Other(em_write(&e)),
        });
    }
    list(s).map_err(ConfirmFail::Other)
}

/// Nothing was accepted: the person has another key than the one this device knows.
const KEY_CHANGED: &str =
    "Their key changed, so nothing was accepted. Ask them whether they set up Beebeeb again.";

/// The contact accepts an invite. Pins the grantor's key first, so a later open notices a different key. `None`: it is
/// accepted, but the list could not be read after it.
pub fn accept(s: &Shared, id: &str) -> Result<Option<Vec<Grant>>, &'static str> {
    let mut store = crate::flow::share::peers_copy(s);
    let r = lock(s)
        .with_parts(|auth, _| block_on(crate_em::emergency_accept(auth, &mut store, id)))
        .map_err(|e| match beebeeb_pass::peers::code_of(&e) {
            Some((beebeeb_pass::peers::PEER_KEY_CHANGED, _)) => KEY_CHANGED,
            _ => em_write(&e).words(),
        });
    crate::flow::share::peers_put(s, store);
    r?;
    Ok(list(s).ok())
}

/// The contact asks to open the vault.
pub fn request(s: &Shared, id: &str) -> Result<Vec<Grant>, Fail> {
    lock(s)
        .with_parts(|auth, _| block_on(crate_em::emergency_request(auth, id)))
        .map_err(|e| em_write(&e))?;
    list(s)
}

/// The grantor allows or denies a request. Denying one that is open already takes the access back.
pub fn decide(s: &Shared, id: &str, approve: bool) -> Result<Vec<Grant>, Fail> {
    lock(s)
        .with_parts(|auth, _| block_on(crate_em::emergency_decide(auth, id, approve)))
        .map_err(|e| em_write(&e))?;
    list(s)
}

/// Ends the grant, from either side: you remove a contact, or you decline or stop being one. Already gone counts as done.
/// The list is read apart: when that fails it is over all the same.
pub fn remove(s: &Shared, id: &str) -> Result<(), Fail> {
    lock(s)
        .with_parts(|auth, _| block_on(crate_em::emergency_remove(auth, id)))
        .map_err(|e| em_write(&e))
}

/// Why taking something back did not go through, after the sentence that says what.
pub fn remove_words(f: &Fail) -> &'static str {
    match f {
        Fail::NotSaved | Fail::NoNetwork => crate::flow::share::UNREACHABLE,
        Fail::NoPlan => crate::flow::share::NEEDS_PLAN,
        f => f.words(),
    }
}

/// The address of the other person, when it is known. The server keeps the one of an open invite back.
pub fn address(g: &Grant) -> Option<&str> {
    crate::flow::share::known(&g.email)
}

/// The name on a row.
pub fn shown_name(g: &Grant) -> &str {
    address(g).unwrap_or(if g.mine {
        "Invited contact"
    } else {
        "Unknown address"
    })
}

/// Include the one-time codes for a contact, or leave them out again.
pub fn codes(s: &Shared, id: &str, allow: bool) -> Result<Vec<Grant>, Fail> {
    lock(s)
        .with_parts(|auth, client| block_on(set_codes(auth, client, id, allow)))
        .map_err(|e| em_write(&e))?;
    list(s)
}

/// The vaults of a released grant, read-only.
pub fn open(s: &Shared, id: &str) -> Result<Vec<EmergencyVault>, Fail> {
    let store = crate::flow::share::peers_copy(s);
    lock(s)
        .with_parts(|auth, client| block_on(crate_em::emergency_open(auth, client, &store, id)))
        .map_err(|e| em_fail(&e))
}

/// A trimmed address that looks like one (`a@b.c`); the server decides whether it belongs to anyone.
pub fn clean_email(raw: &str) -> Option<String> {
    let e = raw.trim().to_lowercase();
    let (user, host) = e.split_once('@')?;
    (!user.is_empty()
        && host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && !e.contains(char::is_whitespace))
    .then_some(e)
}

/// Two letters for the avatar: the first letters of the first two words of the name part.
pub fn initials(email: &str) -> String {
    let name = email.split('@').next().unwrap_or("");
    let mut parts = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty());
    let a = parts.next().and_then(|p| p.chars().next());
    let b = parts.next().and_then(|p| p.chars().next());
    match (a, b) {
        (Some(a), Some(b)) => format!("{a}{b}").to_uppercase(),
        (Some(a), None) => a.to_uppercase().to_string(),
        _ => "?".to_string(),
    }
}

/// The badge on a contact row.
pub fn status_words(status: &str) -> &'static str {
    match status {
        "invited" => "Pending",
        "accepted" => "Accepted",
        "active" => "Active",
        "requested" => "Requested",
        "released" => "Released",
        _ => "Pending",
    }
}

/// The second line of a contact row.
pub fn sub_words(g: &Grant) -> String {
    match g.status.as_str() {
        "invited" if !g.mine => format!("Invited you · {}-day wait", g.wait_days),
        "invited" => "Invite sent, waiting for them".to_string(),
        "accepted" if !g.mine => "You accepted · compare the number with them".to_string(),
        "accepted" => format!("Accepted · confirm to give them a {}-day wait", g.wait_days),
        "requested" => "Asked for access".to_string(),
        "released" if g.mine => "Can open your vault now".to_string(),
        _ => format!("Can view · {}-day wait", g.wait_days),
    }
}

const DAY_MS: i64 = 86_400_000;

/// Whole days left of the wait (a started day counts), never below zero. `None` when no request was made.
pub fn days_left(g: &Grant, now_ms: i64) -> Option<i64> {
    g.requested_at?;
    if g.mail_pending {
        return Some(i64::from(g.wait_days));
    }
    let opens = opens_on(g)?;
    Some(((opens - now_ms).max(0) + DAY_MS - 1) / DAY_MS)
}

/// `2 Nov 2026` for a time in milliseconds, with `, 08:50` when `time` is set, on this computer's clock.
pub fn date_words(ms: i64, time: bool) -> String {
    date_words_at(ms, time, crate::platform::local_offset_secs(ms))
}

/// The same on a clock `offset` seconds ahead of UTC.
fn date_words_at(ms: i64, time: bool, offset: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let secs = ms.div_euclid(1000) + offset;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let base = format!("{d} {} {y}", MONTHS[(m - 1) as usize]);
    if time {
        format!("{base}, {:02}:{:02}", rem / 3600, rem % 3600 / 60)
    } else {
        base
    }
}

/// When the wait ends, for the request screen.
/// `None` while the request mail is not delivered (the wait has not started).
pub fn opens_on(g: &Grant) -> Option<i64> {
    if g.mail_pending {
        return None;
    }
    g.release_at
        .or_else(|| Some(g.requested_at? + i64::from(g.wait_days) * DAY_MS))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(status: &str, requested_at: Option<i64>, wait_days: u32) -> Grant {
        Grant {
            id: "g".into(),
            email: "mara@x.io".into(),
            mine: true,
            wait_days,
            status: status.into(),
            requested_at,
            wait_started_at: None,
            release_at: None,
            mail_pending: false,
            codes: None,
            travel: false,
        }
    }

    #[test]
    fn a_started_day_counts_and_it_never_goes_negative() {
        let g = grant("requested", Some(0), 7);
        assert_eq!(days_left(&g, 0), Some(7));
        assert_eq!(days_left(&g, 2 * DAY_MS + 1), Some(5));
        assert_eq!(days_left(&g, 7 * DAY_MS), Some(0));
        assert_eq!(days_left(&g, 9 * DAY_MS), Some(0));
        assert_eq!(days_left(&grant("active", None, 7), 0), None);
    }

    #[test]
    fn wait_follows_release_at_and_the_pending_mail() {
        let mut g = grant("requested", Some(0), 7);
        g.release_at = Some(3 * DAY_MS);
        assert_eq!(opens_on(&g), Some(3 * DAY_MS));
        assert_eq!(days_left(&g, DAY_MS), Some(2));
        g.mail_pending = true;
        assert_eq!(opens_on(&g), None);
        assert_eq!(days_left(&g, 5 * DAY_MS), Some(7));
    }

    #[test]
    fn a_failed_confirm_keeps_the_shown_number() {
        *SHOWN.lock().unwrap() = Some(("g1".into(), "ab".into()));
        let kept = SHOWN.lock().unwrap().clone().filter(|(g, _)| g == "g1");
        assert!(kept.is_some() && SHOWN.lock().unwrap().is_some());
    }

    #[test]
    fn dates_read_like_the_board() {
        assert_eq!(date_words_at(0, false, 0), "1 Jan 1970");
        // 2026-11-02 08:50:00 UTC
        assert_eq!(
            date_words_at(1_793_609_400_000, true, 0),
            "2 Nov 2026, 08:50"
        );
        assert_eq!(
            date_words_at(1_793_609_400_000, true, 2 * 3600),
            "2 Nov 2026, 10:50"
        );
        // A leap day.
        assert_eq!(date_words_at(1_709_164_800_000, false, 0), "29 Feb 2024");
    }

    #[test]
    fn addresses_and_initials() {
        assert_eq!(
            clean_email(" Mara@Northwind.Studio "),
            Some("mara@northwind.studio".into())
        );
        for bad in [
            "", "mara", "@x.io", "mara@", "mara@x", "a b@x.io", "mara@.io",
        ] {
            assert_eq!(clean_email(bad), None, "{bad}");
        }
        assert_eq!(initials("mara.jansen@x.io"), "MJ");
        assert_eq!(initials("jonas@x.io"), "J");
        assert_eq!(initials("@x.io"), "?");
    }

    #[test]
    fn rows_have_words() {
        assert_eq!(status_words("active"), "Active");
        assert_eq!(status_words("invited"), "Pending");
        assert_eq!(
            sub_words(&grant("active", None, 7)),
            "Can view · 7-day wait"
        );
        assert_eq!(
            sub_words(&grant("released", Some(0), 7)),
            "Can open your vault now"
        );
    }
}
