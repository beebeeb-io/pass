//! Beebeeb Pass per-user installer. `plan` is pure (tested on Linux); `apply` runs it under cfg(windows).

pub mod plan;

#[cfg(windows)]
pub mod apply;

include!(concat!(env!("OUT_DIR"), "/payload.rs"));
