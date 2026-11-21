//! Emergency access (task 48): grants, confirm, request, decide, and the grantee's read-only open.

use beebeeb_pass::emergency as core;
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, pe, to_js};
use crate::share::{peers_copy, peers_put, pp};

#[wasm_bindgen]
impl PassSession {
    /// `[{id, email, mine, wait_days, status, requested_at}]`.
    #[wasm_bindgen(js_name = emergencyList)]
    pub async fn emergency_list(&self) -> Result<JsValue, JsError> {
        to_js(&core::emergency_list(&self.auth).await.map_err(pe)?)
    }

    #[wasm_bindgen(js_name = emergencyInvite)]
    pub async fn emergency_invite(&self, email: &str, wait_days: u32) -> Result<(), JsError> {
        core::emergency_invite(&self.auth, email, wait_days)
            .await
            .map_err(pe)
    }

    /// Either party: the safety number of grant `id` (12 groups of 5 digits, the same on both sides). The grantor
    /// compares it before `emergencyConfirm`; the grantee can show it before accepting.
    #[wasm_bindgen(js_name = emergencyFingerprint)]
    pub async fn emergency_fingerprint(&self, id: &str) -> Result<String, JsError> {
        Ok(core::emergency_safety_number(&self.auth, id)
            .await
            .map_err(pe)?
            .digits)
    }

    /// `{digits, key_fp}` for grant `id` from one key fetch; `emergencyConfirm` takes `key_fp` back.
    #[wasm_bindgen(js_name = emergencySafety)]
    pub async fn emergency_safety(&self, id: &str) -> Result<JsValue, JsError> {
        to_js(
            &core::emergency_safety_number(&self.auth, id)
                .await
                .map_err(pe)?,
        )
    }

    /// Grantor: wraps `pass_root` to an accepted grantee through core with `Compared(key_fp)`. `compared` is the user's
    /// "the numbers match" for `key_fp`; first contact without it throws `compare_required:{digits,key_fp}`, a different
    /// key throws `peer_key_changed:{old_digits,new_digits,new_key_fp}`. Nothing is sealed in either case.
    #[wasm_bindgen(js_name = emergencyConfirm)]
    pub async fn emergency_confirm(
        &self,
        id: &str,
        compared: bool,
        key_fp: &str,
    ) -> Result<(), JsError> {
        let mut store = peers_copy();
        let r = core::emergency_confirm(&self.auth, &mut store, id, compared, key_fp)
            .await
            .map_err(pp);
        peers_put(store);
        r
    }

    /// Grantee: accepts an invite.
    #[wasm_bindgen(js_name = emergencyAccept)]
    pub async fn emergency_accept(&self, id: &str) -> Result<(), JsError> {
        let mut store = peers_copy();
        let r = core::emergency_accept(&self.auth, &mut store, id)
            .await
            .map_err(pp);
        peers_put(store);
        r
    }

    #[wasm_bindgen(js_name = emergencyRequest)]
    pub async fn emergency_request(&self, id: &str) -> Result<(), JsError> {
        core::emergency_request(&self.auth, id).await.map_err(pe)
    }

    #[wasm_bindgen(js_name = emergencyDecide)]
    pub async fn emergency_decide(&self, id: &str, approve: bool) -> Result<(), JsError> {
        core::emergency_decide(&self.auth, id, approve)
            .await
            .map_err(pe)
    }

    /// Grantee, after release: `[{vault_id, name, items: [[item_id, item]]}]`, read-only.
    #[wasm_bindgen(js_name = emergencyOpen)]
    pub async fn emergency_open(&mut self, id: &str) -> Result<JsValue, JsError> {
        to_js(
            &core::emergency_open(&self.auth, &mut self.client, &peers_copy(), id)
                .await
                .map_err(pp)?,
        )
    }
}
