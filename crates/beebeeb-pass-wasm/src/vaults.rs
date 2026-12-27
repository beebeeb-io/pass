//! Vault methods of `PassSession`.

use beebeeb_pass::model::VaultMeta;
use beebeeb_pass::vault_delete::refuse_key_entry;
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, pe, to_js, uuid};

#[wasm_bindgen]
impl PassSession {
    /// Lists vaults and unwraps their keys. Returns `[{id, role, revision, name, icon, color}]`.
    #[wasm_bindgen(js_name = listVaults)]
    pub async fn list_vaults(&mut self) -> Result<JsValue, JsError> {
        let vaults = self
            .client
            .list_vaults(self.auth.pass_root().map_err(pe)?)
            .await
            .map_err(pe)?;
        to_js(&vaults)
    }

    /// Creates a vault with a fresh key, wrapped under `pass_root`. Returns `{id, revision}`.
    #[wasm_bindgen(js_name = createVault)]
    pub async fn create_vault(
        &mut self,
        name: &str,
        icon: &str,
        color: Option<String>,
    ) -> Result<JsValue, JsError> {
        let meta = VaultMeta {
            name: name.into(),
            icon: icon.into(),
            color: color.unwrap_or_default(),
        };
        let (id, revision) = self
            .client
            .create_new_vault(self.auth.pass_root().map_err(pe)?, &meta)
            .await
            .map_err(pe)?;
        to_js(&serde_json::json!({"id": id, "revision": revision}))
    }

    #[wasm_bindgen(js_name = updateVaultMeta)]
    pub async fn update_vault_meta(
        &self,
        vault_id: &str,
        name: &str,
        icon: &str,
        base_revision: f64,
        color: Option<String>,
    ) -> Result<f64, JsError> {
        let meta = VaultMeta {
            name: name.into(),
            icon: icon.into(),
            color: color.unwrap_or_default(),
        };
        let rev = self
            .client
            .update_vault_meta(&uuid(vault_id)?, &meta, base_revision as u64)
            .await
            .map_err(pe)?;
        Ok(rev as f64)
    }

    /// Creates a vault key locally (no network) and registers it; returns the wrapped key bytes.
    #[wasm_bindgen(js_name = newLocalVault)]
    pub fn new_local_vault(&mut self, vault_id: &str) -> Result<Vec<u8>, JsError> {
        self.client
            .new_local_vault(self.auth.pass_root().map_err(pe)?, uuid(vault_id)?)
            .map_err(pe)
    }

    /// Deletes a vault (owner only). The one with the Beebeeb Pass entry is refused (`key_entry_protected`).
    #[wasm_bindgen(js_name = deleteVault)]
    pub async fn delete_vault(
        &mut self,
        vault_id: &str,
        base_revision: f64,
    ) -> Result<(), JsError> {
        let vid = uuid(vault_id)?;
        self.load_keys(&[vid]).await?;
        refuse_key_entry(&self.client, &vid).await.map_err(pe)?;
        self.client
            .delete_vault(&vid, base_revision as u64)
            .await
            .map_err(pe)
    }
}
