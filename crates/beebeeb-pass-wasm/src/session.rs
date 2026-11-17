//! `PassSession`: the JS-facing handle. Holds `pass_root` and the unwrapped vault keys.

use std::collections::HashMap;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::{Product, ProductKey, derive_product_key};
use beebeeb_pass::api::{
    CreateVault, ItemsResponse, PutItem, RevisionResponse, UpdateVault, VaultList, b64, unb64,
};
use beebeeb_pass::envelope::{self, VaultKey};
use beebeeb_pass::error::PassError;
use beebeeb_pass::model::{Item, VaultMeta};
use js_sys::Function;
use uuid::Uuid;
use wasm_bindgen::prelude::*;

use crate::driver::FetchDriver;

fn err<E: std::fmt::Display>(e: E) -> JsError {
    JsError::new(&e.to_string())
}
fn pe(e: PassError) -> JsError {
    match e {
        // Machine-readable so the UI can re-pull and retry.
        PassError::Transport(beebeeb_pass::TransportError::Conflict { current_revision }) => {
            JsError::new(&format!("conflict:{current_revision}"))
        }
        e => err(e),
    }
}
fn te(e: beebeeb_pass::TransportError) -> JsError {
    pe(PassError::Transport(e))
}
fn uuid(s: &str) -> Result<Uuid, JsError> {
    Uuid::parse_str(s).map_err(err)
}
fn to_js<T: serde::Serialize>(v: &T) -> Result<JsValue, JsError> {
    // JSON round trip keeps maps/objects plain and u64 revisions as numbers.
    js_sys::JSON::parse(&serde_json::to_string(v).map_err(err)?).map_err(|e| err(format!("{e:?}")))
}

#[wasm_bindgen]
pub struct PassSession {
    pass_root: ProductKey,
    driver: FetchDriver,
    keys: HashMap<Uuid, VaultKey>,
}

#[wasm_bindgen]
impl PassSession {
    /// `master_key`: the 32-byte account master key; `fetch`: see [`crate::driver`].
    #[wasm_bindgen(constructor)]
    pub fn new(master_key: &[u8], fetch: Function) -> Result<PassSession, JsError> {
        let mk: [u8; 32] = master_key.try_into().map_err(|_| err("master key must be 32 bytes"))?;
        let master = MasterKey::from_bytes(mk);
        let pass_root = derive_product_key(&master, Product::Pass).map_err(err)?;
        Ok(Self { pass_root, driver: FetchDriver::new(fetch), keys: HashMap::new() })
    }

    /// Lists vaults and unwraps their keys. Returns `[{id, role, revision, name, icon}]`.
    #[wasm_bindgen(js_name = listVaults)]
    pub async fn list_vaults(&mut self) -> Result<JsValue, JsError> {
        let list: VaultList = self
            .driver
            .call::<(), _>("GET", "/v1/pass/vaults", None)
            .await
            .map_err(te)?;
        let mut out = vec![];
        for row in list.vaults {
            let wrapped = unb64(&row.wrapped_key).map_err(pe)?;
            let key = envelope::unwrap_vault_key(&self.pass_root, &row.id, &wrapped).map_err(pe)?;
            let meta =
                envelope::decrypt_vault_meta(&key, &row.id, &unb64(&row.encrypted_meta).map_err(pe)?)
                    .map_err(pe)?;
            self.keys.insert(row.id, key);
            out.push(serde_json::json!({
                "id": row.id, "role": row.role, "revision": row.revision,
                "name": meta.name, "icon": meta.icon,
            }));
        }
        to_js(&out)
    }

    /// Creates a vault with a fresh key, wrapped under `pass_root`. Returns `{id, revision}`.
    #[wasm_bindgen(js_name = createVault)]
    pub async fn create_vault(&mut self, name: &str, icon: &str) -> Result<JsValue, JsError> {
        let id = Uuid::new_v4();
        let key = VaultKey::generate();
        let wrapped = envelope::wrap_vault_key(&self.pass_root, &id, &key).map_err(pe)?;
        let meta = VaultMeta { name: name.into(), icon: icon.into() };
        let sealed = envelope::encrypt_vault_meta(&key, &id, &meta).map_err(pe)?;
        let body = CreateVault { id, wrapped_key: b64(&wrapped), encrypted_meta: b64(&sealed) };
        let r: RevisionResponse =
            self.driver.call("POST", "/v1/pass/vaults", Some(&body)).await.map_err(te)?;
        self.keys.insert(id, key);
        to_js(&serde_json::json!({"id": id, "revision": r.revision}))
    }

    #[wasm_bindgen(js_name = updateVaultMeta)]
    pub async fn update_vault_meta(
        &self,
        vault_id: &str,
        name: &str,
        icon: &str,
        base_revision: f64,
    ) -> Result<f64, JsError> {
        let id = uuid(vault_id)?;
        let key = self.key(&id)?;
        let meta = VaultMeta { name: name.into(), icon: icon.into() };
        let body = UpdateVault {
            encrypted_meta: b64(&envelope::encrypt_vault_meta(key, &id, &meta).map_err(pe)?),
            base_revision: base_revision as u64,
        };
        let r: RevisionResponse = self
            .driver
            .call("PUT", &format!("/v1/pass/vaults/{id}"), Some(&body))
            .await
            .map_err(te)?;
        Ok(r.revision as f64)
    }

    /// Pulls changes since `since`. Returns `{revision, items: [{id, revision, deleted, item?}]}`.
    #[wasm_bindgen(js_name = pullItems)]
    pub async fn pull_items(&self, vault_id: &str, since: f64) -> Result<JsValue, JsError> {
        let id = uuid(vault_id)?;
        let key = self.key(&id)?;
        let resp: ItemsResponse = self
            .driver
            .call::<(), _>("GET", &format!("/v1/pass/vaults/{id}/items?since={}", since as u64), None)
            .await
            .map_err(te)?;
        let mut items = vec![];
        for row in resp.items {
            let item = match (&row.ciphertext, row.deleted) {
                (Some(ct), false) => {
                    Some(envelope::decrypt_item(key, &id, &row.id, &unb64(ct).map_err(pe)?).map_err(pe)?)
                }
                _ => None,
            };
            items.push(serde_json::json!({
                "id": row.id, "revision": row.revision, "deleted": row.deleted, "item": item,
            }));
        }
        to_js(&serde_json::json!({"revision": resp.revision, "items": items}))
    }

    /// Seals and PUTs an item (`item` is the item JSON). `base_revision` 0 creates. Returns the new revision.
    /// A stale revision rejects with `conflict:<current_revision>`.
    #[wasm_bindgen(js_name = saveItem)]
    pub async fn save_item(
        &self,
        vault_id: &str,
        item_id: &str,
        item: JsValue,
        base_revision: f64,
    ) -> Result<f64, JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        let key = self.key(&vid)?;
        let json = js_sys::JSON::stringify(&item)
            .map_err(|e| err(format!("{e:?}")))?
            .as_string()
            .ok_or_else(|| err("item is not JSON"))?;
        let item: Item = serde_json::from_str(&json).map_err(err)?;
        let sealed = envelope::encrypt_item(key, &vid, &iid, &item).map_err(pe)?;
        let body = PutItem { ciphertext: b64(&sealed), base_revision: base_revision as u64 };
        let r: RevisionResponse = self
            .driver
            .call("PUT", &format!("/v1/pass/vaults/{vid}/items/{iid}"), Some(&body))
            .await
            .map_err(te)?;
        Ok(r.revision as f64)
    }

    #[wasm_bindgen(js_name = deleteItem)]
    pub async fn delete_item(
        &self,
        vault_id: &str,
        item_id: &str,
        base_revision: f64,
    ) -> Result<f64, JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        let r: RevisionResponse = self
            .driver
            .call::<(), _>(
                "DELETE",
                &format!("/v1/pass/vaults/{vid}/items/{iid}?base_revision={}", base_revision as u64),
                None,
            )
            .await
            .map_err(te)?;
        Ok(r.revision as f64)
    }

    // ---- Pure envelope helpers (no network), used by tests and offline code ----

    /// Seals `item` (JSON) to envelope bytes under a fresh-or-known vault key held by this session.
    #[wasm_bindgen(js_name = sealItem)]
    pub fn seal_item(&self, vault_id: &str, item_id: &str, item: JsValue) -> Result<Vec<u8>, JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        let json = js_sys::JSON::stringify(&item).map_err(|e| err(format!("{e:?}")))?.as_string().unwrap_or_default();
        let item: Item = serde_json::from_str(&json).map_err(err)?;
        envelope::encrypt_item(self.key(&vid)?, &vid, &iid, &item).map_err(pe)
    }

    #[wasm_bindgen(js_name = openItem)]
    pub fn open_item(&self, vault_id: &str, item_id: &str, envelope_bytes: &[u8]) -> Result<JsValue, JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        let item = envelope::decrypt_item(self.key(&vid)?, &vid, &iid, envelope_bytes).map_err(pe)?;
        to_js(&item)
    }

    /// Creates a vault key locally (no network) and registers it; returns the wrapped key bytes.
    #[wasm_bindgen(js_name = newLocalVault)]
    pub fn new_local_vault(&mut self, vault_id: &str) -> Result<Vec<u8>, JsError> {
        let id = uuid(vault_id)?;
        let key = VaultKey::generate();
        let wrapped = envelope::wrap_vault_key(&self.pass_root, &id, &key).map_err(pe)?;
        self.keys.insert(id, key);
        Ok(wrapped)
    }

    /// A fresh UUIDv4 for vaults and items.
    #[wasm_bindgen(js_name = newId)]
    pub fn new_id() -> String {
        Uuid::new_v4().to_string()
    }
}

impl PassSession {
    fn key(&self, id: &Uuid) -> Result<&VaultKey, JsError> {
        self.keys.get(id).ok_or_else(|| pe(PassError::UnknownVault(*id)))
    }
}
