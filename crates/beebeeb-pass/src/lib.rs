//! Beebeeb Pass core: vault and item model, envelope encryption, vault-key wrap and the sync client.
//!
//! Plaintext and keys exist only here; the server sees envelopes. The vault root is
//! `derive_product_key(master, Product::Pass)` from `beebeeb-core`.

pub mod api;
pub mod auth;
pub mod cache;
pub mod envelope;
pub mod error;
pub mod generator;
pub mod http;
pub mod merge;
pub mod model;
pub mod sync;
pub mod totp;

pub use error::{PassError, TransportError};
