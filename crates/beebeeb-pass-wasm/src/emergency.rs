//! Emergency access (task 48): grants, confirm, request, decide, and the grantee's read-only open.

use beebeeb_pass::{emergency as core, emergency_codes as codes};
use wasm_bindgen::prelude::*;

use crate::entry::item_json;
use crate::session::{PassSession, pe, to_js};
use crate::share::pp;

#[wasm_bindgen]
impl PassSession {
    /// `[{id, email, mine, wait_days, status, requested_at, codes?, travel?}]`. `codes`: whether an own confirmed contact may
    /// use the one-time codes; left out when it is not known, with `travel: true` when that is because of travel mode.
    #[wasm_bindgen(js_name = emergencyList)]
    pub async fn emergency_list(&self) -> Result<JsValue, JsError> {
        to_js(
            &codes::list_with_codes(&self.auth, &self.client)
                .await
                .map_err(pe)?,
        )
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
    /// First it locks the own Beebeeb Pass entries; `key_entry_open` or the error itself when one is left. Answers whether
    /// one-time codes are included.
    #[wasm_bindgen(js_name = emergencyConfirm)]
    pub async fn emergency_confirm(
        &mut self,
        id: &str,
        compared: bool,
        key_fp: &str,
    ) -> Result<bool, JsError> {
        let mut store = self.peers_copy();
        let client = &mut self.client;
        let r = codes::confirm_with_codes(&self.auth, client, &mut store, id, compared, key_fp)
            .await
            .map_err(pp);
        self.peers_put(store);
        r
    }

    /// Grantor: includes the one-time codes for confirmed contact `id`, or leaves them out again.
    #[wasm_bindgen(js_name = emergencyCodes)]
    pub async fn emergency_codes(&self, id: &str, allow: bool) -> Result<(), JsError> {
        codes::set_codes(&self.auth, &self.client, id, allow)
            .await
            .map_err(pe)
    }

    /// Grantee: accepts an invite.
    #[wasm_bindgen(js_name = emergencyAccept)]
    pub async fn emergency_accept(&self, id: &str) -> Result<(), JsError> {
        let mut store = self.peers_copy();
        let r = core::emergency_accept(&self.auth, &mut store, id)
            .await
            .map_err(pp);
        self.peers_put(store);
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

    /// Either side: ends the grant (remove a contact, decline, stop being one). Already gone counts as done.
    #[wasm_bindgen(js_name = emergencyRemove)]
    pub async fn emergency_remove(&self, id: &str) -> Result<(), JsError> {
        core::emergency_remove(&self.auth, id).await.map_err(pe)
    }

    /// Grantee, after release: `[{vault_id, name, items: [[item_id, item]], held: [item_id], account: [item_id]}]`,
    /// read-only and without the Beebeeb Pass entry. `held`: a one-time code is taken out. `account`: a login for Beebeeb
    /// itself, without its password and codes.
    #[wasm_bindgen(js_name = emergencyOpen)]
    pub async fn emergency_open(&mut self, id: &str) -> Result<JsValue, JsError> {
        let store = self.peers_copy();
        let vaults = core::emergency_open(&self.auth, &mut self.client, &store, id)
            .await
            .map_err(pp)?;
        let mut out = Vec::with_capacity(vaults.len());
        for v in &vaults {
            let mut items = Vec::with_capacity(v.items.len());
            for (item_id, item) in &v.items {
                items.push((item_id, item_json(item)?));
            }
            out.push(serde_json::json!({
                "vault_id": v.vault_id, "name": v.name, "items": items, "held": v.held, "account": v.account,
            }));
        }
        to_js(&out)
    }
}
