//! Send links (task 42): `sendCreate`, `sendList`, `sendRevoke` on the session; free `sendOpen` for the
//! recipient (no session: the fetch callback is called without a token).

use beebeeb_pass::TransportError;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::send as core_send;
use js_sys::Function;
use wasm_bindgen::prelude::*;

use crate::driver::FetchDriver;
use crate::entry::item_json;
use crate::session::{PassSession, pe, to_js, uuid};

/// `FetchDriver`'s trait impl leaves `request_public` at its erroring default; route it to the inherent
/// token-less call so the generic crate code can use it.
struct Public(FetchDriver);

impl HttpDriver for Public {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.0.request_public(method, path, body).await
    }
    async fn request_public(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.0.request_public(method, path, body).await
    }
}

#[wasm_bindgen]
impl PassSession {
    /// Seals a snapshot of the item (no attachments) under a fresh link key. Returns `{id, url}`; the key is
    /// only in the URL fragment.
    #[wasm_bindgen(js_name = sendCreate)]
    pub async fn send_create(
        &mut self,
        vault_id: &str,
        item_id: &str,
        expires_secs: f64,
        max_views: Option<u32>,
        password: Option<String>,
    ) -> Result<JsValue, JsError> {
        let created = core_send::send_create(
            &self.auth,
            &mut self.client,
            &uuid(vault_id)?,
            &uuid(item_id)?,
            expires_secs as u64,
            max_views,
            password.as_deref(),
        )
        .await
        .map_err(pe)?;
        to_js(&created)
    }

    #[wasm_bindgen(js_name = sendList)]
    pub async fn send_list(&self) -> Result<JsValue, JsError> {
        to_js(&core_send::send_list(&self.auth).await.map_err(pe)?)
    }

    #[wasm_bindgen(js_name = sendRevoke)]
    pub async fn send_revoke(&self, id: &str) -> Result<(), JsError> {
        core_send::send_revoke(&self.auth, id).await.map_err(pe)
    }
}

/// Opens a Send as the recipient. `key_b64url` is the URL fragment. Rejects with `http 410: ...` when the
/// Send is used up or expired.
#[wasm_bindgen(js_name = sendOpen)]
pub async fn send_open(
    fetch: Function,
    id: &str,
    key_b64url: &str,
    password: Option<String>,
) -> Result<JsValue, JsError> {
    let item = core_send::send_open(
        &Public(FetchDriver::new(fetch)),
        id,
        key_b64url,
        password.as_deref(),
    )
    .await
    .map_err(pe)?;
    to_js(&item_json(&item)?)
}
