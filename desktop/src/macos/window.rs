//! macOS window chrome: the 40px title bar of the design, with "Beebeeb Pass" centred between the traffic
//! lights and the window edge. Rune draws under the traffic lights (full-size content), so every screen sat
//! under them; this band sits above whatever screen is showing and drags the window. Loaded from
//! `app/mod.rs` with `#[path]`, so Windows builds never see it.

use super::*;
use crate::tokens::{theme, type_};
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

/// Make the app window a floating panel (`on`) or a normal window again: floating level, no traffic lights.
/// The 520x440 size itself goes through `Tx::resize_window`.
pub fn set_panel(on: bool) {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    let Some(c) = AnyClass::get(c"NSApplication") else {
        return;
    };
    let app: Option<&AnyObject> = unsafe { msg_send![c, sharedApplication] };
    let Some(app) = app else { return };
    let win: Option<&AnyObject> = unsafe { msg_send![app, keyWindow] };
    let win = match win {
        Some(w) => Some(w),
        None => unsafe { msg_send![app, mainWindow] },
    };
    let all: Option<&AnyObject> = unsafe { msg_send![app, windows] };
    let win = win.or_else(|| all.and_then(|a| unsafe { msg_send![a, firstObject] }));
    let Some(win) = win else { return };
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
