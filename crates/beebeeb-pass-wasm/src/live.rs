//! Live socket helpers for the web clients: frame parsing, reconnect delay, socket URL and the cached pull.

use beebeeb_pass::cache::PassCache;
use beebeeb_pass::live::{self, LiveKind};
use beebeeb_pass::sync::RemoteItem;
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, pe, to_js, uuid};

/// `{vaultId, kind: "vault"|"usage", revision?, version?}`, or `null` for anything that is not a Pass frame.
#[wasm_bindgen(js_name = parseLiveEvent)]
pub fn parse_live_event(text: &str) -> Result<JsValue, JsError> {
    let Some(ev) = live::parse(text) else {
        return Ok(JsValue::NULL);
    };
    let v = match ev.kind {
        LiveKind::Vault { revision } => {
            serde_json::json!({"vaultId": ev.vault_id, "kind": "vault", "revision": revision})
        }
        LiveKind::Usage { version } => {
            serde_json::json!({"vaultId": ev.vault_id, "kind": "usage", "version": version})
        }
    };
    to_js(&v)
}

/// Reconnect delay in ms for attempt `attempt` (0 first): 1 s doubling to 30 s, +-20 % jitter.
#[wasm_bindgen(js_name = liveBackoffMs)]
pub fn live_backoff_ms(attempt: u32) -> f64 {
    live::backoff_ms(attempt) as f64
}

/// Socket URL for an API base; the caller adds the token.
#[wasm_bindgen(js_name = liveUrl)]
pub fn live_url(api_base: &str) -> String {
    live::ws_url(api_base)
}

#[wasm_bindgen]
impl PassSession {
    /// Cached incremental pull: `SyncClient::pull` from the session cache's revision, answered as
    /// `{revision, items: [{id, revision, deleted, item?}]}` like `pullItems` (changed ids opened, tombstones `deleted`).
    /// Unlike `pullItems` it takes `&mut self` (it writes the cache), so wasm-bindgen's borrow guard rejects it while an
    /// upload (`&self`) is in flight, and an upload started during it is rejected the same way; the caller serialises
    /// both and retries on the next event. A tombstone row carries the pull's revision, not its own.
    #[wasm_bindgen(js_name = pullChanged)]
    pub async fn pull_changed(&mut self, vault_id: &str) -> Result<JsValue, JsError> {
        let vid = uuid(vault_id)?;
        let r = self.client.pull(&vid).await.map_err(pe)?;
        let mut items = Vec::new();
        for id in &r.updated {
            if let Some(c) = self.client.cache().get_item(&vid, id).map_err(pe)? {
                items.push(RemoteItem {
                    id: *id,
                    revision: c.revision,
                    deleted: false,
                    item: Some(c.item),
                });
            }
        }
        for id in &r.deleted {
            items.push(RemoteItem {
                id: *id,
                revision: r.revision,
                deleted: true,
                item: None,
            });
        }
        let items = self.rows_to_js(&vid, &items)?;
        to_js(&serde_json::json!({"revision": r.revision, "items": items}))
    }
}
