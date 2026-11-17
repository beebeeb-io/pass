//! Beebeeb Pass for Windows: the native app on Drive's Rune stack (no web view, no Tauri).
//! Window, sign-in, unlock, vault list, item create/edit/delete with one-time codes, generator, import and a
//! global quick-access panel over `beebeeb-pass` envelopes; local only, no sync yet.

mod app;
mod draft;
mod importer;
mod ui;
mod hello;
mod store;
mod tokens;

fn main() {
    app::run();
}
