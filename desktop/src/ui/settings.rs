//! The settings area of the screens: the window's own sidebar (shared with the account pages), General
//! (theme, clipboard), Auto-lock and Data.

#[allow(unused_imports)]
use super::*;

use crate::app::account::Section;
use crate::app::settings::{backup_note, clip_words, lock_words, vault_rows, ThemePref, VaultRow};

pub(super) fn section_label(key: &str, words: &str, t: &Theme) -> El {
    el().px(14.0)
        .pt(10.0)
        .child(label(key, words, type_::SECTION_LABEL, t.text_secondary))
}

pub(super) fn chevron(key: &str, t: &Theme) -> El {
    label(key, "›", type_::LIST_ITEM, t.text_tertiary)
}

pub(super) fn value(key: &str, words: &str, t: &Theme) -> El {
    label(key, words, type_::LIST_ITEM, t.text_secondary)
}

/// One white card holding rows.
pub(super) fn group(rows: Vec<El>, t: &Theme) -> El {
    col()
        .w_full()
        .radius(10.0)
        .fill(t.paper)
        .border(1.0, t.card_border)
        .children(rows)
}

/// A row in a card: the title (and an optional second line) on the left, whatever `trailing` is on the right.
pub(super) fn item_row(
    key: &str,
    title: &str,
    sub: Option<&str>,
    trailing: El,
    red: bool,
    t: &Theme,
) -> El {
    let color = if red {
        crate::tokens::red_text(t.dark)
    } else {
        t.text
    };
    let mut words = col().gap(1.0).justify_center().child(label(
        &format!("{key}-title"),
        title,
        type_::LIST_ITEM,
        color,
    ));
    if let Some(sub) = sub {
        words = words.child(label(
            &format!("{key}-sub"),
            sub,
            type_::BODY,
            t.text_secondary,
        ));
    }
    row()
        .key(key.to_string())
        .role("button")
        .label(title.to_string())
        .w_full()
        .min_h(40.0)
        .px(14.0)
        .py(6.0)
        .gap(10.0)
        .items_center()
        .hover(t.hover)
        .focusable(true)
        .child(words)
        .child(spacer())
        .child(trailing)
}

pub(super) fn page_title(key: &str, words: &str, lede: Option<&str>, t: &Theme) -> El {
    let mut c = col().gap(4.0).child(label(key, words, H1, t.text));
    if let Some(l) = lede {
        c = c.child(label(&format!("{key}-lede"), l, type_::BODY, t.text_secondary).wrap());
    }
    c
}

fn side(key: &str, words: &str, on: bool, to: Section, t: &Theme) -> El {
    nav(key, words, on, t).on_press(move |s: &mut State| s.open_section(to))
}

/// The settings window: its sidebar on the left, one page on the right.
pub(super) fn shell(s: &State, t: &Theme, page: El) -> El {
    let cur = s.acct.section;
    let security = matches!(
        cur,
        Section::Security | Section::DeleteWarn | Section::DeleteType
    );
    let sidebar = col()
        .w(200.0)
        .h_full()
        .px(8.0)
        .py(12.0)
        .gap(2.0)
        .fill(t.sidebar_bg)
        .child(
            nav("settings-back", "‹  Back to Pass", false, t)
                .on_press(|s: &mut State| s.leave_settings()),
        )
        .child(el().h(8.0))
        .child(label(
            "side-settings",
            "SETTINGS",
            type_::SECTION_LABEL,
            t.text_secondary,
        ))
        .child(side(
            "set-general",
            "General",
            cur == Section::General,
            Section::General,
            t,
        ))
        .children((!s.is_local()).then(|| {
            col()
                .gap(2.0)
                .child(side(
                    "set-account",
                    "Account",
                    cur == Section::Account,
                    Section::Account,
                    t,
                ))
                .child(side(
                    "set-security",
                    "Security",
                    security,
                    Section::Security,
                    t,
                ))
                .child(side(
                    "set-devices",
                    "Devices and sessions",
                    cur == Section::Devices,
                    Section::Devices,
                    t,
                ))
        }))
        .child(side(
            "set-browsers",
            "Browsers",
            cur == Section::Browsers,
            Section::Browsers,
            t,
        ))
        .child(el().h(8.0))
        .child(label(
            "side-pass",
            "PASS",
            type_::SECTION_LABEL,
            t.text_secondary,
        ))
        .child(side(
            "set-autolock",
            "Auto-lock",
            cur == Section::AutoLock,
            Section::AutoLock,
            t,
        ))
        .child(side(
            "set-data",
            "Data",
            cur == Section::Data,
            Section::Data,
            t,
        ));
    row().w_full().h_full().child(sidebar).child(
        col()
            .grow(1.0)
            .h_full()
            .fill(t.surface)
            .px(30.0)
            .py(24.0)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .child(col().w(520.0).gap(10.0).child(page)),
    )
}

pub(super) fn view(s: &State, t: &Theme) -> El {
    let page = match s.acct.section {
        Section::AutoLock => auto_lock(s, t),
        Section::Data => data(s, t),
        Section::Browsers => super::browser::view(s, t),
        _ => general(s, t),
    };
    shell(s, t, page)
}

fn general(s: &State, t: &Theme) -> El {
    let p = &s.acct.prefs;
    let theme_words = match p.theme {
        ThemePref::System => "Match system",
        other => other.name(),
    };
    let mut page = col()
        .gap(10.0)
        .child(page_title("general-title", "General", None, t))
        .child(section_label("appearance-label", "Appearance", t))
        .child(group(
            vec![item_row("theme-row", "Theme", None, value("theme-value", theme_words, t), false, t)
                .on_press(|s: &mut State| s.cycle_theme())],
            t,
        ))
        .child(section_label("clipboard-label", "Clipboard", t))
        .child(group(
            vec![item_row("clip-row", "Clear copied secrets", None, value("clip-value", &clip_words(p.clip_secs), t), false, t)
                .on_press(|s: &mut State| s.cycle_clipboard())],
            t,
        ))
        .child(label("clip-note", "A copied password or code leaves the clipboard on its own. Press the row to change how long it stays.", type_::BODY, t.text_secondary).wrap());
    page = page
        .child(section_label("vault-label", "Vault", t))
        .child(group(vault_rows_view(s, t), t));
    let links = crate::browsers::settings_links();
    if !links.is_empty() {
        let n = links.len();
        let rows = links
            .into_iter()
            .map(|b| {
                let title = if n == 1 {
                    "Install the browser extension".to_string()
                } else {
                    format!("Install the extension for {}", b.name())
                };
                item_row(
                    &format!("ext-row-{}", b.name()),
                    &title,
                    None,
                    chevron(&format!("ext-chev-{}", b.name()), t),
                    false,
                    t,
                )
                .on_press(move |s: &mut State| s.ext_open_store(b))
            })
            .collect();
        page = page
            .child(section_label("ext-label", "Browser extension", t))
            .child(group(rows, t));
    }
    page
}

fn vault_rows_view(s: &State, t: &Theme) -> Vec<El> {
    let items = s.open.as_ref().map_or(0, |o| o.items.len());
    vault_rows(s.is_local())
        .into_iter()
        .map(|r| {
            let key = r.key();
            let chev = chevron(&format!("{key}-chev"), t);
            match r {
                VaultRow::Phrase => item_row(key, "Recovery phrase", None, chev, false, t)
                    .on_press(|s: &mut State| s.show_phrase()),
                VaultRow::Backups => item_row(
                    key,
                    "Backups",
                    backup_note(items, s.acct.prefs.last_backup_ms),
                    chev,
                    false,
                    t,
                )
                .on_press(|s: &mut State| s.open_backups()),
                VaultRow::TurnOnSync => item_row(key, "Turn on sync", None, chev, false, t)
                    .on_press(|s: &mut State| s.start_upgrade()),
                VaultRow::GoOffline => item_row(key, "Go offline", None, chev, false, t)
                    .on_press(|s: &mut State| s.start_downgrade()),
            }
        })
        .collect()
}

fn auto_lock(s: &State, t: &Theme) -> El {
    col()
        .gap(10.0)
        .child(page_title("autolock-title", "Auto-lock", None, t))
        .child(section_label("autolock-label", "Auto-lock and unlock", t))
        .child(group(
            vec![
                item_row(
                    "autolock-row",
                    "Auto-lock",
                    None,
                    row()
                        .gap(8.0)
                        .child(value("autolock-value", &lock_words(s.auto_lock_secs()), t))
                        .child(chevron("autolock-chev", t)),
                    false,
                    t,
                )
                .on_press(|s: &mut State| s.cycle_auto_lock()),
                item_row(
                    "lock-now-row",
                    "Lock now",
                    None,
                    label("lock-now-kbd", "", type_::KBD, t.text_secondary),
                    false,
                    t,
                )
                .on_press(|s: &mut State| s.lock()),
            ],
            t,
        ))
        .child(
            label(
                "autolock-note",
                "These are Pass's own guards for the vault. They are not another recovery phrase.",
                type_::BODY,
                t.text_secondary,
            )
            .wrap(),
        )
}

fn data(_s: &State, t: &Theme) -> El {
    let go = |key: &str, words: &str| {
        item_row(
            key,
            words,
            None,
            chevron(&format!("{key}-chev"), t),
            false,
            t,
        )
    };
    col()
        .gap(10.0)
        .child(page_title("data-title", "Data", None, t))
        .child(section_label("data-label", "Data", t))
        .child(group(
            vec![
                go("data-import", "Import from another manager")
                    .on_press(|s: &mut State| s.data_import()),
                go("data-export", "Export a vault")
                    .on_press(|s: &mut State| s.data_go(Screen::Export)),
            ],
            t,
        ))
        .child(section_label("tools-label", "Vault tools", t))
        .child(group(
            vec![
                go("data-health", "Health").on_press(|s: &mut State| s.data_go(Screen::Health)),
                go("data-travel", "Travel mode")
                    .on_press(|s: &mut State| s.data_go(Screen::Travel)),
            ],
            t,
        ))
}
