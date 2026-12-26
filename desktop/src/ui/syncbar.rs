//! The offline banner: why the vault is read-only, when it last synced, and a Try again button that
//! re-syncs. How the last change or try went (`State::note`) takes the place of the reason (`State::offline_why`).

#[allow(unused_imports)]
use super::*;

/// "Last synced 5 min ago" from the unix ms of the last sync and now. 0 = never synced.
pub(super) fn synced_words(last_ms: u64, now_ms: u64) -> String {
    if last_ms == 0 {
        return "Never synced".into();
    }
    let secs = now_ms.saturating_sub(last_ms) / 1000;
    let ago = match secs {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86_399 => format!("{} h ago", secs / 3600),
        _ => format!("{} d ago", secs / 86_400),
    };
    format!("Last synced {ago}")
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The banner above the list and detail while the vault is the offline copy; nothing while online.
pub(super) fn offline_banner(s: &State, t: &Theme) -> El {
    let Some(open) = &s.open else {
        return el().h(0.0);
    };
    if open.online || s.plan_offline() || open.nothing {
        // The plan line says it offline; nothing is not a vault at all.
        return el().h(0.0);
    }
    let reason = s
        .note
        .as_deref()
        .or(s.offline_why)
        .unwrap_or("You're offline. This is your last synced copy; changes can't be saved.");
    // Stacked: the text takes the full width and wraps, the button sits under it, so a narrow window
    // (962 px) never pushes "Try again" out of view.
    col()
        .key("offline-banner".to_string())
        .w_full()
        .px(14.0)
        .py(8.0)
        .gap(8.0)
        .fill(t.selection_row)
        .child(
            col()
                .w_full()
                .gap(2.0)
                .child(
                    label(
                        "offline-synced",
                        &synced_words(open.last_synced, now_ms()),
                        type_::STATUS_STRONG,
                        t.text,
                    )
                    .wrap(),
                )
                .child(label("offline-reason", reason, type_::STATUS, t.text_secondary).wrap()),
        )
        .child(primary("sync-now", "Try again", t).on_press(|s: &mut State| s.resync()))
}

#[cfg(test)]
mod tests {
    use super::synced_words;

    #[test]
    fn last_synced_reads_in_plain_words() {
        let now = 10_000_000_000;
        assert_eq!(synced_words(0, now), "Never synced");
        assert_eq!(synced_words(now - 30_000, now), "Last synced just now");
        assert_eq!(synced_words(now - 5 * 60_000, now), "Last synced 5 min ago");
        assert_eq!(
            synced_words(now - 3 * 3_600_000, now),
            "Last synced 3 h ago"
        );
        assert_eq!(
            synced_words(now - 2 * 86_400_000, now),
            "Last synced 2 d ago"
        );
        assert_eq!(synced_words(now + 5, now), "Last synced just now");
    }
}
