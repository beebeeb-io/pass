//! macOS window chrome: the 40px title bar of the design, with "Beebeeb Pass" centred between the traffic
//! lights and the window edge. Rune draws under the traffic lights (full-size content), so every screen sat
//! under them; this band sits above whatever screen is showing and drags the window. Loaded from
//! `app/mod.rs` with `#[path]`, so Windows builds never see it.

use super::*;
use crate::tokens::{theme, type_};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSString;
use rune::{Cx, El, col, row, text};

/// Height of the title bar band, in points.
pub const TITLEBAR_H: f32 = 40.0;

/// The view with the title bar on top. Quick access (the small popover) gets the band too, so its title is
/// never under the lights.
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    if panel_wanted(s) {
        // The compact panel has no title bar band and no traffic lights.
        return crate::ui::view(s, cx);
    }
    let t = theme(s.dark(cx.system_dark()));
    let bar = row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR_H)
        .window_drag()
        .center()
        .fill(t.bg)
        .child(
            text("Beebeeb Pass".to_string())
                .key("titlebar-title")
                .font(type_::STATUS)
                .color(t.text_secondary),
        );
    col()
        .w_full()
        .h_full()
        .child(bar)
        .child(crate::ui::view(s, cx).grow(1.0))
}

/// Quick access wants the compact panel: open, or asked for while locked (the locked variant shows first).
pub fn panel_wanted(s: &State) -> bool {
    s.quick || (s.quick_pending && s.screen == Screen::Locked)
}

/// The app window: the key one, else the main one, else the first. None before there is one.
fn app_window() -> Option<&'static AnyObject> {
    let c = AnyClass::get(c"NSApplication")?;
    let app: Option<&AnyObject> = unsafe { msg_send![c, sharedApplication] };
    let app = app?;
    let win: Option<&AnyObject> = unsafe { msg_send![app, keyWindow] };
    let win = match win {
        Some(w) => Some(w),
        None => unsafe { msg_send![app, mainWindow] },
    };
    let all: Option<&AnyObject> = unsafe { msg_send![app, windows] };
    win.or_else(|| all.and_then(|a| unsafe { msg_send![a, firstObject] }))
}

/// The look of the window's frame: dark, light, or None to follow the system. False when there is no window yet.
pub fn set_appearance(dark: Option<bool>) -> bool {
    let Some(win) = app_window() else {
        return false;
    };
    let look: Option<Retained<AnyObject>> = dark.and_then(|dark| {
        let c = AnyClass::get(c"NSAppearance")?;
        let name = NSString::from_str(if dark {
            "NSAppearanceNameDarkAqua"
        } else {
            "NSAppearanceNameAqua"
        });
        unsafe { msg_send![c, appearanceNamed: &*name] }
    });
    let _: () = unsafe { msg_send![win, setAppearance: look.as_deref()] };
    true
}

/// The smallest size the person can give the window: the panel's, or the app window's. False when there is no window yet.
pub fn set_floor(panel: bool) -> bool {
    let Some(win) = app_window() else {
        return false;
    };
    let (w, h) = if panel { (480.0, 400.0) } else { MIN_SIZE };
    let size = objc2_foundation::NSSize::new(w as f64, h as f64);
    let _: () = unsafe { msg_send![win, setContentMinSize: size] };
    true
}

/// Make the app window a floating panel (`on`) or a normal window again: floating level, no traffic lights.
/// The 520x440 size itself goes through `Tx::resize_window`.
pub fn set_panel(on: bool) {
    let Some(win) = app_window() else { return };
    // NSFloatingWindowLevel = 3, NSNormalWindowLevel = 0
    let level: isize = if on { 3 } else { 0 };
    let _: () = unsafe { msg_send![win, setLevel: level] };
    // NSWindowCloseButton 0, Miniaturize 1, Zoom 2
    for kind in 0isize..3 {
        let b: Option<&AnyObject> = unsafe { msg_send![win, standardWindowButton: kind] };
        if let Some(b) = b {
            let _: () = unsafe { msg_send![b, setHidden: on] };
        }
    }
}
