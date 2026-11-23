//! The one REST mapping for [`PassTransport`], shared by every client.
//!
//! A platform only supplies an [`HttpDriver`]: one async request returning `(status, body)`. It adds the
//! base URL and session auth, so this crate never sees credentials. The wasm crate implements it over JS
//! `fetch`; the `native-http` feature provides [`native::UreqDriver`].

use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::api::{
    ConflictBody, CreateVault, ItemsResponse, PassTransport, PutItem, RevisionResponse,
    UpdateVault, VaultList,
};
use crate::error::TransportError;

#[allow(async_fn_in_trait)]
pub trait HttpDriver {
    /// `path` starts with `/v1/...`; `body` is a JSON document. Returns `(status, response body)`.
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError>;

    /// A binary request (attachment chunks, export files): `body` is raw bytes sent with `content_type`
    /// (default `application/octet-stream`), the answer is raw bytes. Authenticated like [`Self::request`].
    /// The default errors, so drivers that only speak JSON keep compiling.
    async fn request_bytes(
        &self,
        _method: &str,
        _path: &str,
        _body: Option<Vec<u8>>,
        _content_type: Option<&str>,
    ) -> Result<(u16, Vec<u8>), TransportError> {
        Err(TransportError::Network(
            "binary requests are not supported by this driver".into(),
        ))
    }

    /// An authenticated JSON request with extra headers (`X-Confirm-Token` on gated calls). The default
    /// delegates to [`Self::request`] when there are none and refuses otherwise: a gated call must never
    /// go out without its header.
    async fn request_with_headers(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String), TransportError> {
        if headers.is_empty() {
            return self.request(method, path, body).await;
        }
        Err(TransportError::Network(
            "extra request headers are not supported by this driver".into(),
        ))
    }

    /// An unauthenticated JSON request (Send open, device revoke with a secret, PIN unlock): the driver
    /// must not attach the session token. The default errors.
    async fn request_public(
        &self,
        _method: &str,
        _path: &str,
        _body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        Err(TransportError::Network(
            "unauthenticated requests are not supported by this driver".into(),
        ))
    }

    /// Called by [`crate::auth::AuthSession`] on sign-in (`Some`) and on sign-out (`None`). Drivers that
    /// attach the session themselves override this; the default ignores it (the host adds the auth).
    fn set_session_token(&self, _token: Option<&str>) {}
}

pub struct HttpTransport<D: HttpDriver>(pub D);

pub fn parse<R: DeserializeOwned>(status: u16, text: &str) -> Result<R, TransportError> {
    if (200..300).contains(&status) {
        return serde_json::from_str(text)
            .map_err(|e| TransportError::Network(format!("bad response: {e}")));
    }
    if status == 409
        && let Ok(c) = serde_json::from_str::<ConflictBody>(text)
    {
        return Err(TransportError::Conflict {
            current_revision: c.current_revision,
        });
    }
    Err(TransportError::Http {
        status,
        body: text.to_string(),
    })
}

impl<D: HttpDriver> HttpTransport<D> {
    async fn call<B: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<&B>,
    ) -> Result<R, TransportError> {
        let body = body
            .map(|b| serde_json::to_string(b).map_err(|e| TransportError::Network(e.to_string())))
            .transpose()?;
        let (status, text) = self.0.request(method, path, body).await?;
        parse(status, &text)
    }
}

impl<D: HttpDriver> PassTransport for HttpTransport<D> {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        self.call::<(), _>("GET", "/v1/pass/vaults", None).await
    }
    async fn create_vault(&self, body: &CreateVault) -> Result<u64, TransportError> {
        let r: RevisionResponse = self.call("POST", "/v1/pass/vaults", Some(body)).await?;
        Ok(r.revision)
    }
    async fn update_vault(
        &self,
        vault_id: &Uuid,
        body: &UpdateVault,
    ) -> Result<u64, TransportError> {
        let r: RevisionResponse = self
            .call("PUT", &format!("/v1/pass/vaults/{vault_id}"), Some(body))
            .await?;
        Ok(r.revision)
    }
    async fn list_items(
        &self,
        vault_id: &Uuid,
        since: u64,
    ) -> Result<ItemsResponse, TransportError> {
        self.call::<(), _>(
            "GET",
            &format!("/v1/pass/vaults/{vault_id}/items?since={since}"),
            None,
        )
        .await
    }
    async fn put_item(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        body: &PutItem,
    ) -> Result<u64, TransportError> {
        let r: RevisionResponse = self
            .call(
                "PUT",
                &format!("/v1/pass/vaults/{vault_id}/items/{item_id}"),
                Some(body),
            )
            .await?;
        Ok(r.revision)
    }
    async fn delete_item(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        base_revision: u64,
    ) -> Result<u64, TransportError> {
        let r: RevisionResponse = self
            .call::<(), _>(
                "DELETE",
                &format!(
                    "/v1/pass/vaults/{vault_id}/items/{item_id}?base_revision={base_revision}"
                ),
                None,
            )
            .await?;
        Ok(r.revision)
    }
    async fn item_history(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
    ) -> Result<crate::api::HistoryResponse, TransportError> {
        self.call::<(), _>(
            "GET",
            &format!("/v1/pass/vaults/{vault_id}/items/{item_id}/history"),
            None,
        )
        .await
    }
    async fn delete_vault(
        &self,
        vault_id: &Uuid,
        base_revision: u64,
    ) -> Result<(), TransportError> {
        let (status, text) = self
            .0
            .request(
                "DELETE",
                &format!("/v1/pass/vaults/{vault_id}?base_revision={base_revision}"),
                None,
            )
            .await?;
        parse::<serde_json::Value>(
            status,
            if text.trim().is_empty() {
                "null"
            } else {
                &text
            },
        )
        .map(|_| ())
    }
}

/// Blocking native driver (the future resolves immediately). Run it off the UI thread.
#[cfg(feature = "native-http")]
pub mod native {
    use super::*;

    pub struct UreqDriver {
        base_url: String,
        token: std::sync::Mutex<String>,
        agent: ureq::Agent,
    }

    impl UreqDriver {
        pub fn new(base_url: impl Into<String>, session_token: impl Into<String>) -> Self {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .http_status_as_error(false)
                .build()
                .into();
            Self {
                base_url: base_url.into(),
                token: std::sync::Mutex::new(session_token.into()),
                agent,
            }
        }
    }

    impl HttpDriver for UreqDriver {
        async fn request(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            self.request_with_headers(method, path, body, &[]).await
        }

        async fn request_with_headers(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
            headers: &[(&str, &str)],
        ) -> Result<(u16, String), TransportError> {
            let net = |e: ureq::Error| TransportError::Network(e.to_string());
            let url = format!("{}{path}", self.base_url.trim_end_matches('/'));
            let token = self.token.lock().map(|t| t.clone()).unwrap_or_default();
            // No token (before sign-in): the unauthenticated login legs carry no header.
            let auth = if token.is_empty() {
                String::new()
            } else {
                format!("Bearer {token}")
            };
            let mut resp = match (method, body) {
                ("GET", _) => {
                    let mut r = self.agent.get(&url).header("Authorization", &auth);
                    for (k, v) in headers {
                        r = r.header(*k, *v);
                    }
                    r.call()
                }
                ("DELETE", _) => {
                    let mut r = self.agent.delete(&url).header("Authorization", &auth);
                    for (k, v) in headers {
                        r = r.header(*k, *v);
                    }
                    r.call()
                }
                (m, b) => {
                    let b = b.unwrap_or_default();
                    let req = if m == "POST" {
                        self.agent.post(&url)
                    } else {
                        self.agent.put(&url)
                    };
                    let mut r = req
                        .header("Authorization", &auth)
                        .header("Content-Type", "application/json");
                    for (k, v) in headers {
                        r = r.header(*k, *v);
                    }
                    r.send(b)
                }
            }
            .map_err(net)?;
            let status = resp.status().as_u16();
            let text = resp.body_mut().read_to_string().map_err(net)?;
            Ok((status, text))
        }

        fn set_session_token(&self, token: Option<&str>) {
            if let Ok(mut t) = self.token.lock() {
                *t = token.unwrap_or_default().to_string();
            }
        }
    }
}
