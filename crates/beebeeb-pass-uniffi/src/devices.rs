//! Sessions, devices, activity. Mirrors wasm `devices.rs`.

use std::sync::Arc;

use beebeeb_pass::devices as core;

use crate::driver::{HttpFetch, NativeDriver};
use crate::session::{PassSession, json};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// JSON `[{id, device_name, client, created_at, last_seen_at, current}]`.
    pub fn sessions(&self) -> R<String> {
        json(&block_on(core::sessions(&self.g().auth))?)
    }

    pub fn revoke_session(&self, id: String) -> R<()> {
        Ok(block_on(core::revoke_session(&self.g().auth, &id))?)
    }

    pub fn revoke_others(&self) -> R<()> {
        Ok(block_on(core::revoke_others(&self.g().auth))?)
    }

    /// Every session including this one; the host then signs out locally.
    pub fn revoke_all(&self) -> R<()> {
        Ok(block_on(core::revoke_all(&self.g().auth))?)
    }

    pub fn devices(&self) -> R<String> {
        json(&block_on(core::devices(&self.g().auth))?)
    }

    /// JSON `{entries: [...], next}`.
    pub fn activity(&self, cursor: Option<String>) -> R<String> {
        json(&block_on(core::activity(
            &self.g().auth,
            cursor.as_deref(),
        ))?)
    }

    /// Registers this device; returns the 32-byte revoke secret (store it in the keychain).
    pub fn register_device(&self, device_id: String) -> R<Vec<u8>> {
        Ok(block_on(core::register_device(&self.g().auth, &device_id))?)
    }
}

/// Revokes a device with its stored secret, no session (the host gets `token: None`).
#[uniffi::export]
pub fn revoke_with_secret(fetch: Arc<dyn HttpFetch>, device_id: String, secret: Vec<u8>) -> R<()> {
    Ok(block_on(core::revoke_with_secret(
        &NativeDriver::new(fetch),
        &device_id,
        &secret,
    ))?)
}
