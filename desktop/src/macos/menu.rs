//! macOS menu bar (PM-m1) and right-click menus (PM-m2) through Rune's native menu backends.
//! Only wiring: every action calls a `State` method that already exists; nothing here touches keys or crypto.
//! Loaded from `app/mod.rs` with `#[path]`, so Windows builds never see it.

use super::*;
use rune::{MenuItem, PointerPress, PopupItem, PopupMenu};

const ITEM: &str = "Item";

fn key(s: &str) -> rune::Shortcut {
    s.parse().expect("static shortcut")
}

fn new_of(s: &mut State, t: ItemType) {
    if s.screen == Screen::Vault {
        s.filter = Some(t);
        s.new_item();
    }
}

fn copy(s: &mut State, tx: &mut Tx, what: quick::QuickCopy) {
    if s.screen != Screen::Vault {
        return;
    }
    if let Some(v) = s.selected.and_then(|i| s.quick_value(i, what)) {
        copy_secret(tx, v);
    }
}

/// The first URL of the selected item, opened in the default browser. Only http(s) is opened.
fn open_site(s: &mut State) {
    let url = s.selected.and_then(|i| s.open.as_ref()?.items.get(i)).and_then(|(_, it)| it.urls.first().cloned());
    if let Some(u) = url.filter(|u| u.starts_with("https://") || u.starts_with("http://")) {
        let _ = std::process::Command::new("/usr/bin/open").arg(u).spawn();
    }
}

fn menu_items() -> Vec<MenuItem<State>> {
    let m = |t: &str, f: fn(&mut State, &mut Tx), id: &str, k: &str| {
        MenuItem::new(t, f).id(id).menu(ITEM).key_equivalent(key(k))
    };
    vec![
        m("New Login", |s, _| new_of(s, ItemType::Login), "new-login", "cmd+n"),
        m("New Secure Note", |s, _| new_of(s, ItemType::Note), "new-note", "cmd+shift+n"),
        m("New Server", |s, _| new_of(s, ItemType::Ssh), "new-server", "cmd+alt+n"),
        MenuItem::separator().menu(ITEM),
        m("Edit", |s, _| s.edit_item(), "edit", "cmd+e"),
        m("Copy Username", |s, tx| copy(s, tx, quick::QuickCopy::User), "copy-user", "cmd+u"),
        m("Copy Password", |s, tx| copy(s, tx, quick::QuickCopy::Password), "copy-pass", "cmd+shift+c"),
        m("Copy One-Time Code", |s, tx| copy(s, tx, quick::QuickCopy::Totp), "copy-otp", "cmd+alt+c"),
        m("Open Website", |s, _| open_site(s), "open-site", "cmd+shift+o"),
        MenuItem::separator().menu(ITEM),
        m("Share\u{2026}", |s, _| s.open_share(), "share", "cmd+shift+s"),
        m("Delete", |s, _| s.delete_item(), "delete", "cmd+backspace"),
    ]
}

/// Adds the Item menu and the standard File/Edit/Window items to the app.
pub fn install(app: App<State>) -> App<State> {
    menu_items().into_iter().fold(app.standard_menus(), |a, i| a.menu_item(i))
}

/// Called from the row's `on_secondary_press` in `ui/list.rs` (not wired here: that file is not owned by this task).
#[allow(dead_code)]
/// The right-click menu of row `index` (PM-m2), opened at the pointer.
pub fn row_menu(s: &mut State, tx: &mut Tx, index: usize, at: &PointerPress) {
    let Some(item) = s.open.as_ref().and_then(|o| o.items.get(index)).map(|(_, i)| i.clone()) else { return };
    s.pick(index);
    let has = |t| quick::quick_actions(&item).iter().any(|a| a.0 == t);
    let pi = |id: &str, t: &str, k: &str, on: bool| PopupItem::new(id, t).key_equivalent(key(k)).enabled(on);
    let menu = PopupMenu::new()
        .item(pi("open", "Open", "enter", true))
        .item(pi("user", "Copy Username", "cmd+u", has(quick::QuickCopy::User)))
        .item(pi("pass", "Copy Password", "cmd+shift+c", has(quick::QuickCopy::Password)))
        .item(pi("otp", "Copy One-Time Code", "cmd+alt+c", has(quick::QuickCopy::Totp)))
        .item(pi("site", "Open Website", "cmd+shift+o", !item.urls.is_empty()))
        .separator()
        .item(pi("share", "Share\u{2026}", "cmd+shift+s", true))
        .item(pi("edit", "Edit", "cmd+e", true))
        .separator()
        .item(pi("delete", "Delete", "cmd+backspace", true));
    tx.popup_menu(menu, *at, |s: &mut State, picked, tx| match picked {
        Some("user") => copy(s, tx, quick::QuickCopy::User),
        Some("pass") => copy(s, tx, quick::QuickCopy::Password),
        Some("otp") => copy(s, tx, quick::QuickCopy::Totp),
        Some("site") => open_site(s),
        Some("share") => s.open_share(),
        Some("edit") => s.edit_item(),
        Some("delete") => s.delete_item(),
        _ => {}
    });
}
