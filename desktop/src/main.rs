//! Beebeeb Pass for Windows: the native app on Drive's Rune stack (no web view, no Tauri).
//! Window, sign-in, unlock, vault list and item view over `beebeeb-pass` envelopes; no sync yet.

mod app;
mod hello;
mod store;
mod tokens;

fn main() {
    app::run();
}
