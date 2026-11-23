//! Fetch driver: the wasm [`HttpDriver`], async JSON-over-HTTP through a JS callback.
//!
//! The callback is `(method: string, path: string, body: string | undefined, token: string | undefined)
//! => Promise<{status: number, body: string, bytes?: Uint8Array | ArrayBuffer}>`; binary calls add `contentType`
//! (5th) and extra request headers (6th, an object) go on gated calls. It adds the base URL and the session auth: `token` is the
//! session token after `signIn` (undefined before it and for hosts that pass `undefined` auth themselves). The REST mapping, 409 handling and the sync client are the shared ones in
//! `beebeeb-pass`; only the transport of bytes lives here.

use beebeeb_pass::TransportError;
use beebeeb_pass::http::HttpDriver;
use js_sys::{Function, Reflect};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use zeroize::Zeroizing;

/// Cheap to clone: clones share the callback and the session token, so the auth session and the sync
/// transport see the same sign-in.
#[derive(Clone)]
pub struct FetchDriver {
    f: Function,
    token: Rc<RefCell<Option<Zeroizing<String>>>>,
}

impl FetchDriver {
    pub fn new(f: Function) -> Self {
        Self {
            f,
            token: Rc::new(RefCell::new(None)),
        }
    }
}

impl FetchDriver {
    /// The session token the driver holds (set by a sign-in or a recovery), for the auth session to adopt.
    pub fn session_token(&self) -> Option<Zeroizing<String>> {
        self.token.borrow().clone()
    }

    /// Bytes request (attachment chunks): `body` goes out as a `Uint8Array`, the answer is read from the
    /// callback's `bytes` (`ArrayBuffer` from `arrayBuffer()` or `Uint8Array`). The callback sees the
    /// content type as a fifth argument, `"application/octet-stream"`. Authenticated like `request`.
    pub async fn request_bytes(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<(u16, Vec<u8>), TransportError> {
        let token = self.token.borrow().as_ref().map(|t| JsValue::from_str(t));
        self.call_bytes(method, path, body, token, None).await
    }

    /// Public call: never sends the session token (Send viewer, device revoke by secret).
    pub async fn request_public(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.call_text(method, path, body, None, &[]).await
    }

    async fn call_text(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        token: Option<JsValue>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String), TransportError> {
        let net = |e: JsValue| TransportError::Network(format!("{e:?}"));
        let body_js = body.map(JsValue::from).unwrap_or(JsValue::UNDEFINED);
        let token_js = token.unwrap_or(JsValue::UNDEFINED);
        let args = js_sys::Array::of4(&method.into(), &path.into(), &body_js, &token_js);
        if !headers.is_empty() {
            let h = js_sys::Object::new();
            for (k, v) in headers {
                Reflect::set(&h, &(*k).into(), &(*v).into()).map_err(net)?;
            }
            args.push(&JsValue::UNDEFINED);
            args.push(&h);
        }
        let resp = self.call(args).await?;
        let status = status_of(&resp)?;
        let text = Reflect::get(&resp, &"body".into())
            .map_err(net)?
            .as_string()
            .unwrap_or_default();
        Ok((status, text))
    }

    async fn call_bytes(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
        token: Option<JsValue>,
        content_type: Option<&str>,
    ) -> Result<(u16, Vec<u8>), TransportError> {
        let net = |e: JsValue| TransportError::Network(format!("{e:?}"));
        let body_js = match body {
            Some(b) => js_sys::Uint8Array::from(b).into(),
            None => JsValue::UNDEFINED,
        };
        let args = js_sys::Array::new();
        args.push(&method.into());
        args.push(&path.into());
        args.push(&body_js);
        args.push(&token.unwrap_or(JsValue::UNDEFINED));
        args.push(&content_type.unwrap_or("application/octet-stream").into());
        let resp = self.call(args).await?;
        let status = status_of(&resp)?;
        let raw = Reflect::get(&resp, &"bytes".into()).map_err(net)?;
        let bytes = if raw.is_undefined() || raw.is_null() {
            Vec::new()
        } else {
            js_sys::Uint8Array::new(&raw).to_vec()
        };
        Ok((status, bytes))
    }

    async fn call(&self, args: js_sys::Array) -> Result<JsValue, TransportError> {
        let net = |e: JsValue| TransportError::Network(format!("{e:?}"));
        let ret = self.f.apply(&JsValue::NULL, &args).map_err(net)?;
        let promise: js_sys::Promise = ret.dyn_into().map_err(net)?;
        JsFuture::from(promise).await.map_err(net)
    }
}

fn status_of(resp: &JsValue) -> Result<u16, TransportError> {
    Reflect::get(resp, &"status".into())
        .ok()
        .and_then(|v| v.as_f64())
        .map(|v| v as u16)
        .ok_or_else(|| TransportError::Network("driver returned no status".into()))
}

impl HttpDriver for FetchDriver {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let token = self.token.borrow().as_ref().map(|t| JsValue::from_str(t));
        self.call_text(method, path, body, token, &[]).await
    }

    async fn request_public(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        // The inherent method (no session token) wins over this trait method in path resolution.
        FetchDriver::request_public(self, method, path, body).await
    }

    async fn request_with_headers(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String), TransportError> {
        let token = self.token.borrow().as_ref().map(|t| JsValue::from_str(t));
        self.call_text(method, path, body, token, headers).await
    }

    async fn request_bytes(
        &self,
        method: &str,
        path: &str,
        body: Option<Vec<u8>>,
        content_type: Option<&str>,
    ) -> Result<(u16, Vec<u8>), TransportError> {
        let token = self.token.borrow().as_ref().map(|t| JsValue::from_str(t));
        self.call_bytes(method, path, body.as_deref(), token, content_type)
            .await
    }

    fn set_session_token(&self, token: Option<&str>) {
        *self.token.borrow_mut() = token.map(|t| Zeroizing::new(t.to_string()));
    }
}
