//! Emergency access (task 48): grants, confirm, request, decide, and the grantee's read-only open.

use beebeeb_pass::emergency as core;
use beebeeb_pass::http::HttpDriver;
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

    /// Grantor: the safety number shared with the grantee of grant `id` (12 groups of 5 digits, the same on both sides).
    /// The confirm screen shows it and waits for an explicit "matches" before `emergencyConfirm`.
    #[wasm_bindgen(js_name = emergencyFingerprint)]
    pub async fn emergency_fingerprint(&self, id: &str) -> Result<String, JsError> {
        let (st, text) = self.auth.driver().request("GET", "/v1/pass/emergency", None).await.map_err(|e| pe(e.into()))?;
        if !(200..300).contains(&st) {
            return Err(JsError::new("could not load the grant"));
        }
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|_| JsError::new("bad response"))?;
        let grantee = v
            .get("granted")
            .and_then(|g| g.as_array())
            .and_then(|rows| rows.iter().find(|r| r.get("id").and_then(|x| x.as_str()) == Some(id)))
            .and_then(|r| r.get("grantee_id"))
            .and_then(|x| x.as_str())
            .ok_or_else(|| JsError::new("grantee not found"))?;
        beebeeb_pass::share::fingerprint(&self.auth, grantee).await.map_err(pe)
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
