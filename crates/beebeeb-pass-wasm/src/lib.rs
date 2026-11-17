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

pub use session::PassSession;
