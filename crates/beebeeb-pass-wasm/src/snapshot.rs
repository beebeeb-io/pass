//! Offline snapshot (task 49): ciphertext only. Export after a sync; load after the password unlock when offline.

use wasm_bindgen::prelude::*;

use beebeeb_pass::snapshot;

use crate::session::{PassSession, now_ms, pe};

#[wasm_bindgen]
impl PassSession {
    /// The ciphertext-only offline copy. Call it right after a successful sync: it records "now" as the
    /// last-synced time.
    #[wasm_bindgen(js_name = snapshotExport)]
    pub fn snapshot_export(&mut self) -> Result<Vec<u8>, JsError> {
        self.client.set_last_synced(now_ms().max(0) as u64);
        snapshot::snapshot_export(&self.client).map_err(pe)
    }

    /// Loads a snapshot (needs the unlocked session: it unwraps the vault keys under `pass_root`).
    #[wasm_bindgen(js_name = snapshotLoad)]
    pub fn snapshot_load(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        let root = self.auth.pass_root().map_err(pe)?;
        snapshot::snapshot_load(&mut self.client, root, bytes).map_err(pe)?;
        // A copy that does not say which rows hold their own key: learn the keys again from the server.
        if !snapshot::snapshot_marked(bytes) {
            self.client.drop_item_keys();
        }
        Ok(())
    }

    /// Unix ms of the last sync recorded in the loaded snapshot; 0 = never.
    #[wasm_bindgen(js_name = lastSynced)]
    pub fn last_synced(&self) -> Result<f64, JsError> {
        Ok(snapshot::last_synced(&self.client) as f64)
    }
}
