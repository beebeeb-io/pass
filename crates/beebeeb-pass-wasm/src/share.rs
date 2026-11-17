//! Vault and item sharing (tasks 41, 78). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = members)]
    pub async fn members(&self, vault_id: &str) -> Result<JsValue, JsError> {
        let _ = (vault_id,);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = invite)]
    pub async fn invite(&self, vault_id: &str, email: &str, role: &str) -> Result<(), JsError> {
        let _ = (vault_id, email, role);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = invites)]
    pub async fn invites(&self) -> Result<JsValue, JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = acceptInvite)]
    pub async fn accept_invite(&self, id: &str) -> Result<(), JsError> {
        let _ = (id,);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = approveInvite)]
    pub async fn approve_invite(&self, vault_id: &str, invite_id: &str) -> Result<(), JsError> {
        let _ = (vault_id, invite_id);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = fingerprint)]
    pub async fn fingerprint(&self, user_id: &str) -> Result<String, JsError> {
        let _ = (user_id,);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = setRole)]
    pub async fn set_role(&self, vault_id: &str, user_id: &str, role: &str) -> Result<(), JsError> {
        let _ = (vault_id, user_id, role);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = removeMember)]
    pub async fn remove_member(&self, vault_id: &str, user_id: &str) -> Result<(), JsError> {
        let _ = (vault_id, user_id);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = transferOwnership)]
    pub async fn transfer_ownership(&self, vault_id: &str, user_id: &str) -> Result<(), JsError> {
        let _ = (vault_id, user_id);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = leaveVault)]
    pub async fn leave_vault(&self, vault_id: &str) -> Result<(), JsError> {
        let _ = (vault_id,);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = shareItem)]
    pub async fn share_item(&self, vault_id: &str, item_id: &str, email: &str, role: &str) -> Result<(), JsError> {
        let _ = (vault_id, item_id, email, role);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = sharedItems)]
    pub async fn shared_items(&self) -> Result<JsValue, JsError> {
        Err(JsError::new("not_implemented"))
    }
}
