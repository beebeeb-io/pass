//! Beebeeb Pass per-user installer. `plan` and `swap` are tested on Linux; `apply` runs it under cfg(windows).

pub mod plan;
pub mod swap;

#[cfg(windows)]
pub mod apply;

include!(concat!(env!("OUT_DIR"), "/payload.rs"));
