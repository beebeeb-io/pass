//! WebAssembly bindings for Beebeeb Pass.
//!
//! Keys live inside the [`PassSession`] handle and never cross to JS except as sealed bytes.
//! There is one sync implementation (`beebeeb_pass::sync::SyncClient`); this crate supplies the fetch
//! transport (see [`driver`]) and thin exports. Stateless helpers (totp, generator, import preview)
//! are in [`tools`].

#![cfg(target_arch = "wasm32")]

pub mod driver;
pub mod session;
pub mod tools;

pub mod access;
pub mod account;
pub mod attach;
pub mod devices;
pub mod emergency;
pub mod entry;
pub mod export;
pub mod health;
pub mod history;
pub mod items;
pub mod link;
pub mod live;
pub mod lock;
pub mod pair;
pub mod passkey;
pub mod passkey_provider;
pub mod pin;
pub mod products;
pub mod resume;
pub mod send;
pub mod share;
pub mod snapshot;
pub mod travel;
pub mod usage;
pub mod vaults;

pub use session::PassSession;
