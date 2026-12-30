//! The settings area of the screens: the window's own sidebar (shared with the account pages), General
//! (theme, clipboard), Auto-lock and Data.

#[allow(unused_imports)]
use super::*;

use crate::app::account::Section;
use crate::app::settings::{
    ThemePref, VaultRow, backup_note, clip_words, lock_words, remove_words, show_remove_row,
    vault_rows,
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
    let color = if red {
        crate::tokens::red_text(t.dark)
    } else {
        t.text
    };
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

/// One settings-menu row (PW-O70): a 16 px slot with an icon or a chevron, then the words.
fn snav(key: &str, words: &str, on: bool, lead: El, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(30.0)
        .px(10.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .fill(if on { t.selection_row } else { t.sidebar_bg })
        .hover(t.hover)
        .focusable(true)
        .child(el().w(16.0).h(16.0).center().child(lead))
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LIST_ITEM,
            t.text,
        ))
}

fn side(key: &str, words: &str, on: bool, lead: El, to: Section, t: &Theme) -> El {
    snav(key, words, on, lead, t).on_press(move |s: &mut State| s.open_section(to))
}

fn side_head(key: &str, words: &str, t: &Theme) -> El {
    el().px(10.0)
        .pt(14.0)
        .pb(4.0)
        .child(label(key, words, type_::SECTION_LABEL, t.text_tertiary))
}

/// The settings window: its sidebar on the left, one page on the right.
pub(super) fn shell(s: &State, t: &Theme, page: El) -> El {
    let cur = s.acct.section;
    let local = s.is_local();
    let security = matches!(
        cur,
        Section::Security | Section::DeleteWarn | Section::DeleteType
    );
    let c = t.text_secondary;
    let go =
        |key: &str, words: &str, on: bool, to: Section| side(key, words, on, chev_icon(c), to, t);
    let mut sidebar = col()
        .w(225.0)
        .h_full()
        .px(11.0)
        .py(12.0)
        .gap(1.0)
        .fill(t.sidebar_bg)
        .child(
            row()
                .key("settings-back")
                .role("button")
                .label("Back to Pass".to_string())
                .h(30.0)
                .px(10.0)
                .gap(10.0)
                .items_center()
                .radius(8.0)
                .hover(t.hover)
                .focusable(true)
                .child(el().w(16.0).h(16.0).center().child(chev_left_icon(c)))
                .child(label(
                    "settings-back-label",
                    "Back to Pass",
                    type_::LIST_ITEM,
                    t.text,
                ))
                .on_press(|s: &mut State| s.leave_settings()),
        )
        .child(side_head("side-settings", "SETTINGS", t))
        .child(side(
            "set-general",
            "General",
            cur == Section::General,
            gear_icon(t),
            Section::General,
            t,
        ));
    if !local {
        sidebar = sidebar.child(side(
            "set-account",
            "Account",
            cur == Section::Account,
            el(),
            Section::Account,
            t,
        ));
        // A vault on this computer has no sign-in: no such row there.
        sidebar = sidebar.child(side(
            "set-security",
            "Sign-in and security",
            security,
            shield_icon(t),
            Section::Security,
            t,
        ));
        sidebar = sidebar.child(side(
            "set-devices",
            "Devices and sessions",
            cur == Section::Devices,
            el(),
            Section::Devices,
            t,
        ));
    }
    sidebar = sidebar
        .child(side_head("side-pass", "PASS", t))
        .child(go(
            "set-autolock",
            "Auto-lock",
            cur == Section::AutoLock,
            Section::AutoLock,
        ))
        .child(go(
            "set-browsers",
            "Autofill",
            cur == Section::Browsers,
            Section::Browsers,
        ))
        .child(go("set-data", "Data", cur == Section::Data, Section::Data));
    if local {
        sidebar = sidebar
            .child(
                snav("set-backups", "Backups", false, chev_icon(c), t)
                    .on_press(|s: &mut State| s.open_backups()),
            )
            .child(
                snav("set-sync", "Turn on sync", false, chev_icon(c), t)
                    .on_press(|s: &mut State| s.start_upgrade()),
            );
    }
    let sidebar = sidebar
        .child(spacer())
        .child(el().h(1.0).fill(t.card_border))
        .child(
            col().px(12.0).pt(10.0).pb(4.0).child(
                label(
                    "side-note",
                    "Settings open inside the app. Esc goes back.",
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            ),
        );
    row()
        .w_full()
        .h_full()
        .child(sidebar)
        .child(el().w(1.0).h_full().fill(t.card_border))
        .child(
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
        .child(page_title("general-title", "General", None, t));
    if !s.is_local() && s.open.is_some() {
        page = page.child(group(
            vec![
                item_row(
                    "signin-device-row",
                    "Sign in a new device",
                    Some("Scan or type the code shown by the extension or another app"),
                    chevron("signin-device-chev", t),
                    false,
                    t,
                )
                .on_press(|s: &mut State| s.open_link_approve()),
            ],
            t,
        ));
    }
    page = page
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
    let links = crate::ext_links::settings_links();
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
    let items = s.open.as_ref().map_or(0, |o| {
        o.items.iter().filter(|(_, i)| i.trashed.is_none()).count()
    });
    vault_rows(s.is_local())
        .into_iter()
        .map(|r| {
            let key = r.key();
            let chev = chevron(&format!("{key}-chev"), t);
            match r {
                VaultRow::Phrase => item_row(key, "Master key", None, chev, false, t)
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
                "These are Pass's own guards for the vault. They are not another master key.",
                type_::BODY,
                t.text_secondary,
            )
            .wrap(),
        )
}

fn data(s: &State, t: &Theme) -> El {
    let weak = if s.is_local() { weak_count(s) } else { None };
    let go = |key: &str, words: &str, ic: Ic| {
        let val = if matches!(ic, Ic::Health) {
            weak.map(|n| format!("{n} weak"))
        } else {
            None
        };
        go_ic(key, words, ic, val, t)
    };
    fn go_ic(key: &str, words: &str, ic: Ic, val: Option<String>, t: &Theme) -> El {
        let c = t.text;
        let glyph_el = match ic {
            Ic::Export => tray(true, c),
            Ic::Import => tray(false, c),
            Ic::Health => heart_icon(t),
            other => icon(other, c),
        };
        item_row_ic(
            key,
            words,
            None,
            Some(glyph_el),
            row()
                .gap(10.0)
                .items_center()
                .children(val.map(|v| value(&format!("{key}-value"), &v, t)))
                .child(chevron(&format!("{key}-chev"), t)),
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
                                .child(cloud_off_icon(t.text_secondary, t.hover))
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
                        &format!(
                            "Everything here stays on {}. Nothing is sent anywhere.",
                            crate::platform::device_name()
                        ),
                        type_::BODY,
                        t.text_secondary,
                    )
                    .wrap()
                })),
        )
        .child(section_label("data-label", "Data", t))
        .child(group(
            {
                let mut rows = Vec::new();
                if !s.plan_ended() && !s.only_look() {
                    rows.push(
                        go("data-import", "Import from another manager", Ic::Export)
                            .on_press(|s: &mut State| s.data_import()),
                    );
                }
                rows.push(
                    go("data-export", "Export a vault", Ic::Import)
                        .on_press(|s: &mut State| s.open_export()),
                );
                rows
            },
            t,
        ))
        .child(section_label("tools-label", "Vault tools", t))
        .child(group(
            {
                let mut rows = vec![
                    go("data-health", "Health", Ic::Health)
                        .on_press(|s: &mut State| s.open_health()),
                ];
                // Travel mode needs an account: a local vault (PW-O70) shows Health only.
                if !s.is_local() {
                    rows.push(
                        go("data-travel", "Travel mode", Ic::Travel)
                            .on_press(|s: &mut State| s.open_travel()),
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
                    &format!(
                        "Remove this vault from {}",
                        crate::platform::device_name()
                    ),
                    None,
                    Some(trash_icon(t.red)),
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

/// A solid stroke of `w` x `h` at (`x`, `y`) inside a 16 px icon box, turned by `rot` radians.
fn stroke(x: f32, y: f32, w: f32, h: f32, rot: f32, c: rune::Color) -> El {
    el().w(w)
        .h(h)
        .radius(0.75)
        .fill(c)
        .rotate(rot)
        .absolute(x, y)
}

fn frame(w: f32, h: f32) -> El {
    el().w(w).h(h)
}

/// An outlined box of the icon, `x`, `y` from the top left of its frame.
fn outline(x: f32, y: f32, w: f32, h: f32, r: f32, c: rune::Color) -> El {
    el().w(w).h(h).radius(r).border(1.5, c).absolute(x, y)
}

const QUARTER: f32 = 0.785;

/// Thin right chevron, about 6 x 12.
fn chev_icon(c: rune::Color) -> El {
    frame(8.0, 12.0)
        .child(stroke(0.8, 2.9, 6.5, 1.4, QUARTER, c))
        .child(stroke(0.8, 7.7, 6.5, 1.4, -QUARTER, c))
}

/// Thin left chevron.
fn chev_left_icon(c: rune::Color) -> El {
    frame(8.0, 12.0)
        .child(stroke(0.7, 2.9, 6.5, 1.4, -QUARTER, c))
        .child(stroke(0.7, 7.7, 6.5, 1.4, QUARTER, c))
}

/// A drawn outline icon (PNG at 3x, light and dark): 0 gear, 1 shield, 2 heart. Loaded once per variant.
fn png_icon(kind: usize, dark: bool, w: f32, h: f32) -> El {
    use std::sync::OnceLock;
    type Slot = OnceLock<(rune::ImageCache, rune::Image)>;
    static SLOTS: [Slot; 6] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    let bytes: [&[u8]; 6] = [
        include_bytes!("../../assets/nav-gear.png"),
        include_bytes!("../../assets/nav-gear-dark.png"),
        include_bytes!("../../assets/nav-shield.png"),
        include_bytes!("../../assets/nav-shield-dark.png"),
        include_bytes!("../../assets/row-heart.png"),
        include_bytes!("../../assets/row-heart-dark.png"),
    ];
    let n = kind * 2 + usize::from(dark);
    let (_, image) = SLOTS[n].get_or_init(|| {
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let image = cache.load(bytes[n]);
        let _ = image.wait();
        (cache, image)
    });
    el().w(w).h(h).pixels(image.pixels())
}

fn gear_icon(t: &Theme) -> El {
    png_icon(0, t.dark, 16.0, 16.0)
}

fn shield_icon(t: &Theme) -> El {
    png_icon(1, t.dark, 16.0, 16.0)
}

/// Outline heart, about 18 px.
fn heart_icon(t: &Theme) -> El {
    png_icon(2, t.dark, 18.0, 16.0)
}

/// Outline trash can with a handle, about 12 x 14.
fn trash_icon(c: rune::Color) -> El {
    frame(16.0, 16.0)
        .child(outline(5.5, 0.5, 5.0, 3.0, 1.0, c))
        .child(stroke(1.5, 3.0, 13.0, 1.5, 0.0, c))
        .child(outline(3.0, 4.5, 10.0, 11.0, 2.0, c))
}

/// Upload (`up`) or download: an arrow going out of / into an open tray.
fn tray(up: bool, c: rune::Color) -> El {
    let (stem_y, head_y, left, right) = if up {
        (2.0, 3.75, -QUARTER, QUARTER)
    } else {
        (1.5, 9.25, QUARTER, -QUARTER)
    };
    let stem_h = 9.0;
    frame(16.0, 16.0)
        .child(stroke(1.0, 9.5, 1.5, 6.0, 0.0, c))
        .child(stroke(13.5, 9.5, 1.5, 6.0, 0.0, c))
        .child(stroke(1.0, 14.0, 13.5, 1.5, 0.0, c))
        .child(stroke(7.25, stem_y, 1.5, stem_h, 0.0, c))
        .child(stroke(3.75, head_y - 0.75, 5.0, 1.5, left, c))
        .child(stroke(7.25, head_y - 0.75, 5.0, 1.5, right, c))
}

/// Outline lock: the shackle over a body that hides its lower half.
fn lock_icon(c: rune::Color, bg: rune::Color) -> El {
    frame(16.0, 16.0)
        .child(outline(3.5, 0.5, 9.0, 10.0, 4.5, c))
        .child(
            el().w(14.0)
                .h(9.0)
                .radius(2.0)
                .border(1.5, c)
                .fill(bg)
                .absolute(1.0, 6.5),
        )
}

/// Outline key: a round bow and a slanted shaft with one tooth.
fn key_icon(c: rune::Color) -> El {
    frame(16.0, 16.0)
        .child(outline(1.0, 7.5, 7.0, 7.0, 3.5, c))
        .child(stroke(5.0, 6.2, 10.0, 1.5, -QUARTER, c))
        .child(stroke(11.2, 3.0, 1.5, 3.0, -QUARTER, c))
}

/// The "Offline" pill's cloud: an outline cloud with a slash through it.
fn cloud_off_icon(c: rune::Color, bg: rune::Color) -> El {
    frame(16.0, 14.0)
        .child(outline(3.5, 1.5, 7.0, 7.0, 3.5, c))
        .child(
            el().w(14.0)
                .h(7.5)
                .radius(3.75)
                .border(1.5, c)
                .fill(bg)
                .absolute(1.0, 5.0),
        )
        .child(stroke(-1.5, 6.25, 19.0, 1.5, QUARTER, c))
}

type WeakKey = (uuid::Uuid, usize, i64);

thread_local! {
    static WEAK: std::cell::RefCell<Option<(WeakKey, usize)>> =
        const { std::cell::RefCell::new(None) };
}

/// Weak passwords in the open local vault, for the Health row (PW-O70). Worked out once per change of the
/// items, not on every frame.
fn weak_count(s: &State) -> Option<usize> {
    let open = s.open.as_ref()?;
    let key = (
        open.vault_id,
        open.items.len(),
        open.items.iter().map(|(_, i)| i.updated).sum::<i64>(),
    );
    WEAK.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((k, n)) = &*c
            && *k == key
        {
            return Some(*n);
        }
        let n = crate::flow::health::local_report(open.vault_id, &open.items, 0)
            .weak
            .len();
        *c = Some((key, n));
        Some(n)
    })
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
    let red = t.red;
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

/// A line of the left-pane footer: an outline lock (0) or key (1), then the words.
fn trust(key: &str, icon: usize, words: &str, t: &Theme) -> El {
    let c = t.text_secondary;
    let glyph = if icon == 0 {
        lock_icon(c, t.card)
    } else {
        key_icon(c)
    };
    row()
        .gap(14.0)
        .child(
            col()
                .w(24.0)
                .child(el().h(2.0))
                .child(row().w(24.0).items_center().child(glyph)),
        )
        .child(
            label(key, words, type_::BODY, t.text_secondary)
                .wrap()
                .grow(1.0),
        )
}

/// The "Remove this vault" screen (PW-O70b, and PW-O70c when the 12 words are wrong).
fn remove_view(s: &State, t: &Theme) -> El {
    let wrong = s.remove_key_wrong();
    let ok = s.remove_key_ok();
    let red = t.red;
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
                    &format!(
                        "Stays on {}. Nothing is sent anywhere.",
                        crate::platform::device_name()
                    ),
                    t,
                ))
                .child(trust(
                    "trust-2",
                    1,
                    "No account needed. Your password or master key opens it.",
                    t,
                )),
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
                "This deletes the only copy of this vault on this device. There is no account behind it. Only a backup file can bring it back.",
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
                            crate::tokens::red_text(t.dark),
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
    if let Some(words) = s.acct.problem {
        c = c.child(
            label(
                "remove-problem",
                words,
                type_::BUTTON,
                crate::tokens::red_text(t.dark),
            )
            .wrap(),
        );
    }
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
        .child(trash_icon(rune::oklch(1.0, 0.0, 0.0)))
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
