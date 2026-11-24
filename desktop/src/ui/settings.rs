//! The settings area of the screens: the window's own sidebar (shared with the account pages), General
//! (theme, clipboard), Auto-lock and Data.

#[allow(unused_imports)]
use super::*;

use crate::app::account::Section;
use crate::app::settings::{
    backup_note, clip_words, lock_words, remove_words, show_remove_row, vault_rows, ThemePref,
    VaultRow,
};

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
    let mut c = col()
        .w_full()
        .radius(10.0)
        .fill(t.paper)
        .border(1.0, t.card_border);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            c = c.child(
                row()
                    .pl(14.0)
                    .child(el().grow(1.0).h(1.0).fill(t.card_border)),
            );
        }
        c = c.child(r);
    }
    c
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
    item_row_ic(key, title, sub, None, trailing, red, t)
}

/// `item_row` with an icon before the words (PW-O70).
pub(super) fn item_row_ic(
    key: &str,
    title: &str,
    sub: Option<&str>,
    icon: Option<El>,
    trailing: El,
    red: bool,
    t: &Theme,
) -> El {
    let color = if red { t.red } else { t.text };
    let has_icon = icon.is_some();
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
        .min_h(if has_icon { 28.0 } else { 40.0 })
        .px(14.0)
        .py(if has_icon { 2.0 } else { 6.0 })
        .gap(if has_icon { 18.0 } else { 10.0 })
        .items_center()
        .hover(t.hover)
        .focusable(true)
        .children(icon)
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
    if s.remove_is_open() {
        return remove_view(s, t);
    }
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

fn data(s: &State, t: &Theme) -> El {
    let go = |key: &str, words: &str, ic: Ic| go_ic(key, words, ic, t);
    fn go_ic(key: &str, words: &str, ic: Ic, t: &Theme) -> El {
        let c = t.text;
        let glyph_el = match ic {
            Ic::Export => tray(true, c),
            Ic::Import => tray(false, c),
            Ic::Health => glyph("health-heart", "♡", c),
            other => icon(other, c),
        };
        item_row_ic(
            key,
            words,
            None,
            Some(glyph_el),
            chevron(&format!("{key}-chev"), t),
            false,
            t,
        )
    }
    let mut page = col()
        .gap(10.0)
        .child(
            col()
                .gap(10.0)
                .child(
                    row()
                        .gap(10.0)
                        .items_center()
                        .child(label("data-title", "Data", H1, t.text))
                        .children(s.is_local().then(|| {
                            row()
                                .key("data-offline")
                                .px(10.0)
                                .h(22.0)
                                .center()
                                .radius(11.0)
                                .fill(t.hover)
                                .gap(5.0)
                                .child(label(
                                    "data-offline-cloud",
                                    "☁",
                                    TextStyle::new(12.0, 400.0).lh(14.0),
                                    t.text_secondary,
                                ))
                                .child(label(
                                    "data-offline-label",
                                    "Offline",
                                    type_::BUTTON,
                                    t.text_secondary,
                                ))
                        })),
                )
                .children(s.is_local().then(|| {
                    label(
                        "data-title-lede",
                        "Everything here stays on this PC. Nothing is sent anywhere.",
                        type_::BODY,
                        t.text_secondary,
                    )
                    .wrap()
                })),
        )
        .child(section_label("data-label", "Data", t))
        .child(group(
            vec![
                go("data-import", "Import from another manager", Ic::Export)
                    .on_press(|s: &mut State| s.data_import()),
                go("data-export", "Export a vault", Ic::Import)
                    .on_press(|s: &mut State| s.data_go(Screen::Export)),
            ],
            t,
        ))
        .child(section_label("tools-label", "Vault tools", t))
        .child(group(
            {
                let mut rows = vec![go("data-health", "Health", Ic::Health)
                    .on_press(|s: &mut State| s.data_go(Screen::Health))];
                // Travel mode needs an account: a local vault (PW-O70) shows Health only.
                if !s.is_local() {
                    rows.push(
                        go("data-travel", "Travel mode", Ic::Travel)
                            .on_press(|s: &mut State| s.data_go(Screen::Travel)),
                    );
                }
                rows
            },
            t,
        ));
    if show_remove_row(s.is_local()) {
        page = page
            .child(group(
                vec![item_row_ic(
                    "data-remove",
                    "Remove this vault from this PC",
                    None,
                    Some(icon(Ic::Trash, t.text)),
                    chevron("data-remove-chev", t),
                    true,
                    t,
                )
                .on_press(|s: &mut State| s.remove_open())],
                t,
            ))
            .child(
                col().px(16.0).child(
                    label(
                        "data-remove-note",
                        "Asks for your master key first. Backup files in your folder are not touched.",
                        type_::BODY,
                        t.text_tertiary,
                    )
                    .wrap(),
                ),
            );
    }
    page
}

/// Upload (`up`) or download tray: the arrow over an open tray.
fn tray(up: bool, c: rune::Color) -> El {
    let arrow = label(
        "tray-arrow",
        if up { "↑" } else { "↓" },
        TextStyle::new(11.0, 500.0).lh(11.0),
        c,
    );
    let base = el().w(12.0).h(4.0).radius(1.0).border(1.5, c);
    let b = col().w(16.0).h(16.0).items_center().justify_center();
    if up {
        b.child(arrow).child(base)
    } else {
        b.child(base).child(arrow)
    }
}

fn glyph(key: &str, g: &str, c: rune::Color) -> El {
    row()
        .w(16.0)
        .h(16.0)
        .center()
        .child(label(key, g, TextStyle::new(15.0, 400.0).lh(16.0), c))
}

const NUM10: rune::TextStyle = rune::TextStyle::new(10.0, 400.0)
    .family(rune::tok::Family::Mono)
    .lh(12.0);
const BOX_H: f32 = 34.0;
const MONO13: rune::TextStyle = rune::TextStyle::new(13.0, 400.0)
    .family(rune::tok::Family::Mono)
    .lh(17.0);

/// PW-O70b / PW-O70c: the 12 master key boxes over one text input (`State::phrase`), like the code boxes.
fn remove_boxes(s: &State, wrong: bool, t: &Theme) -> El {
    let text = &s.phrase.text;
    let words = remove_words(text);
    let active = if text.is_empty() || text.ends_with(char::is_whitespace) {
        words.len()
    } else {
        words.len().saturating_sub(1)
    }
    .min(11);
    let red = crate::tokens::red_text(t.dark);
    // Only when the 12 words were refused: a word that is not in the list is the likely typo.
    let bad_word =
        |w: &str| wrong && !w.is_empty() && bip39::Language::English.find_word(w).is_none();
    let gap = 6.0;
    let bw = (344.0 - 2.0 * gap) / 3.0;
    let mut grid = col().gap(gap);
    for r in 0..4 {
        let mut line = row().gap(gap);
        for c in 0..3 {
            let i = r * 3 + c;
            let shown = words.get(i).cloned().unwrap_or_default();
            let on = i == active && !wrong;
            let mut b = row()
                .key(format!("remove-box-{i}"))
                .w(bw)
                .h(BOX_H)
                .px(10.0)
                .gap(4.0)
                .items_center()
                .radius(7.0)
                .fill(if on { t.paper } else { t.field })
                .border(
                    if on { 2.0 } else { 1.0 },
                    if on {
                        crate::tokens::amber_deep()
                    } else {
                        t.card_border
                    },
                )
                .child(el().w(18.0).child(label(
                    &format!("remove-n-{i}"),
                    &(i + 1).to_string(),
                    NUM10,
                    t.text_tertiary,
                )));
            if bad_word(&shown) {
                b = b.border(2.0, red);
            }
            if !shown.is_empty() {
                b = b.child(label(&format!("remove-word-{i}"), &shown, MONO13, t.text));
            } else if on {
                b = b.child(el().w(1.5).h(16.0).fill(crate::tokens::amber_deep()));
            }
            line = line.child(b);
        }
        grid = grid.child(line);
    }
    let w = bw * 3.0 + gap * 2.0;
    let h = BOX_H * 4.0 + gap * 3.0;
    let capture = text_input(&s.phrase, type_::META_MONO)
        .caret(
            rune::oklch(0.0, 0.0, 0.0).alpha(0.0),
            rune::oklch(0.0, 0.0, 0.0).alpha(0.0),
        )
        .on_edit(|s: &mut State| &mut s.phrase)
        .on_submit(|s: &mut State, _| {
            if s.remove_key_ok() {
                s.remove_vault();
            }
        })
        .key("remove-input")
        .label("Master key".to_string())
        .single_line()
        .color(rune::oklch(0.0, 0.0, 0.0).alpha(0.0))
        .autofocus()
        .absolute(0.0, 0.0)
        .w(w)
        .h(h);
    col().w(w).h(h).child(grid).child(capture)
}

/// A key glyph: the bow, the shaft.
fn ring_key(c: rune::Color) -> El {
    el().w(7.0).h(7.0).radius(3.5).border(1.5, c)
}

fn trust(key: &str, icon: usize, words: &str, t: &Theme) -> El {
    trust_line(key, icon, words, t)
}

/// The "Remove this vault" screen (PW-O70b, and PW-O70c when the 12 words are wrong).
fn remove_view(s: &State, t: &Theme) -> El {
    let wrong = s.remove_key_wrong();
    let ok = s.remove_key_ok();
    let red = crate::tokens::red_text(t.dark);
    let left = row()
        .h_full()
        .child(
            col()
                .w(319.0)
                .h_full()
                .fill(t.card)
                .px(26.0)
                .py(28.0)
                .gap(14.0)
                .child(lockup_brand(t))
                .child(
                    label(
                        "tagline",
                        "Passwords, notes and keys, in one vault.",
                        type_::BODY,
                        t.text_secondary,
                    )
                    .wrap(),
                )
                .child(spacer())
                .child(trust(
                    "trust-1",
                    0,
                    "Stays on this PC. Nothing is sent anywhere.",
                    t,
                ))
                .child(
                    row()
                        .gap(14.0)
                        .child(
                            col().w(24.0).child(el().h(2.0)).child(
                                row().w(24.0).items_center().child(
                                    row()
                                        .items_center()
                                        .child(ring_key(t.text_secondary))
                                        .child(el().w(7.0).h(1.5).fill(t.text_secondary)),
                                ),
                            ),
                        )
                        .child(
                            label(
                                "trust-2",
                                "No account needed. Your password or master key opens it.",
                                type_::BODY,
                                t.text_secondary,
                            )
                            .wrap()
                            .grow(1.0),
                        ),
                ),
        )
        .child(el().w(1.0).h_full().fill(t.card_border));
    let mut c = col()
        .w(344.0)
        .gap(8.0)
        .child(
            row()
                .key("remove-back")
                .role("button")
                .label("Data".to_string())
                .focusable(true)
                .child(label("remove-back-label", "‹  Data", type_::BUTTON, t.text_secondary))
                .on_press(|s: &mut State| s.remove_back()),
        )
        .child(label("remove-title", "Remove this vault", H1, t.text))
        .child(
            label(
                "remove-warning",
                "This deletes the only copy of this vault on this device. There is no account behind it, so nothing can bring it back.",
                type_::BODY,
                t.text_secondary,
            )
            .wrap(),
        );
    if wrong {
        c = c.child(
            row()
                .key("remove-wrong")
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(8.0)
                .radius(10.0)
                .fill(red.alpha(0.16))
                .child(
                    el().w(16.0)
                        .h(16.0)
                        .radius(8.0)
                        .border(1.5, red)
                        .center()
                        .child(label(
                            "remove-wrong-mark",
                            "i",
                            TextStyle::new(10.0, 500.0).lh(12.0),
                            red,
                        )),
                )
                .child(
                    col()
                        .gap(2.0)
                        .grow(1.0)
                        .child(label(
                            "remove-wrong-title",
                            "That master key doesn't open this vault",
                            type_::LABEL,
                            t.text,
                        ))
                        .child(
                            label(
                                "remove-wrong-body",
                                "Check the words against what you wrote down. Nothing was removed.",
                                type_::BUTTON,
                                t.text_secondary,
                            )
                            .wrap(),
                        ),
                ),
        );
    } else {
        c = c.child(
            label(
                "remove-lede",
                "Enter your master key to confirm. Paste all 12 into any box.",
                type_::BODY,
                t.text_secondary,
            )
            .wrap(),
        );
    }
    c = c.child(remove_boxes(s, wrong, t));
    let go = row()
        .key("remove-go")
        .role("button")
        .label("Remove vault".to_string())
        .w_full()
        .h(32.0)
        .center()
        .radius(6.0)
        .gap(8.0)
        .fill(if ok {
            crate::tokens::red_fill()
        } else {
            rune::oklch(0.76, 0.11, 20.0)
        })
        .child(icon(Ic::Trash, rune::oklch(1.0, 0.0, 0.0)))
        .child(label(
            "remove-go-label",
            "Remove vault",
            TextStyle::new(13.0, 400.0).lh(17.0),
            rune::oklch(1.0, 0.0, 0.0),
        ));
    c = c.child(col().pt(10.0).child(if ok {
        go.focusable(true)
            .on_press(|s: &mut State| s.remove_vault())
    } else {
        go
    }));
    row()
        .w_full()
        .h_full()
        .child(left)
        .child(col().grow(1.0).h_full().fill(t.surface).center().child(c))
}
