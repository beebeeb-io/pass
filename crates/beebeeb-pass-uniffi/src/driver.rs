//! The host's HTTP: a foreign callback wrapped as the shared [`HttpDriver`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use beebeeb_pass::TransportError;
use beebeeb_pass::http::HttpDriver;
use zeroize::Zeroizing;

#[derive(uniffi::Record)]
pub struct HttpReply {
    pub status: u16,
    pub body: String,
}

#[derive(uniffi::Record)]
pub struct HttpBytesReply {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FetchError {
    #[error("network: {message}")]
    Network { message: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for FetchError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Network { message: e.reason }
    }
}

/// Implemented by the host (URLSession, OkHttp). It adds the API base URL; `path` starts with `/v1/`.
/// `token` is the session token after `sign_in` (None before it, and for hosts that add auth themselves).
/// Blocking: return when the response is in. Non-2xx statuses are replies, not errors.
#[uniffi::export(with_foreign)]
pub trait HttpFetch: Send + Sync {
    fn request(
        &self,
        method: String,
        path: String,
        body: Option<String>,
        token: Option<String>,
    ) -> Result<HttpReply, FetchError>;

    /// Authenticated JSON request with extra headers (`X-Confirm-Token` on gated calls: delete account).
    /// The host must send every header or fail; dropping one would send a gated call ungated.
    fn request_with_headers(
        &self,
        method: String,
        path: String,
        body: Option<String>,
        token: Option<String>,
        headers: std::collections::HashMap<String, String>,
    ) -> Result<HttpReply, FetchError>;

    /// Authenticated binary request (attachment chunks): raw body sent with `content_type` (default
    /// `application/octet-stream`), raw reply.
    fn request_bytes(
        &self,
        method: String,
        path: String,
        body: Option<Vec<u8>>,
        content_type: Option<String>,
        token: Option<String>,
    ) -> Result<HttpBytesReply, FetchError>;
}

/// Cheap to clone: clones share the callback and the token, like the wasm driver.
#[derive(Clone)]
pub(crate) struct NativeDriver {
    fetch: Arc<dyn HttpFetch>,
    token: Arc<Mutex<Option<Zeroizing<String>>>>,
    /// Set by a lock: a call made with this driver goes nowhere (except a delete).
    over: Option<Arc<AtomicBool>>,
}

impl NativeDriver {
    pub(crate) fn new(fetch: Arc<dyn HttpFetch>) -> Self {
        Self {
            fetch,
            token: Arc::new(Mutex::new(None)),
            over: None,
        }
    }

    /// A driver of its own with the token as it is now: for the last call of a sign-in that is forgotten here already.
    pub(crate) fn apart(&self) -> Self {
        let token = self.token.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Self {
            fetch: self.fetch.clone(),
            token: Arc::new(Mutex::new(token)),
            over: None,
        }
    }

    /// A driver sharing fetch and token that stops sending once `over` is set (but a delete still goes out).
    pub(crate) fn until(&self, over: Arc<AtomicBool>) -> Self {
        Self {
            fetch: self.fetch.clone(),
            token: self.token.clone(),
            over: Some(over),
        }
    }

    fn stopped(&self, method: &str) -> bool {
        self.over.as_ref().is_some_and(|o| o.load(Ordering::SeqCst)) && method != "DELETE"
    }
}

impl HttpDriver for NativeDriver {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        if self.stopped(method) {
            return Err(TransportError::Network("locked".into()));
        }
        let token = self
            .token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|t| t.to_string());
        let r = self
            .fetch
            .request(method.into(), path.into(), body, token)
            .map_err(|FetchError::Network { message }| TransportError::Network(message))?;
        Ok((r.status, r.body))
    }

    async fn request_with_headers(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String), TransportError> {
        if self.stopped(method) {
            return Err(TransportError::Network("locked".into()));
        }
        if headers.is_empty() {
            return self.request(method, path, body).await;
        }
        let token = self
            .token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|t| t.to_string());
        let h = headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let r = self
            .fetch
            .request_with_headers(method.into(), path.into(), body, token, h)
            .map_err(|FetchError::Network { message }| TransportError::Network(message))?;
        Ok((r.status, r.body))
    }

    async fn request_bytes(
        &self,
        method: &str,
        path: &str,
        body: Option<Vec<u8>>,
        content_type: Option<&str>,
    ) -> Result<(u16, Vec<u8>), TransportError> {
        if self.stopped(method) {
            return Err(TransportError::Network("locked".into()));
        }
        let token = self
            .token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|t| t.to_string());
        let r = self
            .fetch
            .request_bytes(
                method.into(),
                path.into(),
                body,
                content_type.map(String::from),
                token,
            )
            .map_err(|FetchError::Network { message }| TransportError::Network(message))?;
        Ok((r.status, r.body))
    }

    /// Unauthenticated call (PIN unlock): the host gets `token: None`.
    async fn request_public(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let r = self
            .fetch
            .request(method.into(), path.into(), body, None)
            .map_err(|FetchError::Network { message }| TransportError::Network(message))?;
        Ok((r.status, r.body))
    }

    fn set_session_token(&self, token: Option<&str>) {
        *self.token.lock().unwrap_or_else(|e| e.into_inner()) =
            token.map(|t| Zeroizing::new(t.to_string()));
    }
}
