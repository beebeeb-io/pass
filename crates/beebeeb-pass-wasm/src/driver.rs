//! Fetch driver: the wasm [`HttpDriver`], async JSON-over-HTTP through a JS callback.
//!
//! The callback is `(method: string, path: string, body: string | undefined, token: string | undefined)
//! => Promise<{status: number, body: string}>`. It adds the base URL and the session auth: `token` is the
//! session token after `signIn` (undefined before it and for hosts that pass `undefined` auth themselves). The REST mapping, 409 handling and the sync client are the shared ones in
//! `beebeeb-pass`; only the transport of bytes lives here.

use beebeeb_pass::TransportError;
use beebeeb_pass::http::HttpDriver;
use js_sys::{Function, Reflect};
use std::cell::RefCell;
use std::rc::Rc;
use zeroize::Zeroizing;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// Cheap to clone: clones share the callback and the session token, so the auth session and the sync
/// transport see the same sign-in.
#[derive(Clone)]
pub struct FetchDriver {
    f: Function,
    token: Rc<RefCell<Option<Zeroizing<String>>>>,
}

impl FetchDriver {
    pub fn new(f: Function) -> Self {
        Self { f, token: Rc::new(RefCell::new(None)) }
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
        let token_js = match self.token.borrow().as_ref() {
            Some(t) => JsValue::from_str(t),
            None => JsValue::UNDEFINED,
        };
        let args = js_sys::Array::of4(&method.into(), &path.into(), &body_js, &token_js);
        let ret = self.f.apply(&JsValue::NULL, &args).map_err(net)?;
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

    fn set_session_token(&self, token: Option<&str>) {
        *self.token.borrow_mut() = token.map(|t| Zeroizing::new(t.to_string()));
    }
}
