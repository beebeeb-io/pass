//! Beebeeb Pass core: vault and item model, envelope encryption, vault-key wrap and the sync client.
//!
//! Plaintext and keys exist only here; the server sees envelopes. The vault root is
//! `derive_product_key(master, Product::Pass)` from `beebeeb-core`.

pub mod access;
pub mod account;
pub mod api;
pub mod attach;
pub mod auth;
pub mod backup;
pub mod billing;
pub mod cache;
mod core_http;
pub mod devices;
pub mod downgrade;
pub mod duplicates;
pub mod emergency;
pub mod emergency_codes;
pub mod entry_guard;
pub mod entry_move;
pub mod entry_seal;
pub mod envelope;
pub mod error;
pub mod export;
pub mod generator;
pub mod health;
pub mod history;
pub mod http;
pub mod link;
pub mod live;
pub mod local;
pub mod lock;
pub mod merge;
pub mod model;
pub mod pair;
pub mod pair_ext;
pub mod passkey;
pub mod passkey_provider;
pub mod password_copy;
#[cfg(not(target_arch = "wasm32"))]
pub mod patient;
pub mod peers;
pub mod persist;
pub mod pin;
pub mod products;
pub mod resume;
pub mod send;
pub mod share;
pub mod snapshot;
pub mod ssh;
pub mod store;
pub mod sync;
pub mod totp;
pub mod transport;
pub mod trash;
pub mod travel;
pub mod twin;
pub mod upgrade;
mod upgrade_entry;
pub mod usage;
pub mod vault_delete;

pub use error::{PassError, TransportError};
