//! The send jobs and the plain rules behind the Send links screens: the choices on the form, what the
//! list says about each link, and which links are still active. The sealing is `beebeeb_pass::send`.

use beebeeb_pass::send::{self as crate_send, SendCreated, SendInfo};

use crate::net::block_on;

use super::*;

/// (words, seconds) for "Expires after"; all inside the crate's 3600..=2_592_000 range.
pub const EXPIRES: [(&str, u64); 3] = [("1 hour", 3600), ("1 day", 86_400), ("7 days", 604_800)];
/// (words, views) for "Opens at most"; all inside 1..=100.
pub const VIEWS: [(&str, u32); 3] = [("1 time", 1), ("5 times", 5), ("20 times", 20)];

/// Expiry as epoch seconds from the server's ISO-8601 UTC string ("2026-11-18T10:00:00Z", optional
/// fraction); a bare number (seconds or milliseconds from older rows) also parses. 0 when unreadable.
fn secs(at: &str) -> i64 {
    if let Ok(n) = at.trim().parse::<i64>() {
        return if n > 100_000_000_000 { n / 1000 } else { n };
    }
    let num = |r: std::ops::Range<usize>| at.get(r).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d), Some(hh), Some(mm), Some(ss)) = (
        num(0..4),
        num(5..7),
        num(8..10),
        num(11..13),
        num(14..16),
        num(17..19),
    ) else {
        return 0;
    };
    // days from civil (Howard Hinnant)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * 86_400 + hh * 3600 + mm * 60 + ss
}

pub fn expired(info: &SendInfo, now: i64) -> bool {
    secs(&info.expires_at) <= now
}

/// Opened as often as allowed. A link without a view limit is never "used up".
pub fn used_up(info: &SendInfo) -> bool {
    info.max_views.is_some_and(|m| info.views >= m)
}

pub fn active(info: &SendInfo, now: i64) -> bool {
    !expired(info, now) && !used_up(info)
}

/// (active, finished), in the order the server gave them.
pub fn split(list: &[SendInfo], now: i64) -> (Vec<&SendInfo>, Vec<&SendInfo>) {
    list.iter().partition(|i| active(i, now))
}

/// "23 h", "6 d", "12 min": the time left, rounded down to the biggest unit.
pub fn left_words(info: &SendInfo, now: i64) -> String {
    let left = (secs(&info.expires_at) - now).max(0);
    match left {
        l if l >= 86_400 => format!("{} d", l / 86_400),
        l if l >= 3600 => format!("{} h", l / 3600),
        l => format!("{} min", (l / 60).max(1)),
    }
}

/// The grey line under a link in the list.
pub fn detail_line(info: &SendInfo, now: i64) -> String {
    let views = match info.max_views {
        Some(m) => format!(" · {} of {m} views left", m.saturating_sub(info.views)),
        None => String::new(),
    };
    if used_up(info) {
        "Opened · gone".to_string()
    } else if expired(info, now) {
        if info.views == 0 {
            "Expired · never opened".to_string()
        } else {
            "Expired".to_string()
        }
    } else {
        format!("Expires in {}{views}", left_words(info, now))
    }
}

/// The pill on a finished link.
pub fn finished_word(info: &SendInfo) -> &'static str {
    if used_up(info) { "Opened" } else { "Expired" }
}

/// What the "Link created" frame says about the choice just made.
pub fn created_words(expires: usize, views: usize) -> String {
    let times = match VIEWS[views].1 {
        1 => "once".to_string(),
        n => format!("{n} times"),
    };
    let when = match EXPIRES[expires].1 {
        3600 => "an hour",
        86_400 => "a day",
        _ => "7 days",
    };
    format!("Link created. It works {times}, for {when}.")
}

/// The link without its scheme, as the board shows it (the whole link is what gets copied).
pub fn shown_link(url: &str) -> &str {
    url.strip_prefix("https://").unwrap_or(url)
}

pub fn create(
    s: &Shared,
    vault: Uuid,
    item: Uuid,
    expires: usize,
    views: usize,
    password: Option<&str>,
) -> Result<SendCreated, Fail> {
    let (Some(e), Some(v)) = (EXPIRES.get(expires), VIEWS.get(views)) else {
        return Err(Fail::Failed);
    };
    lock(s)
        .with_parts(|auth, client| {
            block_on(crate_send::send_create(
                auth,
                client,
                &vault,
                &item,
                e.1,
                Some(v.1),
                password,
            ))
        })
        .map_err(|e| fail_write(&e))
}

pub fn list(s: &Shared) -> Result<Vec<SendInfo>, Fail> {
    lock(s)
        .with_parts(|auth, _| block_on(crate_send::send_list(auth)))
        .map_err(|e| fail(&e))
}

/// `None`: the link is revoked, but the list could not be read after it.
pub fn revoke(s: &Shared, id: &str) -> Result<Option<Vec<SendInfo>>, Fail> {
    lock(s)
        .with_parts(|auth, _| block_on(crate_send::send_revoke(auth, id)))
        .map_err(|e| fail_write(&e))?;
    Ok(list(s).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(expires_at: i64, max: Option<u32>, views: u32) -> SendInfo {
        SendInfo {
            id: "x".into(),
            created_at: String::new(),
            expires_at: expires_at.to_string(),
            max_views: max,
            views,
            has_password: false,
            status: String::new(),
        }
    }

    #[test]
    fn iso_expiry_parses() {
        assert_eq!(secs("2026-11-18T10:00:00Z"), 1_794_996_000);
        assert_eq!(secs("1970-01-02T00:00:00.000Z"), 86_400);
    }

    #[test]
    fn form_choices_stay_inside_what_the_crate_accepts() {
        assert!(EXPIRES.iter().all(|(_, s)| (3600..=2_592_000).contains(s)));
        assert!(VIEWS.iter().all(|(_, v)| (1..=100).contains(v)));
    }

    #[test]
    fn active_and_finished_are_told_apart() {
        let now = 1_000_000;
        let list = [
            info(now + 3600 * 23, Some(1), 0),
            info(now - 5, Some(1), 0),
            info(now + 99, Some(5), 5),
            info(now + 99, None, 40),
        ];
        let (a, f) = split(&list, now);
        assert_eq!((a.len(), f.len()), (2, 2));
        assert_eq!(finished_word(&list[1]), "Expired");
        assert_eq!(finished_word(&list[2]), "Opened");
        assert!(a[1].max_views.is_none(), "no limit: never used up");
    }

    #[test]
    fn lines_match_the_board() {
        let now = 1_000_000;
        assert_eq!(
            detail_line(&info(now + 23 * 3600 + 5, Some(1), 0), now),
            "Expires in 23 h · 1 of 1 views left"
        );
        assert_eq!(
            detail_line(&info(now + 6 * 86_400 + 9, Some(5), 2), now),
            "Expires in 6 d · 3 of 5 views left"
        );
        assert_eq!(
            detail_line(&info(now - 1, Some(5), 0), now),
            "Expired · never opened"
        );
        assert_eq!(
            detail_line(&info(now + 30, None, 0), now),
            "Expires in 1 min"
        );
        // Milliseconds from an older row read the same.
        let real = 1_780_000_000;
        assert_eq!(
            left_words(&info((real + 7200) * 1000, None, 0), real),
            "2 h"
        );
    }

    #[test]
    fn created_line_and_link() {
        assert_eq!(
            created_words(1, 0),
            "Link created. It works once, for a day."
        );
        assert_eq!(
            created_words(2, 2),
            "Link created. It works 20 times, for 7 days."
        );
        assert_eq!(
            shown_link("https://pass.beebeeb.io/s/a#k"),
            "pass.beebeeb.io/s/a#k"
        );
    }
}
