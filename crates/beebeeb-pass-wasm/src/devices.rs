//! Sessions, devices, activity (task 40).

use beebeeb_pass::TransportError;
use beebeeb_pass::devices as core;
use beebeeb_pass::http::HttpDriver;
use js_sys::Function;
use wasm_bindgen::prelude::*;

use crate::driver::FetchDriver;
use crate::session::{PassSession, pe, to_js};

#[wasm_bindgen]
impl PassSession {
    /// `[{id, device_name, client, created_at, last_seen_at, current}]` (times in ms).
    #[wasm_bindgen(js_name = sessions)]
    pub async fn sessions(&self) -> Result<JsValue, JsError> {
        to_js(&core::sessions(&self.auth).await.map_err(pe)?)
    }

    #[wasm_bindgen(js_name = revokeSession)]
    pub async fn revoke_session(&self, id: &str) -> Result<(), JsError> {
        core::revoke_session(&self.auth, id).await.map_err(pe)
    }

    #[wasm_bindgen(js_name = revokeOthers)]
    pub async fn revoke_others(&self) -> Result<(), JsError> {
        core::revoke_others(&self.auth).await.map_err(pe)
    }

    /// Every session including this one (`logout-all`); the host then signs out locally.
    #[wasm_bindgen(js_name = revokeAll)]
    pub async fn revoke_all(&self) -> Result<(), JsError> {
        core::revoke_all(&self.auth).await.map_err(pe)
    }

    #[wasm_bindgen(js_name = devices)]
    pub async fn devices(&self) -> Result<JsValue, JsError> {
        to_js(&core::devices(&self.auth).await.map_err(pe)?)
    }

    /// `{entries: [{id, kind, at, device_name, ip_region}], next}`.
    #[wasm_bindgen(js_name = activity)]
    pub async fn activity(&self, cursor: Option<String>) -> Result<JsValue, JsError> {
        to_js(
            &core::activity(&self.auth, cursor.as_deref())
                .await
                .map_err(pe)?,
        )
    }

    /// Registers this browser; returns the 32-byte revoke secret (store it in KV `revoke`).
    #[wasm_bindgen(js_name = registerDevice)]
    pub async fn register_device(&self, device_id: &str) -> Result<Vec<u8>, JsError> {
        core::register_device(&self.auth, device_id)
            .await
            .map_err(pe)
    }
}

/// `FetchDriver` keeps `request_public` as an inherent method; this routes the trait call to it.
struct Public(FetchDriver);

impl HttpDriver for Public {
    async fn request(
        &self,
        m: &str,
        p: &str,
        b: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.0.request_public(m, p, b).await
    }
    async fn request_public(
        &self,
        m: &str,
        p: &str,
        b: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.0.request_public(m, p, b).await
    }
}

#[wasm_bindgen(js_name = revokeWithSecret)]
pub async fn revoke_with_secret(
    fetch: Function,
    device_id: &str,
    secret: &[u8],
) -> Result<(), JsError> {
    core::revoke_with_secret(&Public(FetchDriver::new(fetch)), device_id, secret)
        .await
        .map_err(pe)
}
