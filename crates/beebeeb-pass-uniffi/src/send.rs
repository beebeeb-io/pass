//! Send links. Mirrors wasm `send.rs`: session methods plus the session-less `send_open`.

use std::sync::Arc;

use beebeeb_pass::send as core;

use crate::driver::{HttpFetch, NativeDriver};
use crate::session::{PassSession, json, uuid};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// JSON `{id, url}`; the key is only in the URL fragment. The key entry is refused (`key_entry_protected`).
    pub fn send_create(
        &self,
        vault_id: String,
        item_id: String,
        expires_secs: u64,
        max_views: Option<u32>,
        password: Option<String>,
    ) -> R<String> {
        let mut g = self.ga()?;
        let g = &mut *g;
        let created = block_on(core::send_create(
            &g.auth,
            &mut g.client,
            &uuid(&vault_id)?,
            &uuid(&item_id)?,
            expires_secs,
            max_views,
            password.as_deref(),
        ))
        .map_err(crate::key_entry::ffi_err)?;
        json(&created)
    }

    pub fn send_list(&self) -> R<String> {
        json(&block_on(core::send_list(&self.ga()?.auth))?)
    }

    pub fn send_revoke(&self, id: String) -> R<()> {
        Ok(block_on(core::send_revoke(&self.ga()?.auth, &id))?)
    }
}

/// Opens a Send as the recipient (the host gets `token: None`). `key_b64url` is the URL fragment.
/// Returns the item JSON.
#[uniffi::export]
pub fn send_open(
    fetch: Arc<dyn HttpFetch>,
    id: String,
    key_b64url: String,
    password: Option<String>,
) -> R<String> {
    let driver = NativeDriver::new(fetch);
    json(&block_on(core::send_open(
        &driver,
        &id,
        &key_b64url,
        password.as_deref(),
    ))?)
}
