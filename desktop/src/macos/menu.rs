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

/// The menu the status item mirrors. Its items run on `State` through Rune's menu sink; the status item
/// only forwards a click to the item of the same title (see `status`).
const VAULT: &str = "Vault";
const OPEN: &str = "Open Beebeeb Pass";
const QUICK: &str = "Quick Access";
const LOCK: &str = "Lock Beebeeb Pass";

fn open_window() {
    APP.with(|a| {
        if let Some(h) = a.borrow().as_ref() {
            h.open();
        }
    });
}

fn vault_items() -> Vec<MenuItem<State>> {
    let m = |t: &str, f: fn(&mut State, &mut Tx), id: &str| MenuItem::new(t, f).id(id).menu(VAULT);
    vec![
        m(OPEN, |_, _| open_window(), "vault-open"),
        m(QUICK, |s, tx| on_global_shortcut(s, tx), "vault-quick"),
        m(LOCK, |s, _| s.lock(), "vault-lock"),
    ]
}

/// Adds the Item and Vault menus and the standard File/Edit/Window items to the app, and the menu bar
/// status item (Open, Quick Access, Lock, Quit) that mirrors the Vault menu.
pub fn install(app: App<State>) -> App<State> {
    status::create_when_running();
    let app = menu_items().into_iter().chain(vault_items()).fold(app.standard_menus(), |a, i| a.menu_item(i));
    app
}

/// The menu bar status item, made with the runtime (no extra objc2 feature flags needed).
///
/// Why it never showed: nothing created one (Rune has no macOS tray). It must be created on the main thread
/// once the run loop runs (so it is queued with libdispatch, not made before `App::run`), and it must be kept
/// alive: AppKit does not retain a status item for us, so dropping it removes the icon at once. Hence the
/// thread-local `KEEP`. The icon is a template SF Symbol so it follows the light/dark menu bar.
mod status {
    use super::{LOCK, OPEN, QUICK, VAULT};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, NSObject};
    use objc2::{define_class, msg_send, sel, MainThreadOnly};
    use objc2_foundation::{MainThreadMarker, NSString};
    use std::cell::RefCell;
    use std::ffi::c_void;

    thread_local! {
        static KEEP: RefCell<Vec<Retained<AnyObject>>> = const { RefCell::new(Vec::new()) };
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "BBPassStatusTarget"]
        struct Target;

        impl Target {
            /// Forwards to the Vault menu item whose title is the clicked item's title.
            #[unsafe(method(statusPick:))]
            fn pick(&self, sender: &AnyObject) {
                let title: Retained<NSString> = unsafe { msg_send![sender, title] };
                let Some(mtm) = MainThreadMarker::new() else { return };
                unsafe {
                    let app: Retained<AnyObject> = msg_send![AnyClass::get(c"NSApplication").unwrap(), sharedApplication];
                    if title.to_string() == "Quit Beebeeb Pass" {
                        let _: () = msg_send![&*app, terminate: std::ptr::null::<AnyObject>()];
                        return;
                    }
                    let _ = mtm;
                    let main: Option<Retained<AnyObject>> = msg_send![&*app, mainMenu];
                    let Some(main) = main else { return };
                    let n: isize = msg_send![&*main, numberOfItems];
                    for i in 0..n {
                        let top: Retained<AnyObject> = msg_send![&*main, itemAtIndex: i];
                        let sub: Option<Retained<AnyObject>> = msg_send![&*top, submenu];
                        let Some(sub) = sub else { continue };
                        let st: Retained<NSString> = msg_send![&*sub, title];
                        if st.to_string() != VAULT {
                            continue;
                        }
                        let idx: isize = msg_send![&*sub, indexOfItemWithTitle: &*title];
                        if idx >= 0 {
                            let _: () = msg_send![&*sub, performActionForItemAtIndex: idx];
                        }
                    }
                }
            }
        }
    );

    unsafe extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(queue: *const c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    }

    extern "C" fn make(_: *mut c_void) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        if KEEP.with(|k| !k.borrow().is_empty()) {
            return;
        }
        unsafe { build(mtm) };
    }

    /// Queue the creation onto the main queue: it runs as soon as the run loop does.
    pub fn create_when_running() {
        // SAFETY: the main queue is a process-lifetime global; `make` takes no context.
        unsafe { dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), make) };
    }

    unsafe fn build(mtm: MainThreadMarker) {
        let cls = |n: &std::ffi::CStr| AnyClass::get(n);
        let (Some(bar), Some(menu_c), Some(item_c), Some(img_c)) =
            (cls(c"NSStatusBar"), cls(c"NSMenu"), cls(c"NSMenuItem"), cls(c"NSImage"))
        else {
            return;
        };
        let target: Retained<Target> = unsafe { msg_send![mtm.alloc::<Target>(), init] };
        let system: Retained<AnyObject> = unsafe { msg_send![bar, systemStatusBar] };
        // NSVariableStatusItemLength = -1.
        let status: Retained<AnyObject> = unsafe { msg_send![&*system, statusItemWithLength: -1.0f64] };
        let menu: Retained<AnyObject> = unsafe { msg_send![menu_c, new] };
        let add = |title: &str| {
            let t = NSString::from_str(title);
            let it: Retained<AnyObject> = unsafe {
                msg_send![msg_send![item_c, alloc], initWithTitle: &*t, action: sel!(statusPick:), keyEquivalent: &*NSString::from_str("")]
            };
            unsafe {
                let _: () = msg_send![&*it, setTarget: &*target];
                let _: () = msg_send![&*menu, addItem: &*it];
            }
        };
        add(OPEN);
        add(QUICK);
        add(LOCK);
        unsafe {
            let sep: Retained<AnyObject> = msg_send![item_c, separatorItem];
            let _: () = msg_send![&*menu, addItem: &*sep];
        }
        add("Quit Beebeeb Pass");
        let button: Option<Retained<AnyObject>> = unsafe { msg_send![&*status, button] };
        if let Some(b) = button {
            let sym = NSString::from_str("lock.shield.fill");
            let desc = NSString::from_str("Beebeeb Pass");
            let img: Option<Retained<AnyObject>> =
                unsafe { msg_send![img_c, imageWithSystemSymbolName: &*sym, accessibilityDescription: &*desc] };
            unsafe {
                match img {
                    Some(i) => {
                        let _: () = msg_send![&*i, setTemplate: true];
                        let _: () = msg_send![&*b, setImage: &*i];
                    }
                    None => {
                        let _: () = msg_send![&*b, setTitle: &*NSString::from_str("Pass")];
                    }
                }
                let _: () = msg_send![&*b, setToolTip: &*desc];
            }
        }
        // A menu on the item opens on left and right click alike.
        unsafe { let _: () = msg_send![&*status, setMenu: &*menu]; };
        KEEP.with(|k| {
            let mut k = k.borrow_mut();
            k.push(status);
            k.push(menu);
            k.push(Retained::into_super(Retained::into_super(target)).into());
        });
    }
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
