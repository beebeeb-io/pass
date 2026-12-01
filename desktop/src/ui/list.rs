//! The list area of the screens.

#[allow(unused_imports)]
use super::*;
use crate::app::{View, actions_for, counts, groups, tags};

pub(super) const FILTERS: [(&str, Option<ItemType>); 6] = [
    ("All items", None),
    ("Logins", Some(ItemType::Login)),
    ("Notes", Some(ItemType::Note)),
    ("Servers", Some(ItemType::Ssh)),
    ("Cards", Some(ItemType::Card)),
    ("Identities", Some(ItemType::Identity)),
];

/// The chips above the list: the first five filters (PM-03).
const CHIPS: usize = 5;

pub(super) fn nav(key: &str, words: &str, on: bool, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(28.0)
        .px(8.0)
        .items_center()
        .radius(7.0)
        .fill(if on { t.selection_row } else { t.sidebar_bg })
        .hover(t.hover)
        .focusable(true)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LIST_ITEM,
            t.text,
        ))
}

fn lock_label(s: &State) -> String {
    match s.auto_lock_secs() {
        Some(secs) => format!("Auto-lock: {} min", (secs / 60.0).round()),
        None => "Auto-lock: never".to_string(),
    }
}

/// Outline icons for the sidebar, the list rows and the top bar, drawn from boxes (PM-03).
#[derive(Clone, Copy)]
pub(super) enum Ic {
    All,
    Login,
    Note,
    Server,
    Card,
    Ident,
    Fav,
    Archive,
    Trash,
    Tag,
    Gen,
    Import,
    Send,
    Shared,
    Health,
    Emerg,
    Travel,
    Export,
    Gear,
    Search,
    SignOut,
    #[allow(dead_code)] // drawn, not placed yet
    People,
    #[allow(dead_code)]
    Globe,
}

fn ring(d: f32, c: rune::Color) -> El {
    el().w(d).h(d).radius(d / 2.0).border(1.5, c)
}

fn boxr(w: f32, h: f32, r: f32, c: rune::Color) -> El {
    col()
        .w(w)
        .h(h)
        .radius(r)
        .border(1.5, c)
        .items_center()
        .justify_center()
}

fn bar(w: f32, c: rune::Color) -> El {
    el().w(w).h(1.5).radius(1.0).fill(c)
}

fn vbar(h: f32, c: rune::Color) -> El {
    el().w(1.5).h(h).radius(1.0).fill(c)
}

fn glyph(s: &str, c: rune::Color) -> El {
    text(s.to_string()).font(type_::LIST_ITEM).color(c)
}

pub(super) fn icon(k: Ic, c: rune::Color) -> El {
    let b = col().w(16.0).h(16.0).items_center().justify_center();
    match k {
        Ic::All => b.child(
            row()
                .items_center()
                .child(ring(8.0, c))
                .child(bar(6.0, c))
                .child(vbar(4.0, c)),
        ),
        Ic::Login => b
            .child(bar(6.0, c))
            .child(row().gap(3.0).child(vbar(4.0, c)).child(vbar(4.0, c)))
            .child(boxr(12.0, 8.0, 2.0, c)),
        Ic::Note => b.child(
            boxr(11.0, 14.0, 2.0, c)
                .gap(2.0)
                .child(bar(5.0, c))
                .child(bar(5.0, c)),
        ),
        Ic::Server => b.child(text(">_".to_string()).font(type_::KBD).color(c)),
        Ic::Card => b.child(boxr(14.0, 10.0, 2.0, c).gap(2.0).child(bar(9.0, c))),
        Ic::Ident => b.child(
            row()
                .w(14.0)
                .h(10.0)
                .radius(2.0)
                .border(1.5, c)
                .items_center()
                .px(2.0)
                .gap(2.0)
                .child(ring(4.0, c))
                .child(bar(4.0, c)),
        ),
        Ic::Fav => b.child(glyph("\u{2605}", c)),
        Ic::Archive => b
            .child(boxr(14.0, 4.0, 1.0, c))
            .child(boxr(12.0, 7.0, 1.0, c)),
        Ic::Trash => b.child(bar(12.0, c)).child(boxr(9.0, 10.0, 2.0, c)),
        Ic::Tag => b.child(glyph("#", c)),
        Ic::Gen => b.child(glyph("\u{2735}", c)),
        Ic::Import => b.child(glyph("\u{2193}", c)),
        Ic::Send => b.child(glyph("\u{2197}", c)),
        Ic::Shared => b.child(glyph("\u{2199}", c)),
        Ic::Health => b.child(
            ring(12.0, c)
                .center()
                .child(el().w(4.0).h(4.0).radius(2.0).fill(c)),
        ),
        Ic::Emerg => b.child(boxr(10.0, 13.0, 2.0, c).child(bar(4.0, c))),
        Ic::Travel => b.child(ring(13.0, c).center().child(bar(9.0, c))),
        Ic::Export => b.child(glyph("\u{2191}", c)),
        Ic::Gear => b.child(el().w(13.0).h(13.0).radius(6.5).border(3.5, c)),
        Ic::Search => b.child(row().items_end().child(ring(10.0, c)).child(bar(3.0, c))),
        Ic::People => b.child(
            row()
                .gap(1.0)
                .items_end()
                .child(
                    col()
                        .items_center()
                        .gap(1.0)
                        .child(ring(5.0, c))
                        .child(boxr(8.0, 5.0, 3.0, c)),
                )
                .child(
                    col()
                        .items_center()
                        .gap(1.0)
                        .child(ring(5.0, c))
                        .child(boxr(6.0, 5.0, 3.0, c)),
                ),
        ),
        Ic::Globe => b.child(boxr(15.0, 15.0, 7.5, c).child(bar(11.0, c))),
        Ic::SignOut => b.child(glyph("\u{2192}", c)),
    }
}

/// Two letters from the account address, for the round avatar.
fn initials_of(email: &str) -> String {
    let local = email.split('@').next().unwrap_or("");
    let mut parts = local
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty());
    let a = parts.next().unwrap_or("");
    let s: String = match parts.next() {
        Some(b) => a.chars().take(1).chain(b.chars().take(1)).collect(),
        None => a.chars().take(2).collect(),
    };
    if s.is_empty() {
        "?".to_string()
    } else {
        s.to_uppercase()
    }
}

/// The account address, or a plain name for the local vault, which has none.
fn shown_email(s: &State) -> String {
    let e = s.account_email();
    if e.trim().is_empty() {
        "This computer".to_string()
    } else {
        e.to_string()
    }
}

fn round_avatar(key: &str, email: &str, size: f32, t: &Theme) -> El {
    row()
        .w(size)
        .h(size)
        .radius(size / 2.0)
        .center()
        .fill(t.accent_wash)
        .child(label(
            key,
            &initials_of(email),
            type_::AVATAR_INITIALS,
            t.text,
        ))
}

fn icon_btn(key: &str, words: &str, ic: Ic, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .w(24.0)
        .h(24.0)
        .center()
        .radius(6.0)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(icon(ic, t.text_secondary))
}

/// A sidebar item: icon, name, count muted at the right (PM-03).
fn side_nav(key: &str, ic: Ic, words: &str, n: Option<usize>, on: bool, t: &Theme) -> El {
    let mut r = row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(26.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .radius(7.0)
        .fill(if on { t.selection_row } else { t.sidebar_bg })
        .hover(t.hover)
        .focusable(true)
        .child(icon(ic, t.text_secondary))
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LIST_ITEM,
            t.text,
        ))
        .child(spacer());
    if let Some(n) = n {
        r = r.child(label(
            &format!("{key}-count"),
            &n.to_string(),
            type_::BADGE,
            t.text_tertiary,
        ));
    }
    r
}

fn section(key: &str, words: &str, t: &Theme) -> El {
    row()
        .px(8.0)
        .py(2.0)
        .child(label(key, words, type_::SECTION_LABEL, t.text_tertiary))
}

fn sidebar_brand(t: &Theme) -> El {
    row()
        .px(8.0)
        .gap(8.0)
        .items_center()
        .child(super::auth::logo_mark(24.0))
        .child(
            col()
                .gap(1.0)
                .child(
                    row()
                        .child(label("wordmark", "beebeeb", type_::WORDMARK, t.text))
                        .child(label(
                            "wordmark-io",
                            ".io",
                            type_::WORDMARK,
                            crate::tokens::amber(),
                        )),
                )
                .child(label(
                    "product",
                    "PASS",
                    type_::CAPTION_MONO_SM,
                    t.text_secondary,
                )),
        )
}

pub(super) fn vault(s: &State, t: &Theme) -> El {
    let Some(open) = &s.open else {
        return el();
    };
    let sidebar = sidebar(s, t);
    let visible = s.visible();
    let list = col()
        .w(330.0)
        .h_full()
        .fill(t.bg)
        // The count header of the old list, kept for the automation probe: no size, no ink.
        .child(
            el().key("list-title".to_string())
                .role("heading")
                .label(format!(
                    "{} {}",
                    visible.len(),
                    if visible.len() == 1 { "item" } else { "items" }
                ))
                .h(0.0),
        )
        .child(chips(s, t))
        .child(match s.list.menu {
            Some(i) => menu(s, i, t),
            None => el().h(0.0),
        })
        .child(
            row()
                .grow(1.0)
                .child(
                    col()
                        .grow(1.0)
                        .scroll(rune::ScrollSpec {
                            stick_bottom: false,
                        })
                        .children(rows(s, &visible, t)),
                )
                .child(rail(s, &visible, t)),
        );

    let pane = match s.pane {
        Pane::Detail => detail(s, t),
        Pane::Edit => editor(s, t),
        Pane::Generator => generator(s, t),
        Pane::Import => import(s, t),
    };
    let email = shown_email(s);
    let top = row()
        .h(52.0)
        .px(18.0)
        .gap(10.0)
        .items_center()
        .fill(t.bg)
        .child(
            row()
                .w(420.0)
                .h(30.0)
                .px(10.0)
                .gap(8.0)
                .items_center()
                .radius(8.0)
                .fill(t.field)
                .child(icon(Ic::Search, t.text_tertiary))
                .child(
                    text_input(&s.search, type_::SEARCH)
                        .key("vault-search".to_string())
                        .label("Search Pass".to_string())
                        .single_line()
                        .color(t.text)
                        .placeholder("Search Pass".to_string(), t.text_tertiary)
                        .grow(1.0)
                        .on_edit(|s: &mut State| &mut s.search),
                )
                .children(search_hint(t)),
        )
        .child(spacer())
        .child(
            row()
                .key("top-new".to_string())
                .role("button")
                .label("New item".to_string())
                .h(28.0)
                .px(12.0)
                .gap(6.0)
                .items_center()
                .radius(6.0)
                .fill(t.accent)
                .focusable(true)
                .child(
                    text("+".to_string())
                        .font(type_::BUTTON)
                        .color(t.accent_text_on),
                )
                .child(label(
                    "top-new-label",
                    "New item",
                    type_::BUTTON,
                    t.accent_text_on,
                ))
                .on_press(|s: &mut State| s.new_item()),
        )
        .child(round_avatar("top-avatar", &email, 30.0, t));
    let _ = open;
    row()
        .w_full()
        .h_full()
        .child(sidebar)
        .child(el().w(1.0).h_full().fill(t.card_border))
        .child(
            col()
                .w(0.0)
                .grow(1.0)
                .h_full()
                .child(top)
                .child(offline_banner(s, t))
                .child(content_row(
                    row()
                        .w_full()
                        .grow(1.0)
                        .child(list)
                        .child(el().w(1.0).h_full().fill(t.card_border))
                        .child(pane),
                )),
        )
}

/// The vault part of the sidebar. One owned vault: its name, as before. More than one: the vaults with their item
/// counts, the open one marked; a press opens that vault. Local mode adds the offline label, "Turn on sync" and,
/// from 10 items while the phrase is not saved, the phrase reminder.
fn vault_section(s: &State, t: &Theme) -> Vec<El> {
    let Some(open) = &s.open else { return vec![] };
    let vaults = s.vault_list();
    let mut out = vec![];
    if vaults.len() > 1 {
        for (i, (id, name, n)) in vaults.into_iter().enumerate() {
            let key = format!("side-vault-{i}");
            let on = id == open.vault_id;
            out.push(
                side_nav(&key, Ic::Login, &name, Some(n), on, t)
                    .on_press(move |s: &mut State| s.switch_vault(id)),
            );
        }
    } else {
        out.push(side_nav(
            "side-vault-name",
            Ic::Login,
            &open.name,
            Some(open.items.len()),
            false,
            t,
        ));
    }
    if s.is_local() {
        out.push(row().px(36.0).child(label(
            "side-local-label",
            "Offline, on this computer only",
            type_::STATUS,
            t.text_tertiary,
        )));
        out.push(
            side_nav("side-sync", Ic::Send, "Turn on sync", None, false, t)
                .on_press(|s: &mut State| s.start_upgrade()),
        );
        if s.local.phrase_reminder_due(open.items.len()) {
            out.push(
                side_nav(
                    "side-phrase",
                    Ic::Login,
                    "Save your recovery phrase",
                    None,
                    false,
                    t,
                )
                .on_press(|s: &mut State| s.show_phrase()),
            );
        }
    }
    out
}

/// The list and pane row takes the space left (h 0 + grow), so a tall editor scrolls inside its pane
/// instead of pushing the sidebar footer (Lock now, Sign out) out of the window.
fn content_row(r: El) -> El {
    r.h(0.0)
}

/// A square initial tile, as on the board's list rows and detail header.
pub(super) fn avatar(key: &str, title: &str, size: f32, t: &Theme) -> El {
    let initial: String = title
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    row()
        .w(size)
        .h(size)
        .center()
        .radius(8.0)
        .fill(t.selection_row)
        .child(label(key, &initial, type_::LABEL, t.text_secondary))
}

/// The list row's tile: a type icon for servers, cards, notes and identities, else the initial (PM-03).
fn item_tile(i: usize, item: &beebeeb_pass::model::Item, t: &Theme) -> El {
    let ic = match item.item_type {
        ItemType::Ssh => Some(Ic::Server),
        ItemType::Card => Some(Ic::Card),
        ItemType::Note | ItemType::Document => Some(Ic::Note),
        ItemType::Identity => Some(Ic::Ident),
        _ => None,
    };
    match ic {
        Some(ic) => row()
            .w(28.0)
            .h(28.0)
            .center()
            .radius(8.0)
            .fill(t.selection_row)
            .child(icon(ic, t.text_secondary)),
        None => avatar(&format!("row-{i}-initial"), &item.title, 28.0, t),
    }
}

/// Cut a string for the narrow list column (text does not clip there).
fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max.saturating_sub(1)).collect::<String>() + "\u{2026}"
    }
}

/// The list's second line: the first plain field, never a secret.
pub(super) fn subtitle(item: &beebeeb_pass::model::Item) -> String {
    if item.item_type == ItemType::Card {
        let digits: String = item
            .fields
            .iter()
            .find(|f| f.name.to_lowercase().contains("number"))
            .map(|f| f.value.chars().filter(|c| c.is_ascii_digit()).collect())
            .unwrap_or_default();
        if digits.len() >= 4 {
            return format!(
                "\u{2022}\u{2022}\u{2022}\u{2022} {}",
                &digits[digits.len() - 4..]
            );
        }
    }
    let plain =
        |f: &&beebeeb_pass::model::Field| f.kind != FieldKind::Hidden && !f.value.is_empty();
    let named = |f: &&beebeeb_pass::model::Field| {
        let n = f.name.to_lowercase();
        ["username", "user", "email", "host", "url", "website"]
            .iter()
            .any(|k| n.contains(k))
    };
    item.fields
        .iter()
        .filter(plain)
        .find(named)
        .or_else(|| item.fields.iter().find(plain))
        .map_or_else(
            || type_name(item.item_type).to_string(),
            |f| f.value.clone(),
        )
}

pub(super) fn pane_frame(t: &Theme) -> El {
    col()
        .w(0.0)
        .grow(1.0)
        .h_full()
        .fill(t.surface)
        .px(16.0)
        .py(20.0)
        .gap(12.0)
}

const CHIP: TextStyle = TextStyle::new(11.5, 500.0).lh(14.0);

/// The type chips above the list (the board's filter row): the selected one a black pill.
fn chips(s: &State, t: &Theme) -> El {
    row().px(12.0).h(44.0).gap(6.0).items_center().children(
        FILTERS
            .iter()
            .take(CHIPS)
            .enumerate()
            .map(|(i, (name, kind))| {
                let kind = *kind;
                let on = s.filter == kind;
                row()
                    .key(format!("chip-{i}"))
                    .role("button")
                    .label(name.to_string())
                    .h(26.0)
                    .px(11.0)
                    .radius(12.0)
                    .fill(if on { t.text } else { t.selection_row })
                    .hover(t.hover)
                    .focusable(true)
                    .items_center()
                    .child(label(
                        &format!("chip-{i}-label"),
                        if i == 0 { "All" } else { name },
                        CHIP,
                        if on { t.bg } else { t.text_secondary },
                    ))
                    .on_press(move |s: &mut State| s.set_filter(kind))
            }),
    )
}

/// Letter headers and rows; the board's empty and no-result states when there is nothing to show.
fn rows(s: &State, visible: &[usize], t: &Theme) -> Vec<El> {
    let Some(open) = &s.open else { return vec![] };
    if visible.is_empty() {
        let (title, hint) = if !s.search.text.trim().is_empty() {
            (
                "No results",
                format!("Nothing matches \u{201c}{}\u{201d}.", s.search.text.trim()),
            )
        } else if open.items.is_empty() {
            (
                "Your vault is empty",
                "Add your first item, or import from another manager.".to_string(),
            )
        } else {
            match s.list.view {
                View::Trash => (
                    "Trash is empty",
                    "Deleted items wait here until you remove them.".to_string(),
                ),
                View::Archive => (
                    "Nothing archived",
                    "Archive keeps old items out of the way.".to_string(),
                ),
                View::Favorites => (
                    "No favourites yet",
                    "Right-click an item to add it.".to_string(),
                ),
                _ => ("Nothing here", "No items match this view.".to_string()),
            }
        };
        return vec![
            col()
                .w_full()
                .px(20.0)
                .py(40.0)
                .gap(6.0)
                .items_center()
                .child(label("empty-title", title, type_::TITLE, t.text).wrap())
                .child(label("empty-hint", &hint, type_::BODY, t.text_secondary).wrap()),
        ];
    }
    let mut out = vec![];
    for (letter, idx) in groups(&open.items, visible) {
        out.push(
            row()
                .key(format!("group-{letter}"))
                .h(22.0)
                .px(12.0)
                .items_center()
                .child(label(
                    &format!("group-{letter}-label"),
                    &letter.to_string(),
                    type_::SECTION_LABEL,
                    t.text_tertiary,
                )),
        );
        let mut card = col()
            .mx(12.0)
            .radius(10.0)
            .fill(t.card)
            .border(1.0, t.card_border);
        for (k, i) in idx.into_iter().enumerate() {
            if k > 0 {
                card = card.child(
                    row()
                        .px(10.0)
                        .child(el().h(1.0).w(0.0).grow(1.0).fill(t.card_border)),
                );
            }
            card = card.child(item_row(s, i, t));
        }
        out.push(card);
        out.push(el().h(6.0));
    }
    out
}

fn item_row(s: &State, i: usize, t: &Theme) -> El {
    let item = &s.open.as_ref().expect("open vault").items[i].1;
    let on = s.selected == Some(i);
    row()
        .key(format!("row-{i}"))
        .role("button")
        .label(item.title.clone())
        .h(46.0)
        .px(8.0)
        .fill(if on { t.selection_row } else { t.card })
        .hover(t.hover)
        .focusable(true)
        .gap(8.0)
        .items_center()
        .child(item_tile(i, item, t))
        .child(
            col()
                .w(0.0)
                .grow(1.0)
                .justify_center()
                .child(label(
                    &format!("row-{i}-title"),
                    &clip(&item.title, 32),
                    type_::ITEM_TITLE,
                    t.text,
                ))
                .child(label(
                    &format!("row-{i}-sub"),
                    &clip(&subtitle(item), 34),
                    type_::BODY,
                    t.text_secondary,
                )),
        )
        .child(if item.favorite {
            label(
                &format!("row-{i}-fav"),
                "\u{2605}",
                type_::LABEL,
                t.text_secondary,
            )
        } else {
            el().h(0.0)
        })
        .children(chevron(i, t))
        .on_press(move |s: &mut State| s.pick(i))
        // The in-app menu on every platform: the native NSMenu popup was not visible on the signed
        // .app (QA mac-23), and this one is drawn in the list, so it always shows.
        .on_secondary_press(move |s: &mut State, _press, _tx| s.open_menu(i))
}

/// The right-click menu of a row, drawn at the top of the list.
fn menu(s: &State, i: usize, t: &Theme) -> El {
    let Some(item) = s
        .open
        .as_ref()
        .and_then(|o| o.items.get(i))
        .map(|(_, it)| it)
    else {
        return el().h(0.0);
    };
    col()
        .key("row-menu".to_string())
        .mx(10.0)
        .px(4.0)
        .py(4.0)
        .radius(8.0)
        .fill(t.surface)
        .children(actions_for(item).into_iter().map(|a| {
            nav(&format!("menu-{a:?}"), a.label(), false, t)
                .on_press(move |s: &mut State| s.row_action(i, a))
        }))
        .child(nav("menu-close", "Close", false, t).on_press(|s: &mut State| s.close_menu()))
}

/// The index rail: one press per letter present, jumping to its first item.
fn rail(s: &State, visible: &[usize], t: &Theme) -> El {
    let Some(open) = &s.open else {
        return el().h(0.0);
    };
    let g = groups(&open.items, visible);
    if g.len() < 2 {
        return el().h(0.0);
    }
    col()
        .w(18.0)
        .py(4.0)
        .items_center()
        .justify_center()
        .children(g.into_iter().map(|(letter, idx)| {
            let first = idx[0];
            row()
                .key(format!("rail-{letter}"))
                .role("button")
                .label(letter.to_string())
                .w(18.0)
                .h(16.0)
                .center()
                .focusable(true)
                .child(label(
                    &format!("rail-{letter}-label"),
                    &letter.to_string(),
                    type_::STATUS,
                    t.text_tertiary,
                ))
                .on_press(move |s: &mut State| s.pick(first))
        }))
}

/// The sidebar (PM-03): brand, the item filters, VAULTS and TOOLS with icons and counts in a scrolling middle,
/// and one account row (avatar, address, Lock now, Sign out, Settings).
fn sidebar(s: &State, t: &Theme) -> El {
    let Some(open) = &s.open else { return el() };
    let (all, fav, arc, bin) = counts(&open.items);
    let on_detail = s.pane == Pane::Detail;
    let mut scroll = col()
        .w_full()
        .h(0.0)
        .grow(1.0)
        .gap(2.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        });
    let ics = [
        Ic::All,
        Ic::Login,
        Ic::Note,
        Ic::Server,
        Ic::Card,
        Ic::Ident,
    ];
    for (i, (name, kind)) in FILTERS.iter().enumerate() {
        let kind = *kind;
        let n = match kind {
            None => all,
            Some(k) => open
                .items
                .iter()
                .filter(|(_, it)| it.item_type == k)
                .count(),
        };
        scroll = scroll.child(
            side_nav(
                &format!("filter-{i}"),
                ics[i],
                name,
                Some(n),
                on_detail && s.list.view == View::All && s.filter == kind,
                t,
            )
            .on_press(move |s: &mut State| s.set_filter(kind)),
        );
    }
    let entries: [(&str, Ic, &str, usize, View); 3] = [
        ("view-fav", Ic::Fav, "Favourites", fav, View::Favorites),
        ("view-archive", Ic::Archive, "Archive", arc, View::Archive),
        ("view-trash", Ic::Trash, "Trash", bin, View::Trash),
    ];
    for (key, ic, words, n, view) in entries {
        let on = s.list.view == view && on_detail;
        scroll = scroll.child(
            side_nav(key, ic, words, Some(n), on, t)
                .on_press(move |s: &mut State| s.set_view(view.clone())),
        );
    }
    scroll = scroll
        .child(el().h(3.0))
        .child(section("side-vault", "VAULTS", t));
    scroll = scroll.children(vault_section(s, t));
    let tags = tags(&open.items);
    if !tags.is_empty() {
        scroll = scroll
            .child(el().h(3.0))
            .child(section("side-tags", "TAGS", t));
        for (i, (name, n)) in tags.into_iter().enumerate() {
            let view = View::Tag(name.clone());
            let on = s.list.view == view;
            scroll = scroll.child(
                side_nav(&format!("tag-{i}"), Ic::Tag, &name, Some(n), on, t)
                    .on_press(move |s: &mut State| s.set_view(view.clone())),
            );
        }
    }
    scroll = scroll
        .child(el().h(3.0))
        .child(section("side-tools", "TOOLS", t));
    let tools: [(&str, Ic, &str, bool); 8] = [
        (
            "nav-generator",
            Ic::Gen,
            "Generator",
            s.pane == Pane::Generator,
        ),
        ("nav-import", Ic::Import, "Import", s.pane == Pane::Import),
        ("nav-send", Ic::Send, "Send links", false),
        ("nav-incoming", Ic::Shared, "Shared with me", false),
        ("nav-health", Ic::Health, "Health", false),
        ("nav-emergency", Ic::Emerg, "Emergency access", false),
        ("nav-travel", Ic::Travel, "Travel mode", false),
        ("nav-export", Ic::Export, "Export", false),
    ];
    for (key, ic, words, on) in tools {
        let r = side_nav(key, ic, words, None, on, t);
        scroll = scroll.child(match key {
            "nav-generator" => r.on_press(|s: &mut State| s.open_generator()),
            "nav-import" => r.on_press(|s: &mut State| s.open_import()),
            "nav-send" => r.on_press(|s: &mut State| s.open_send()),
            "nav-incoming" => r.on_press(|s: &mut State| s.open_incoming()),
            "nav-health" => r.on_press(|s: &mut State| s.open_health()),
            "nav-emergency" => r.on_press(|s: &mut State| s.open_emergency()),
            "nav-travel" => r.on_press(|s: &mut State| s.open_travel()),
            _ => r.on_press(|s: &mut State| s.open_export()),
        });
    }
    let email = shown_email(s);
    col()
        .w(232.0)
        .h_full()
        .px(10.0)
        .py(14.0)
        .gap(6.0)
        .fill(t.sidebar_bg)
        .child(sidebar_brand(t))
        .child(el().h(2.0))
        .child(scroll)
        .child(el().h(1.0).w_full().fill(t.card_border))
        .child(
            row()
                .h(34.0)
                .px(6.0)
                .gap(8.0)
                .items_center()
                .child(
                    // The account area: the avatar and address; a press cycles the auto-lock time (its
                    // accessible name is the current setting).
                    row()
                        .key("auto-lock".to_string())
                        .role("button")
                        .label(lock_label(s))
                        .w(0.0)
                        .grow(1.0)
                        .h(28.0)
                        .gap(8.0)
                        .items_center()
                        .focusable(true)
                        .child(round_avatar("side-avatar", &email, 24.0, t))
                        .child(label(
                            "side-email",
                            &email,
                            type_::BODY_SM,
                            t.text_secondary,
                        ))
                        .on_press(|s: &mut State| s.cycle_auto_lock()),
                )
                .child(
                    icon_btn("lock-now", "Lock now", Ic::Login, t)
                        .on_press(|s: &mut State| s.lock()),
                )
                // A local vault has no account to sign out of: Lock now only (as iOS).
                .children((!s.is_local()).then(|| {
                    icon_btn("sign-out", "Sign out", Ic::SignOut, t)
                        .on_press(|s: &mut State| s.sign_out())
                }))
                .child(
                    icon_btn("nav-settings", "Settings", Ic::Gear, t)
                        .on_press(|s: &mut State| s.open_settings()),
                ),
        )
}

/// Row chevron.
fn chevron(i: usize, t: &Theme) -> Vec<El> {
    vec![label(
        &format!("row-{i}-chevron"),
        "\u{203a}",
        type_::LABEL,
        t.text_tertiary,
    )]
}

/// The shortcut hint at the end of the search bar: ⌘K on macOS, Ctrl K elsewhere.
fn search_hint(t: &Theme) -> Vec<El> {
    let words = if cfg!(target_os = "macos") {
        "\u{2318}K"
    } else {
        "Ctrl K"
    };
    vec![
        row()
            .h(20.0)
            .px(6.0)
            .radius(5.0)
            .center()
            .fill(t.selection_row)
            .child(label("search-kbd", words, type_::KBD, t.text_tertiary)),
    ]
}
