//! The one REST mapping for [`PassTransport`], shared by every client.
//!
//! A platform only supplies an [`HttpDriver`]: one async request returning `(status, body)`. It adds the
//! base URL and session auth, so this crate never sees credentials. The wasm crate implements it over JS
//! `fetch`; the `native-http` feature provides [`native::UreqDriver`].

use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::api::{
    BulkDeleteRequest, BulkDeleteResponse, BulkRequest, BulkResponse, ConflictBody, CreateVault,
    ItemsResponse, PassTransport, PutItem, PutUsage, RevisionResponse, UpdateVault, UsageBlob,
    VaultList,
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
    async fn put_items_bulk(
        &self,
        vault_id: &Uuid,
        body: &BulkRequest,
    ) -> Result<BulkResponse, TransportError> {
        self.call(
            "POST",
            &format!("/v1/pass/vaults/{vault_id}/items/bulk"),
            Some(body),
        )
        .await
    }
    async fn delete_items_bulk(
        &self,
        vault_id: &Uuid,
        body: &BulkDeleteRequest,
    ) -> Result<BulkDeleteResponse, TransportError> {
        self.call(
            "POST",
            &format!("/v1/pass/vaults/{vault_id}/items/bulk-delete"),
            Some(body),
        )
        .await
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
    async fn usage_get(&self, vault_id: &Uuid) -> Result<UsageBlob, TransportError> {
        self.call::<(), _>("GET", &format!("/v1/pass/vaults/{vault_id}/usage"), None)
            .await
    }
    async fn usage_put(
        &self,
        vault_id: &Uuid,
        sealed_b64: &str,
        expected_version: u64,
    ) -> Result<u64, TransportError> {
        let body = serde_json::to_string(&PutUsage {
            blob: sealed_b64.to_string(),
            expected_version,
        })
        .map_err(|e| TransportError::Network(e.to_string()))?;
        let (status, text) = self
            .0
            .request(
                "PUT",
                &format!("/v1/pass/vaults/{vault_id}/usage"),
                Some(body),
            )
            .await?;
        if status == 409
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
            && let Some(m) = v.get("current_version").and_then(|n| n.as_u64())
        {
            return Err(TransportError::Conflict {
                current_revision: m,
            });
        }
        let r: serde_json::Value = parse(status, &text)?;
        r.get("version")
            .and_then(|n| n.as_u64())
            .ok_or_else(|| TransportError::Network("bad response: no version".into()))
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
    async fn attachment_create(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        attachment_id: &str,
        stored_size: u64,
        chunks: u32,
    ) -> Result<(), TransportError> {
        let init = serde_json::json!({"attachment_id": attachment_id, "size": stored_size, "chunks": chunks});
        let (st, text) = self
            .0
            .request("POST", &att_root(vault_id, item_id), Some(init.to_string()))
            .await?;
        ok_status(st, text.as_bytes())
    }
    async fn attachment_put_chunk(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        attachment_id: &str,
        index: u32,
        frame: &[u8],
    ) -> Result<(), TransportError> {
        let path = format!(
            "{}/{attachment_id}/chunks/{index}",
            att_root(vault_id, item_id)
        );
        let (st, body) = self
            .0
            .request_bytes("PUT", &path, Some(frame.to_vec()), None)
            .await?;
        ok_status(st, &body)
    }
    async fn attachment_complete(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        attachment_id: &str,
    ) -> Result<(), TransportError> {
        let path = format!("{}/{attachment_id}/complete", att_root(vault_id, item_id));
        let (st, text) = self.0.request("POST", &path, None).await?;
        ok_status(st, text.as_bytes())
    }
    async fn attachment_get_chunk(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        attachment_id: &str,
        index: u32,
    ) -> Result<Vec<u8>, TransportError> {
        let path = format!(
            "{}/{attachment_id}/chunks/{index}",
            att_root(vault_id, item_id)
        );
        let (st, body) = self.0.request_bytes("GET", &path, None, None).await?;
        ok_status(st, &body)?;
        Ok(body)
    }
    async fn attachment_delete(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        attachment_id: &str,
    ) -> Result<(), TransportError> {
        let path = format!("{}/{attachment_id}", att_root(vault_id, item_id));
        let (st, text) = self.0.request("DELETE", &path, None).await?;
        if st == 404 {
            return Ok(());
        }
        ok_status(st, text.as_bytes())
    }
}

fn att_root(vault_id: &Uuid, item_id: &Uuid) -> String {
    format!("/v1/pass/vaults/{vault_id}/items/{item_id}/attachments")
}

fn ok_status(status: u16, body: &[u8]) -> Result<(), TransportError> {
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(TransportError::Http {
            status,
            body: String::from_utf8_lossy(body).into_owned(),
        })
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

    /// Adds `Authorization` only when there is a token: an empty header makes the server answer 401.
    fn with_auth<B>(r: ureq::RequestBuilder<B>, auth: &str) -> ureq::RequestBuilder<B> {
        if auth.is_empty() {
            r
        } else {
            r.header("Authorization", auth)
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
                    let mut r = self.agent.get(&url);
                    if !auth.is_empty() {
                        r = r.header("Authorization", &auth);
                    }
                    for (k, v) in headers {
                        r = r.header(*k, *v);
                    }
                    r.call()
                }
                ("DELETE", _) => {
                    let mut r = self.agent.delete(&url);
                    if !auth.is_empty() {
                        r = r.header("Authorization", &auth);
                    }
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
                    let mut r = req.header("Content-Type", "application/json");
                    if !auth.is_empty() {
                        r = r.header("Authorization", &auth);
                    }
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

        async fn request_bytes(
            &self,
            method: &str,
            path: &str,
            body: Option<Vec<u8>>,
            content_type: Option<&str>,
        ) -> Result<(u16, Vec<u8>), TransportError> {
            let net = |e: ureq::Error| TransportError::Network(e.to_string());
            let url = format!("{}{path}", self.base_url.trim_end_matches('/'));
            let token = self.token.lock().map(|t| t.clone()).unwrap_or_default();
            let auth = if token.is_empty() {
                String::new()
            } else {
                format!("Bearer {token}")
            };
            let ct = content_type.unwrap_or("application/octet-stream");
            let mut resp = match (method, body) {
                ("GET", _) => with_auth(self.agent.get(&url), &auth).call(),
                ("DELETE", _) => with_auth(self.agent.delete(&url), &auth).call(),
                (m, b) => {
                    let b = b.unwrap_or_default();
                    let req = if m == "POST" {
                        self.agent.post(&url)
                    } else {
                        self.agent.put(&url)
                    };
                    with_auth(req, &auth)
                        .header("Content-Type", ct)
                        .send(&b[..])
                }
            }
            .map_err(net)?;
            let status = resp.status().as_u16();
            let bytes = resp
                .body_mut()
                .with_config()
                .limit(16 * 1024 * 1024)
                .read_to_vec()
                .map_err(net)?;
            Ok((status, bytes))
        }

        fn set_session_token(&self, token: Option<&str>) {
            if let Ok(mut t) = self.token.lock() {
                *t = token.unwrap_or_default().to_string();
            }
        }
    }
}
