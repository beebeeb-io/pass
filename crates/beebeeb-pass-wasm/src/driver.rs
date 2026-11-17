//! Fetch driver: the wasm [`HttpDriver`], async JSON-over-HTTP through a JS callback.
//!
//! The callback is `(method: string, path: string, body: string | undefined) =>
//! Promise<{status: number, body: string}>`. It adds the session auth and base URL, so this crate never
//! sees credentials. The REST mapping, 409 handling and the sync client are the shared ones in
//! `beebeeb-pass`; only the transport of bytes lives here.

use beebeeb_pass::TransportError;
use beebeeb_pass::http::HttpDriver;
use js_sys::{Function, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

pub struct FetchDriver(Function);

impl FetchDriver {
    pub fn new(f: Function) -> Self {
        Self(f)
    }
}

impl HttpDriver for FetchDriver {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let net = |e: JsValue| TransportError::Network(format!("{e:?}"));
        let body_js = body.map(JsValue::from).unwrap_or(JsValue::UNDEFINED);
        let ret = self
            .0
            .call3(&JsValue::NULL, &method.into(), &path.into(), &body_js)
            .map_err(net)?;
        let promise: js_sys::Promise = ret.dyn_into().map_err(net)?;
        let resp = JsFuture::from(promise).await.map_err(net)?;
        let status = Reflect::get(&resp, &"status".into())
            .map_err(net)?
            .as_f64()
            .ok_or_else(|| TransportError::Network("driver returned no status".into()))? as u16;
        let text = Reflect::get(&resp, &"body".into())
            .map_err(net)?
            .as_string()
            .unwrap_or_default();
        Ok((status, text))
    }
}
