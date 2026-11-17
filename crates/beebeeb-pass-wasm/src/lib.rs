//! WebAssembly bindings for Beebeeb Pass.
//!
//! Keys live inside the [`PassSession`] handle and never cross to JS except as sealed bytes.
//! Network access goes through a JS-supplied fetch driver (see [`driver`]).

#![cfg(target_arch = "wasm32")]

pub mod driver;
pub mod session;

pub use session::PassSession;
