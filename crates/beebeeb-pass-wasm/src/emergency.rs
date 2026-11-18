//! Emergency access (task 48): grants, confirm, request, decide, and the grantee's read-only open.

use beebeeb_pass::emergency as core;
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, pe, to_js};

#[wasm_bindgen]
impl PassSession {
    /// `[{id, email, mine, wait_days, status, requested_at}]`.
    #[wasm_bindgen(js_name = emergencyList)]
    pub async fn emergency_list(&self) -> Result<JsValue, JsError> {
        to_js(&core::emergency_list(&self.auth).await.map_err(pe)?)
    }

    #[wasm_bindgen(js_name = emergencyInvite)]
    pub async fn emergency_invite(&self, email: &str, wait_days: u32) -> Result<(), JsError> {
        core::emergency_invite(&self.auth, email, wait_days).await.map_err(pe)
    }

    /// Grantor: wraps `pass_root` to an accepted grantee.
    #[wasm_bindgen(js_name = emergencyConfirm)]
    pub async fn emergency_confirm(&self, id: &str) -> Result<(), JsError> {
        core::emergency_confirm(&self.auth, id).await.map_err(pe)
    }

    /// Grantee: accepts an invite.
    #[wasm_bindgen(js_name = emergencyAccept)]
    pub async fn emergency_accept(&self, id: &str) -> Result<(), JsError> {
        core::emergency_accept(&self.auth, id).await.map_err(pe)
    }

    #[wasm_bindgen(js_name = emergencyRequest)]
    pub async fn emergency_request(&self, id: &str) -> Result<(), JsError> {
        core::emergency_request(&self.auth, id).await.map_err(pe)
    }

    #[wasm_bindgen(js_name = emergencyDecide)]
    pub async fn emergency_decide(&self, id: &str, approve: bool) -> Result<(), JsError> {
        core::emergency_decide(&self.auth, id, approve).await.map_err(pe)
    }

    /// Grantee, after release: `[{vault_id, name, items: [[item_id, item]]}]`, read-only.
    #[wasm_bindgen(js_name = emergencyOpen)]
    pub async fn emergency_open(&mut self, id: &str) -> Result<JsValue, JsError> {
        to_js(&core::emergency_open(&self.auth, &mut self.client, id).await.map_err(pe)?)
    }
}
