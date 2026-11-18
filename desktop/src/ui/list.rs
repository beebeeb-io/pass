//! The list area of the screens.

#[allow(unused_imports)]
use super::*;
use crate::app::{View, actions_for, counts, groups, tags};

pub(super) const FILTERS: [(&str, Option<ItemType>); 5] = [
    ("All items", None),
    ("Logins", Some(ItemType::Login)),
    ("Secure notes", Some(ItemType::Note)),
    ("Cards", Some(ItemType::Card)),
    ("Identities", Some(ItemType::Identity)),
];

pub(super) fn nav(key: &str, words: &str, on: bool, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(28.0)
        .px(8.0)
        .radius(7.0)
        .fill(if on { t.selection_row } else { t.sidebar_bg })
        .hover(t.hover)
        .focusable(true)
        .child(label(&format!("{key}-label"), words, type_::LIST_ITEM, t.text))
}

pub(super) fn lock_label(s: &State) -> String {
    match s.auto_lock_secs() {
        Some(secs) => format!("Auto-lock: {} min", (secs / 60.0).round()),
        None => "Auto-lock: never".to_string(),
    }
}

pub(super) fn vault(s: &State, t: &Theme) -> El {
    let Some(open) = &s.open else { return el() };
    let sidebar = col()
        .w(200.0)
        .h_full()
        .px(8.0)
        .py(12.0)
        .gap(2.0)
        .fill(t.sidebar_bg)
        .child(lockup(t))
        .child(el().h(12.0))
        .child(label("side-vault", &open.name, type_::SECTION_LABEL, t.text_secondary))
        .children(FILTERS.iter().enumerate().map(|(i, (name, kind))| {
            let kind = *kind;
            nav(&format!("filter-{i}"), name, s.pane == Pane::Detail && s.filter == kind, t)
                .on_press(move |s: &mut State| s.set_filter(kind))
        }))
        .child(el().h(8.0))
        .children(views(s, t))
        .child(el().h(8.0))
        .child(nav("nav-new", "New item", s.pane == Pane::Edit, t).on_press(|s: &mut State| s.new_item()))
        .child(nav("nav-generator", "Generator", s.pane == Pane::Generator, t).on_press(|s: &mut State| s.open_generator()))
        .child(nav("nav-import", "Import", s.pane == Pane::Import, t).on_press(|s: &mut State| s.open_import()))
        .child(nav("nav-send", "Send links", false, t).on_press(|s: &mut State| s.open_send()))
        .child(nav("nav-incoming", "Shared with me", false, t).on_press(|s: &mut State| s.open_incoming()))
        .child(nav("nav-health", "Health", false, t).on_press(|s: &mut State| s.open_health()))
        .child(nav("nav-emergency", "Emergency access", false, t).on_press(|s: &mut State| s.open_emergency()))
        .child(nav("nav-travel", "Travel mode", false, t).on_press(|s: &mut State| s.open_travel()))
        .child(nav("nav-export", "Export", false, t).on_press(|s: &mut State| s.open_export()))
        .child(nav("nav-settings", "Settings", false, t).on_press(|s: &mut State| s.open_settings()))
        .child(spacer())
        .child(match &s.note {
            // Offline, the banner above the list carries the reason.
            Some(words) if open.online => label("side-note", words, type_::STATUS, t.text_secondary),
            _ => el().h(0.0),
        })
        .child(nav("auto-lock", &lock_label(s), false, t).on_press(|s: &mut State| s.cycle_auto_lock()))
        .child(outline("lock-now", "Lock now", t).on_press(|s: &mut State| s.lock()))
        .child(outline("sign-out", "Sign out", t).on_press(|s: &mut State| s.sign_out()));

    let visible = s.visible();
    let list = col()
        .w(300.0)
        .h_full()
        .fill(t.bg)
        .child(
            row().h(44.0).px(14.0).items_center().child(label(
                "list-title",
                &format!("{} {}", visible.len(), if visible.len() == 1 { "item" } else { "items" }),
                type_::TITLE,
                t.text,
            )),
        )
        .child(chips(s, t))
        .child(match s.list.menu {
            Some(i) => menu(s, i, t),
            None => el().h(0.0),
        })
        .child(
            row()
                .grow(1.0)
                .child(col().grow(1.0).scroll(rune::ScrollSpec { stick_bottom: false }).children(rows(s, &visible, t)))
                .child(rail(s, &visible, t)),
        );

    let pane = match s.pane {
        Pane::Detail => detail(s, t),
        Pane::Edit => editor(s, t),
        Pane::Generator => generator(s, t),
        Pane::Import => import(s, t),
    };
    let top = row()
        .h(52.0)
        .px(14.0)
        .gap(12.0)
        .items_center()
        .fill(t.bg)
        .child(
            row()
                .w(0.0)
                .grow(1.0)
                .h(32.0)
                .px(10.0)
                .radius(8.0)
                .fill(t.field)
                .child(
                    text_input(&s.search, type_::SEARCH)
                        .key("vault-search".to_string())
                        .label("Search Pass".to_string())
                        .single_line()
                        .color(t.text)
                        .placeholder("Search Pass".to_string(), t.text_tertiary)
                        .grow(1.0)
                        .on_edit(|s: &mut State| &mut s.search),
                ),
        )
        .child(primary("top-new", "New item", t).on_press(|s: &mut State| s.new_item()));
    row().w_full().h_full().child(sidebar).child(col().w(0.0).grow(1.0).h_full().child(top).child(offline_banner(s, t)).child(row().w_full().grow(1.0).child(list).child(pane)))
}

/// A square initial tile, as on the board's list rows and detail header.
pub(super) fn avatar(key: &str, title: &str, size: f32, t: &Theme) -> El {
    let initial: String = title.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    row()
        .w(size)
        .h(size)
        .center()
        .radius(8.0)
        .fill(t.selection_row)
        .child(label(key, &initial, type_::LABEL, t.text_secondary))
}

/// The list's second line: the first plain field, never a secret.
pub(super) fn subtitle(item: &beebeeb_pass::model::Item) -> String {
    item.fields
        .iter()
        .find(|f| f.kind != FieldKind::Hidden && !f.value.is_empty())
        .map_or_else(|| type_name(item.item_type).to_string(), |f| f.value.clone())
}

pub(super) fn pane_frame(t: &Theme) -> El {
    col().w(0.0).grow(1.0).h_full().fill(t.surface).px(24.0).py(20.0).gap(12.0)
}

/// The type chips above the list (the board's filter row).
fn chips(s: &State, t: &Theme) -> El {
    row().px(14.0).h(34.0).gap(6.0).items_center().children(FILTERS.iter().enumerate().map(|(i, (name, kind))| {
        let kind = *kind;
        let on = s.filter == kind;
        row()
            .key(format!("chip-{i}"))
            .role("button")
            .label(name.to_string())
            .h(24.0)
            .px(10.0)
            .radius(12.0)
            .fill(if on { t.selection_row } else { t.field })
            .hover(t.hover)
            .focusable(true)
            .items_center()
            .child(label(&format!("chip-{i}-label"), chip_name(i, name), type_::STATUS, if on { t.text } else { t.text_secondary }))
            .on_press(move |s: &mut State| s.set_filter(kind))
    }))
}

fn chip_name(i: usize, name: &'static str) -> &'static str {
    ["All", "Logins", "Notes", "Cards", "IDs"].get(i).copied().unwrap_or(name)
}

/// Sidebar: favourites, archive, trash and the tags in use.
fn views(s: &State, t: &Theme) -> Vec<El> {
    let Some(open) = &s.open else { return vec![] };
    let (all, fav, arc, bin) = counts(&open.items);
    let mut out = vec![];
    let entries: [(&str, String, View); 4] = [
        ("view-all", format!("All ({all})"), View::All),
        ("view-fav", format!("Favourites ({fav})"), View::Favorites),
        ("view-archive", format!("Archive ({arc})"), View::Archive),
        ("view-trash", format!("Trash ({bin})"), View::Trash),
    ];
    for (key, words, view) in entries {
        let on = s.list.view == view && s.pane == Pane::Detail;
        out.push(nav(key, &words, on, t).on_press(move |s: &mut State| s.set_view(view.clone())));
    }
    let tags = tags(&open.items);
    if !tags.is_empty() {
        out.push(label("side-tags", "Tags", type_::SECTION_LABEL, t.text_secondary));
        for (i, (name, n)) in tags.into_iter().enumerate() {
            let view = View::Tag(name.clone());
            let on = s.list.view == view;
            out.push(nav(&format!("tag-{i}"), &format!("{name} ({n})"), on, t).on_press(move |s: &mut State| s.set_view(view.clone())));
        }
    }
    out
}

/// Letter headers and rows; the board's empty and no-result states when there is nothing to show.
fn rows(s: &State, visible: &[usize], t: &Theme) -> Vec<El> {
    let Some(open) = &s.open else { return vec![] };
    if visible.is_empty() {
        let (title, hint) = if !s.search.text.trim().is_empty() {
            ("No results", format!("Nothing matches \u{201c}{}\u{201d}.", s.search.text.trim()))
        } else if open.items.is_empty() {
            ("Your vault is empty", "Add your first item, or import from another manager.".to_string())
        } else {
            match s.list.view {
                View::Trash => ("Trash is empty", "Deleted items wait here until you remove them.".to_string()),
                View::Archive => ("Nothing archived", "Archive keeps old items out of the way.".to_string()),
                View::Favorites => ("No favourites yet", "Right-click an item to add it.".to_string()),
                _ => ("Nothing here", "No items match this view.".to_string()),
            }
        };
        return vec![
            col()
                .px(20.0)
                .py(40.0)
                .gap(6.0)
                .items_center()
                .child(label("empty-title", title, type_::TITLE, t.text))
                .child(label("empty-hint", &hint, type_::BODY, t.text_secondary)),
        ];
    }
    let mut out = vec![];
    for (letter, idx) in groups(&open.items, visible) {
        out.push(row().key(format!("group-{letter}")).h(22.0).px(14.0).items_center().child(label(
            &format!("group-{letter}-label"),
            &letter.to_string(),
            type_::SECTION_LABEL,
            t.text_tertiary,
        )));
        for i in idx {
            out.push(item_row(s, i, t));
        }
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
        .h(48.0)
        .px(14.0)
        .fill(if on { t.selection_row } else { t.bg })
        .hover(t.hover)
        .focusable(true)
        .gap(10.0)
        .items_center()
        .child(avatar(&format!("row-{i}-initial"), &item.title, 28.0, t))
        .child(
            col()
                .grow(1.0)
                .justify_center()
                .child(label(&format!("row-{i}-title"), &item.title, type_::ITEM_TITLE, t.text))
                .child(label(&format!("row-{i}-sub"), &subtitle(item), type_::BODY, t.text_secondary)),
        )
        .child(if item.favorite { label(&format!("row-{i}-fav"), "\u{2605}", type_::LABEL, t.text_secondary) } else { el().h(0.0) })
        .on_press(move |s: &mut State| s.pick(i))
        .on_secondary_press(move |s: &mut State, press, tx| {
            #[cfg(target_os = "macos")]
            crate::app::menu::row_menu(s, tx, i, &press);
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (press, tx);
                s.open_menu(i)
            }
        })
}

/// The right-click menu of a row, drawn at the top of the list.
fn menu(s: &State, i: usize, t: &Theme) -> El {
    let Some(item) = s.open.as_ref().and_then(|o| o.items.get(i)).map(|(_, it)| it) else { return el().h(0.0) };
    col()
        .key("row-menu".to_string())
        .mx(10.0)
        .px(4.0)
        .py(4.0)
        .radius(8.0)
        .fill(t.surface)
        .children(actions_for(item).into_iter().map(|a| {
            nav(&format!("menu-{a:?}"), a.label(), false, t).on_press(move |s: &mut State| s.row_action(i, a))
        }))
        .child(nav("menu-close", "Close", false, t).on_press(|s: &mut State| s.close_menu()))
}

/// The index rail: one press per letter present, jumping to its first item.
fn rail(s: &State, visible: &[usize], t: &Theme) -> El {
    let Some(open) = &s.open else { return el().h(0.0) };
    let g = groups(&open.items, visible);
    if g.len() < 2 {
        return el().h(0.0);
    }
    col().w(18.0).py(4.0).items_center().justify_center().children(g.into_iter().map(|(letter, idx)| {
        let first = idx[0];
        row()
            .key(format!("rail-{letter}"))
            .role("button")
            .label(letter.to_string())
            .w(18.0)
            .h(16.0)
            .center()
            .focusable(true)
            .child(label(&format!("rail-{letter}-label"), &letter.to_string(), type_::STATUS, t.text_tertiary))
            .on_press(move |s: &mut State| s.pick(first))
    }))
}
