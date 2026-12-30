//! The history area of the screens: the selected item's past versions, newest first, and Restore.

#[allow(unused_imports)]
use super::*;

/// `(year, month, day, hour, minute)` in UTC from a Unix time in seconds or milliseconds.
pub(super) fn civil(ts: i64) -> (i64, u32, u32, u32, u32) {
    let secs = if ts > 100_000_000_000 { ts / 1000 } else { ts };
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        year,
        month,
        day,
        (rem / 3600) as u32,
        (rem % 3600 / 60) as u32,
    )
}

/// "12 Sep 2026, 14:20" on this computer's clock, from a Unix time in seconds or milliseconds.
pub(super) fn when(ts: i64) -> String {
    let ms = if ts > 100_000_000_000 { ts } else { ts * 1000 };
    when_at(ms, crate::platform::local_offset_secs(ms))
}

/// The same for milliseconds, on a clock `offset` seconds ahead of UTC.
fn when_at(ms: i64, offset: i64) -> String {
    const M: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (y, m, d, h, min) = civil(ms.div_euclid(1000) + offset);
    format!(
        "{d} {} {y}, {h:02}:{min:02}",
        M[(m as usize).saturating_sub(1) % 12]
    )
}

pub(super) fn view(s: &State, t: &Theme) -> El {
    let title = s.shown_item().map(|i| i.title.clone()).unwrap_or_default();
    // A body of the page column, like Attachments: without the width it would be 0 wide.
    let mut pane = pane_frame(t)
        .key("history-page")
        .w_full()
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .child(
            row()
                .gap(12.0)
                .items_center()
                .child(
                    outline("history-back", "Back", t).on_press(|s: &mut State| s.close_history()),
                )
                .child(
                    label(
                        "history-title",
                        &format!("History: {title}"),
                        type_::TITLE,
                        t.text,
                    )
                    .truncate()
                    .w(0.0)
                    .grow(1.0),
                ),
        );
    let kept = if s.is_local() {
        format!(
            "Pass keeps the last {} versions on {}.",
            beebeeb_pass::store::HISTORY_KEEP,
            crate::platform::device_name()
        )
    } else {
        "Beebeeb keeps the last 30 versions for a year.".to_string()
    };
    // In a vault you may only look at there is no Restore, so there is no word about it either.
    let words = if s.only_look() {
        kept
    } else {
        format!("{kept} Restoring saves an old version as a new one; nothing is lost.")
    };
    pane = pane.child(label("history-note", &words, type_::CAPTION, t.text_secondary).wrap());
    if let Some(words) = &s.hist.failed {
        pane = pane.child(
            label(
                "history-problem",
                words,
                type_::STATUS,
                crate::tokens::red_text(t.dark),
            )
            .wrap(),
        );
    }
    if s.hist.loading {
        return pane.child(label(
            "history-loading",
            "Opening past versions…",
            type_::BODY,
            t.text_secondary,
        ));
    }
    let (Some(revs), Some(live)) = (&s.hist.revisions, s.shown_item()) else {
        return pane;
    };
    if revs.is_empty() {
        return pane.child(label(
            "history-empty",
            "No earlier versions yet. Changes you make from now on show up here.",
            type_::BODY,
            t.text_secondary,
        ));
    }
    let can_restore =
        s.open.as_ref().is_some_and(|o| o.online) && !s.busy && !s.plan_ended() && !s.only_look();
    let mut list = col().radius(8.0).fill(t.paper).border(1.0, t.card_border);
    for (n, r) in revs.iter().enumerate() {
        let parts = crate::flow::changed_parts(&r.item, live);
        let changed = if parts.is_empty() {
            "Same as now".to_string()
        } else {
            format!("Differs: {}", parts.join(", "))
        };
        let rev = r.revision;
        let sure = s.hist.confirm == Some(rev);
        let mut line = row().gap(10.0).px(12.0).py(8.0).items_center().child(
            col()
                .grow(1.0)
                .child(label(
                    &format!("rev-{n}-when"),
                    &when(r.created_at),
                    type_::LIST_ITEM,
                    t.text,
                ))
                .child(
                    label(
                        &format!("rev-{n}-what"),
                        &changed,
                        type_::BODY,
                        t.text_secondary,
                    )
                    .wrap(),
                ),
        );
        if can_restore {
            line = line.child(
                outline(
                    &format!("rev-{n}-restore"),
                    if sure {
                        "Press again to restore"
                    } else {
                        "Restore"
                    },
                    t,
                )
                .on_press(move |s: &mut State| s.restore_revision(rev)),
            );
        }
        list = list.child(line);
    }
    pane.child(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_in_seconds_and_milliseconds() {
        // 2026-09-12 14:20:00 UTC
        let secs = 1_789_222_800;
        assert_eq!(civil(secs), (2026, 9, 12, 14, 20));
        assert_eq!(civil(secs * 1000), (2026, 9, 12, 14, 20));
        assert_eq!(when_at(0, 0), "1 Jan 1970, 00:00");
        assert_eq!(when_at(secs * 1000, 2 * 3600), "12 Sep 2026, 16:20");
        assert_eq!(civil(951_782_400), (2000, 2, 29, 0, 0));
    }
}
