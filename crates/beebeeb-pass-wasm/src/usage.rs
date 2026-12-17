//! Synced last use of an item (the sealed usage blob). Mirrors the core `usage` module.

use wasm_bindgen::prelude::*;

use crate::session::{PassSession, pe, to_js, uuid};

#[wasm_bindgen]
impl PassSession {
    /// Records that `key` (page host, the item's first URL host, or `app`) was used for the item at `at_ms`.
    /// Sealed with the vault key, outside item history; the newest time per key wins across devices.
    #[wasm_bindgen(js_name = recordUse)]
    pub async fn record_use(
        &mut self,
        vault_id: &str,
        item_id: &str,
        key: &str,
        at_ms: f64,
    ) -> Result<(), JsError> {
        self.client
            .record_use(&uuid(vault_id)?, item_id, key, at_ms as i64)
            .await
            .map_err(pe)
    }

    /// `{itemId: {key: lastUsedMs}}`, merged with what the server holds.
    #[wasm_bindgen(js_name = lastUsed)]
    pub async fn last_used(&mut self, vault_id: &str) -> Result<JsValue, JsError> {
        let m = self.client.last_used(&uuid(vault_id)?).await.map_err(pe)?;
        to_js(&m)
    }
}
