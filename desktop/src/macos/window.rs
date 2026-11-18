//! macOS window chrome: the 40px title bar of the design, with "Beebeeb Pass" centred between the traffic
//! lights and the window edge. Rune draws under the traffic lights (full-size content), so every screen sat
//! under them; this band sits above whatever screen is showing and drags the window. Loaded from
//! `app/mod.rs` with `#[path]`, so Windows builds never see it.

use super::*;
use crate::tokens::{theme, type_};
use rune::{col, row, text, Cx, El};

/// Height of the title bar band, in points.
pub const TITLEBAR_H: f32 = 40.0;

/// The view with the title bar on top. Quick access (the small popover) gets the band too, so its title is
/// never under the lights.
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = theme(s.dark(cx.system_dark()));
    let bar = row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR_H)
        .window_drag()
        .center()
        .fill(t.bg)
        .child(text("Beebeeb Pass".to_string()).key("titlebar-title").font(type_::STATUS).color(t.text_secondary));
    col().w_full().h_full().child(bar).child(crate::ui::view(s, cx).grow(1.0))
}
