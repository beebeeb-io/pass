#![allow(unused_variables, clippy::too_many_arguments)]
//! Offline snapshot: ciphertext only (vault list with wrapped keys + item envelopes), so the password
//! unlock can show items read-only without the network.
use crate::api::PassTransport;
use crate::cache::PassCache;
use crate::error::PassError;
use crate::sync::SyncClient;

/// Serialises the cache's ciphertext (no plaintext, no keys).
pub fn snapshot_export<T: PassTransport, C: PassCache>(client: &SyncClient<T, C>) -> Result<Vec<u8>, PassError> {
    todo!("pass-web-51")
}

/// Loads a snapshot into the cache (read-only until the next sync).
pub fn snapshot_load<T: PassTransport, C: PassCache>(client: &mut SyncClient<T, C>, bytes: &[u8]) -> Result<(), PassError> {
    todo!("pass-web-51")
}

/// Unix ms of the last successful sync recorded in the snapshot; 0 = never.
pub fn last_synced<T: PassTransport, C: PassCache>(client: &SyncClient<T, C>) -> u64 {
    todo!("pass-web-51")
}
