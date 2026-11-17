//! Fetch driver: async JSON-over-HTTP through a JS callback.
//!
//! The callback is `(method: string, path: string, body: string | undefined) =>
//! Promise<{status: number, body: string}>`. It adds the session auth and base URL, so this crate never
//! sees credentials. Pass `fetchDriver` built from the web client's authenticated `fetch`.

use beebeeb_pass::TransportError;
use beebeeb_pass::api::ConflictBody;
use js_sys::{Function, Reflect};
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

pub struct FetchDriver(Function);

impl FetchDriver {
    pub fn new(f: Function) -> Self {
        Self(f)
    }

    /// Returns `(status, body)`.
    async fn raw(&self, method: &str, path: &str, body: Option<String>) -> Result<(u16, String), TransportError> {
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

    pub async fn call<B: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<&B>,
    ) -> Result<R, TransportError> {
        let body = body
            .map(|b| serde_json::to_string(b).map_err(|e| TransportError::Network(e.to_string())))
            .transpose()?;
        let (status, text) = self.raw(method, path, body).await?;
        parse(status, &text)
    }
}

pub fn parse<R: DeserializeOwned>(status: u16, text: &str) -> Result<R, TransportError> {
    if (200..300).contains(&status) {
        return serde_json::from_str(text)
            .map_err(|e| TransportError::Network(format!("bad response: {e}")));
    }
    if status == 409
        && let Ok(c) = serde_json::from_str::<ConflictBody>(text)
    {
        return Err(TransportError::Conflict { current_revision: c.current_revision });
    }
    Err(TransportError::Http { status, body: text.to_string() })
}
