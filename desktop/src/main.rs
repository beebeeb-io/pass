//! Beebeeb Pass for Windows: the native app on Drive's Rune stack (no web view, no Tauri).
//! Sign-in and sync through the Beebeeb session API, unlock with the platform unlock (key bound to the credential) or
//! the password, an offline copy of the last synced vault, item create/edit/delete with one-time codes, generator,
//! import and a global quick-access panel over `beebeeb-pass` envelopes.

// No console window beside the app; a debug build keeps it for its output.
#![cfg_attr(
    all(windows, not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod access;
mod app;
mod browser;
mod camera;
#[cfg(debug_assertions)]
mod demo;
mod draft;
mod ext_links;
mod flow;
mod hello;
mod importer;
mod keybag;
mod live;
mod local;
mod net;
mod pins;
mod platform;
mod session;
mod store;
mod tokens;
mod ui;
mod usage;

#[cfg(windows)]
mod floor;

fn main() {
    // One Pass at a time: a second start brings the running window forward (Windows) and leaves at once.
    if !rune::single_instance("io.beebeeb.pass") {
        return;
    }
    // The title bar, taskbar and Alt+Tab show the Beebeeb "b" tile (PW frames), not the generic app icon.
    let _ = rune::set_app_icon(include_bytes!("../assets/pass-logo.png").as_slice());
    app::run();
}
