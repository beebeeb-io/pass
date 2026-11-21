//! Unlock with a passkey: thin wrappers over `beebeeb_pass::passkey`. The TS side only calls WebAuthn.

use beebeeb_pass::lock::{self, LockState};
use beebeeb_pass::passkey::PasskeyRecord;
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, pe, to_js};

fn cred_bytes(id: &str) -> Result<Vec<u8>, JsError> {
    beebeeb_pass::passkey::credential_id_bytes(id).map_err(pe)
}

#[wasm_bindgen]
impl PassSession {
    /// Passkey sign-in to an account is out of scope: stays a stub (its button is hidden).
    #[wasm_bindgen(js_name = passkeySignIn)]
    pub async fn passkey_sign_in(
        &self,
        email: &str,
        assertion_json: &str,
    ) -> Result<String, JsError> {
        let _ = (email, assertion_json);
        Err(JsError::new("not_implemented"))
    }

    /// `{publicKey}` creation options for a local passkey with PRF.
    #[wasm_bindgen(js_name = passkeyEnrollOptions)]
    pub async fn passkey_enroll_options(&self) -> Result<String, JsError> {
        Ok(beebeeb_pass::passkey::enroll_options_json())
    }

    /// `{publicKey}` request options for unlocking with `credentialId` (base64url).
    #[wasm_bindgen(js_name = passkeyUnlockOptions)]
    pub fn passkey_unlock_options(&self, credential_id: &str) -> Result<String, JsError> {
        cred_bytes(credential_id)?;
        Ok(beebeeb_pass::passkey::unlock_options_json(credential_id))
    }

    /// Seals the unlocked master key under the PRF output; resolves the record the UI stores under KV `passkey`.
    /// Rejects `locked` on a locked session.
    #[wasm_bindgen(js_name = passkeySeal)]
    pub fn passkey_seal(&self, prf_output: &[u8], credential_id: &str) -> Result<JsValue, JsError> {
        let id = cred_bytes(credential_id)?;
        let rec = beebeeb_pass::passkey::passkey_seal(&self.auth, prf_output, &id).map_err(pe)?;
        to_js(&rec)
    }

    /// Unlocks a locked session: PRF output opens the record (master key), which opens the sealed session.
    /// Rejects on a wrong PRF output; a 401 closes the vault.
    #[wasm_bindgen(js_name = passkeyUnlock)]
    pub async fn passkey_unlock(
        &mut self,
        record: JsValue,
        prf_output: &[u8],
        sealed_session: &[u8],
        device_id: &str,
    ) -> Result<(), JsError> {
        let json = js_sys::JSON::stringify(&record)
            .map_err(|e| JsError::new(&format!("{e:?}")))?
            .as_string()
            .ok_or_else(|| JsError::new("bad passkey record"))?;
        let rec: PasskeyRecord =
            serde_json::from_str(&json).map_err(|_| JsError::new("bad passkey record"))?;
        let r = beebeeb_pass::passkey::passkey_unlock(
            &mut self.auth,
            &rec,
            prf_output,
            sealed_session,
            device_id,
        )
        .await;
        if lock::lock_state(&self.auth) == LockState::VaultClosed {
            self.client = crate::session::new_client_for(&self.driver);
        }
        r.map_err(pe)
    }
}

/// SHA-256 of `data`.
#[wasm_bindgen(js_name = passkeySha256)]
pub fn passkey_sha256(data: &[u8]) -> Vec<u8> {
    beebeeb_pass::passkey::sha256(data).to_vec()
}
