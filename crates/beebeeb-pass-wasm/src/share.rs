//! Vault and item sharing (tasks 41, 78): thin wrappers over `beebeeb_pass::share`.

use beebeeb_pass::api::Role;
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::share;
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, err, pe, to_js, uuid};

fn role(s: &str) -> Result<Role, JsError> {
    serde_json::from_value(serde_json::Value::String(s.to_string())).map_err(|_| err("role must be owner, manager, editor or viewer"))
}

#[wasm_bindgen]
impl PassSession {
    /// `[{user_id, email, role}]` (the server is blind to addresses: `email` may be empty).
    #[wasm_bindgen(js_name = members)]
    pub async fn members(&self, vault_id: &str) -> Result<JsValue, JsError> {
        to_js(&share::members(&self.auth, &uuid(vault_id)?).await.map_err(pe)?)
    }

    #[wasm_bindgen(js_name = invite)]
    pub async fn invite(&self, vault_id: &str, email: &str, role_name: &str) -> Result<(), JsError> {
        share::invite(&self.auth, &uuid(vault_id)?, email, role(role_name)?).await.map_err(pe)
    }

    /// `[{id, vault_id, vault_name, role, inviter_email, status: pending|accepted|ready}]`.
    #[wasm_bindgen(js_name = invites)]
    pub async fn invites(&self) -> Result<JsValue, JsError> {
        to_js(&share::invites(&self.auth).await.map_err(pe)?)
    }

    /// The open invites of one vault (owner / manager view): same shape as `invites`, no addresses.
    #[wasm_bindgen(js_name = vaultInvites)]
    pub async fn vault_invites(&self, vault_id: &str) -> Result<JsValue, JsError> {
        to_js(&share::vault_invites(&self.auth, &uuid(vault_id)?).await.map_err(pe)?)
    }

    #[wasm_bindgen(js_name = acceptInvite)]
    pub async fn accept_invite(&self, id: &str) -> Result<(), JsError> {
        share::accept_invite(&self.auth, id).await.map_err(pe)
    }

    #[wasm_bindgen(js_name = approveInvite)]
    pub async fn approve_invite(&mut self, vault_id: &str, invite_id: &str) -> Result<(), JsError> {
        share::approve_invite(&self.auth, &mut self.client, &uuid(vault_id)?, invite_id).await.map_err(pe)
    }

    /// Invitee, once the invite reads `ready`: opens the vault key and stores it under this account.
    #[wasm_bindgen(js_name = finishInvite)]
    pub async fn finish_invite(&mut self, invite_id: &str) -> Result<(), JsError> {
        share::finish_invite(&self.auth, &mut self.client, invite_id).await.map_err(pe)
    }

    /// Safety number (12 groups of 5 digits), the same on both sides.
    #[wasm_bindgen(js_name = fingerprint)]
    pub async fn fingerprint(&self, user_id: &str) -> Result<String, JsError> {
        share::fingerprint(&self.auth, user_id).await.map_err(pe)
    }

    #[wasm_bindgen(js_name = setRole)]
    pub async fn set_role(&self, vault_id: &str, user_id: &str, role_name: &str) -> Result<(), JsError> {
        share::set_role(&self.auth, &uuid(vault_id)?, user_id, role(role_name)?).await.map_err(pe)
    }

    #[wasm_bindgen(js_name = removeMember)]
    pub async fn remove_member(&self, vault_id: &str, user_id: &str) -> Result<(), JsError> {
        share::remove_member(&self.auth, &uuid(vault_id)?, user_id).await.map_err(pe)
    }

    #[wasm_bindgen(js_name = transferOwnership)]
    pub async fn transfer_ownership(&self, vault_id: &str, user_id: &str) -> Result<(), JsError> {
        share::transfer_ownership(&self.auth, &uuid(vault_id)?, user_id).await.map_err(pe)
    }

    #[wasm_bindgen(js_name = leaveVault)]
    pub async fn leave_vault(&self, vault_id: &str) -> Result<(), JsError> {
        share::leave_vault(&self.auth, &uuid(vault_id)?).await.map_err(pe)
    }

    #[wasm_bindgen(js_name = shareItem)]
    pub async fn share_item(&mut self, vault_id: &str, item_id: &str, email: &str, role_name: &str) -> Result<(), JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        // The item list is a stateless fetch (it learns no item keys and fills no cache), so the key is
        // usually unknown here. Re-pull the vault from revision 0 through the stateful client to learn it.
        if self.client.item_key(&vid, &iid).is_none() {
            self.client.cache_mut().set_vault_revision(&vid, 0).map_err(pe)?;
            self.client.pull(&vid).await.map_err(pe)?;
        }
        share::share_item(&self.auth, &mut self.client, &vid, &iid, email, role(role_name)?)
            .await
            .map_err(pe)
    }

    /// After the owner saved an item: refreshes the copy of every share of it. Returns the count refreshed.
    #[wasm_bindgen(js_name = pushItemShares)]
    pub async fn push_item_shares(&mut self, vault_id: &str, item_id: &str) -> Result<f64, JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        // Learn the key and the saved body: a pull from the cached revision sees the new one; from 0 if the key is unknown.
        if self.client.item_key(&vid, &iid).is_none() {
            self.client.cache_mut().set_vault_revision(&vid, 0).map_err(pe)?;
        }
        self.client.pull(&vid).await.map_err(pe)?;
        let n = share::push_item_shares(&self.auth, &self.client, &vid, &iid).await.map_err(pe)?;
        Ok(n as f64)
    }

    #[wasm_bindgen(js_name = sharedItems)]
    pub async fn shared_items(&self) -> Result<JsValue, JsError> {
        to_js(&share::shared_items(&self.auth).await.map_err(pe)?)
    }

    /// Opens one item shared with this account: `{id, item}`.
    #[wasm_bindgen(js_name = openSharedItem)]
    pub async fn open_shared_item(&self, share_id: &str) -> Result<JsValue, JsError> {
        let (id, item) = share::open_shared_item(&self.auth, share_id).await.map_err(pe)?;
        to_js(&serde_json::json!({"id": id, "item": item}))
    }
}
