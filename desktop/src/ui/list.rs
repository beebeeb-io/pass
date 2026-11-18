//! The list area of the screens.

#[allow(unused_imports)]
use super::*;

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
    debug_assert_eq!(AUTO_LOCK.len(), 4);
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
        .child(nav("nav-new", "New item", s.pane == Pane::Edit, t).on_press(|s: &mut State| s.new_item()))
        .child(nav("nav-generator", "Generator", s.pane == Pane::Generator, t).on_press(|s: &mut State| s.open_generator()))
        .child(nav("nav-import", "Import", s.pane == Pane::Import, t).on_press(|s: &mut State| s.open_import()))
        .child(nav("nav-health", "Health", false, t).on_press(|s: &mut State| s.open_health()))
        .child(nav("nav-emergency", "Emergency access", false, t).on_press(|s: &mut State| s.open_emergency()))
        .child(nav("nav-travel", "Travel mode", false, t).on_press(|s: &mut State| s.open_travel()))
        .child(spacer())
        .child(match &s.note {
            Some(words) => label("side-note", words, type_::STATUS, t.text_secondary),
            None => el().h(0.0),
        })
        .child(if open.online {
            el().h(0.0)
        } else {
            outline("sync-now", "Sync now", t).on_press(|s: &mut State| s.resync())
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
            row().h(44.0).px(14.0).child(label(
                "list-title",
                &format!("{} items", visible.len()),
                type_::TITLE,
                t.text,
            )),
        )
        .child(
            col().grow(1.0).scroll(rune::ScrollSpec { stick_bottom: false }).children(visible.iter().map(|&i| {
                let item = &open.items[i].1;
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
                            .justify_center()
                            .child(label(&format!("row-{i}-title"), &item.title, type_::ITEM_TITLE, t.text))
                            .child(label(&format!("row-{i}-sub"), &subtitle(item), type_::BODY, t.text_secondary)),
                    )
                    .on_press(move |s: &mut State| s.pick(i))
            })),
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
    row().w_full().h_full().child(sidebar).child(col().grow(1.0).h_full().child(top).child(row().w_full().grow(1.0).child(list).child(pane)))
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
    col().grow(1.0).h_full().fill(t.surface).px(24.0).py(20.0).gap(12.0)
}
