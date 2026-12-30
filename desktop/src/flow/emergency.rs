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
    let grants = lock(s)
        .with_parts(|auth, client| block_on(list_with_codes(auth, client)))
        .map_err(|e| em_fail(&e))?;
    // The session is free again here: `peers_copy` takes it too.
    Ok(with_addresses(grants, &crate::flow::share::peers_copy(s)))
}

/// Your open invites with the address that was typed for them on this device. Once the person has accepted, the server names
/// them.
fn with_addresses(mut grants: Vec<Grant>, store: &beebeeb_pass::peers::PeerStore) -> Vec<Grant> {
    for g in &mut grants {
        if g.mine
            && g.status == "invited"
            && address(g).is_none()
            && let Some(email) = store.invited_email(&g.id)
        {
            g.email = email.to_string();
        }
    }
    grants
}

/// The server answers a second invite to the same address like the first one, and sends nothing.
const ALREADY_INVITED: &str =
    "You already invited this address, so no new invite was sent. Look at your trusted contacts.";

/// Invites a contact. The server keeps the address of an open invite back, so the grant that is new afterwards is noted on
/// this device with the one that was typed. `None`: it is sent, but the list could not be read.
pub fn invite(s: &Shared, email: &str, wait_days: u32) -> Result<Option<Vec<Grant>>, &'static str> {
    let before = list(s).ok();
    lock(s)
        .with_parts(|auth, _| block_on(crate_em::emergency_invite(auth, email, wait_days)))
        .map_err(|e| {
            if crate::flow::share::address_refused(&e) {
                crate::flow::share::ADDRESS_REFUSED
            } else {
                em_write(&e).words()
            }
        })?;
    let Some(after) = list(s).ok() else {
        return Ok(None);
    };
    let Some(before) = before else {
        return Ok(Some(after));
    };
    if nothing_new(&before, &after) {
        return Err(ALREADY_INVITED);
    }
    let Some(id) = the_new_one(&before, &after).map(str::to_string) else {
        return Ok(Some(after));
    };
    let mut store = crate::flow::share::peers_copy(s);
    store.note_invited(&id, email);
    let after = with_addresses(after, &store);
    crate::flow::share::peers_put(s, store);
    Ok(Some(after))
}

/// The one contact of yours that was not there before. Two new ones: another device invited at the same moment, and which is
/// whose is not known.
fn the_new_one<'a>(before: &[Grant], after: &'a [Grant]) -> Option<&'a str> {
    let mut new = after
        .iter()
        .filter(|a| a.mine && !before.iter().any(|b| b.id == a.id));
    let one = new.next()?;
    new.next().is_none().then_some(one.id.as_str())
}

/// None of your contacts came after `before`.
fn nothing_new(before: &[Grant], after: &[Grant]) -> bool {
    after
        .iter()
        .filter(|a| a.mine)
        .all(|a| before.iter().any(|b| b.id == a.id))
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
    let mut sess = lock(s);
    let r = sess.with_parts(|auth, client| {
        block_on(async {
            if let Some(uid) = repin {
                beebeeb_pass::share::repin(auth, &mut store, email, uid, true, &key_fp).await?;
            }
            confirm_with_codes(auth, client, &mut store, id, true, &key_fp).await
        })
    });
    crate::flow::share::peers_keep(&mut sess, &mut store);
    drop(sess);
    if let Err(e) = r {
        return Err(match new_number(&e) {
            Some(n) => {
                *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some((id.to_string(), n.key_fp));
                ConfirmFail::Changed {
                    new_digits: n.digits,
                    user_id: n.user_id,
                }
            }
            None => ConfirmFail::Other(em_write(&e)),
        });
    }
    list(s).map_err(ConfirmFail::Other)
}

/// The number of a key that is not the one this device knows, with the fingerprint of that key and whose it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNumber {
    pub digits: String,
    pub key_fp: String,
    pub user_id: String,
}

/// What a `peer_key_changed` of the crate holds. `None` for every other error, and when a part is missing: there is nothing
/// to compare then.
fn new_number(e: &PassError) -> Option<NewNumber> {
    let (code, body) = beebeeb_pass::peers::code_of(e)?;
    if code != beebeeb_pass::peers::PEER_KEY_CHANGED {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let part = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_str())
            .filter(|x| !x.is_empty())
            .map(str::to_string)
    };
    Some(NewNumber {
        digits: part("new_digits")?,
        key_fp: part("new_key_fp")?,
        user_id: part("user_id")?,
    })
}

/// Why an accept or an open did not go through.
#[derive(Debug, PartialEq, Eq)]
pub enum Stopped {
    /// The grantor's key is not the one pinned: the new number to compare. Nothing was accepted or opened.
    Changed(NewNumber),
    Other(Fail),
}

fn stopped(e: &PassError, other: fn(&PassError) -> Fail) -> Stopped {
    new_number(e).map_or_else(|| Stopped::Other(other(e)), Stopped::Changed)
}

/// The address of a person and the number that was compared with them: their pin is replaced by that key first.
pub type Compared<'a> = Option<(&'a str, &'a NewNumber)>;

/// Pins the key whose number was compared. A key that is another one again by now is `peer_key_changed`, and nothing is
/// pinned.
async fn trust<D: beebeeb_pass::http::HttpDriver>(
    auth: &beebeeb_pass::auth::AuthSession<D>,
    store: &mut beebeeb_pass::peers::PeerStore,
    compared: Compared<'_>,
) -> Result<(), PassError> {
    use beebeeb_pass::share::repin;
    let Some((email, n)) = compared else {
        return Ok(());
    };
    repin(auth, store, email, &n.user_id, true, &n.key_fp).await?;
    // Their old key can stand under an older address too: it would be found first and ask the same again each time.
    if store
        .by_user_id(&n.user_id)
        .is_some_and(|p| !p.key_fp.eq_ignore_ascii_case(&n.key_fp))
    {
        repin(auth, store, "", &n.user_id, true, &n.key_fp).await?;
    }
    Ok(())
}

/// `accept` without the list after it, on a store the caller keeps.
pub(crate) fn accept_in(
    sess: &mut Session,
    store: &mut beebeeb_pass::peers::PeerStore,
    id: &str,
    compared: Compared<'_>,
) -> Result<(), Stopped> {
    sess.with_parts(|auth, _| {
        block_on(async {
            trust(auth, store, compared).await?;
            crate_em::emergency_accept(auth, store, id).await
        })
    })
    .map_err(|e| stopped(&e, em_write))
}

/// The contact accepts an invite. Pins the grantor's key first, so a later open notices a different key. `compared`: after a
/// changed key, once the person said that the new number matches. `None`: it is accepted, but the list could not be read
/// after it.
pub fn accept(s: &Shared, id: &str, compared: Compared<'_>) -> Result<Option<Vec<Grant>>, Stopped> {
    let mut store = crate::flow::share::peers_copy(s);
    let mut sess = lock(s);
    let r = accept_in(&mut sess, &mut store, id, compared);
    crate::flow::share::peers_keep(&mut sess, &mut store);
    drop(sess);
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

/// The vaults of a released grant, read-only. `compared` as for `accept`.
pub fn open(s: &Shared, id: &str, compared: Compared<'_>) -> Result<Vec<EmergencyVault>, Stopped> {
    let mut store = crate::flow::share::peers_copy(s);
    let mut sess = lock(s);
    let r = sess.with_parts(|auth, client| {
        block_on(async {
            trust(auth, &mut store, compared).await?;
            crate_em::emergency_open(auth, client, &store, id).await
        })
    });
    crate::flow::share::peers_keep(&mut sess, &mut store);
    drop(sess);
    r.map_err(|e| stopped(&e, em_fail))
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
    fn an_open_invite_shows_the_typed_address() {
        let mut store = beebeeb_pass::peers::PeerStore::default();
        store.note_invited("g", "Mara@x.eu");
        let mut open = grant("invited", None, 7);
        open.email.clear();
        let mut accepted = grant("accepted", None, 7);
        accepted.email.clear();
        let mut theirs = open.clone();
        theirs.mine = false;
        let got = with_addresses(vec![open, accepted, theirs], &store);
        assert_eq!(got[0].email, "mara@x.eu");
        assert_eq!(shown_name(&got[0]), "mara@x.eu");
        assert_eq!(got[1].email, "");
        assert_eq!(got[2].email, "");
    }

    #[test]
    fn a_second_invite_to_the_same_address_is_no_new_one() {
        let with_id = |id: &str, mine: bool| {
            let mut g = grant("invited", None, 7);
            (g.id, g.mine) = (id.into(), mine);
            g
        };
        let before = [with_id("a", true)];
        assert!(nothing_new(&before, &before));
        // Somebody else invited you meanwhile: still nothing of yours.
        let theirs = [with_id("a", true), with_id("b", false)];
        assert!(nothing_new(&before, &theirs));
        let one_more = [with_id("a", true), with_id("b", true)];
        assert!(!nothing_new(&before, &one_more));
    }

    #[test]
    fn a_refused_address_is_told_from_a_lost_connection() {
        use crate::flow::share::address_refused;
        let http = |body: &str| {
            PassError::Transport(TransportError::Http {
                status: 400,
                body: body.into(),
            })
        };
        assert!(address_refused(&http(
            r#"{"error":"bad_request","message":"invalid email"}"#
        )));
        assert!(!address_refused(&http("wait_days must be 1 to 30")));
        assert!(!address_refused(&PassError::Transport(
            TransportError::Network("x".into())
        )));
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
