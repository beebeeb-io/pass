//! Device PIN (task 35): thin wrappers over `beebeeb_pass::pin`.
//!

use wasm_bindgen::prelude::*;

use crate::session::{PassSession, pe, to_js};
use beebeeb_pass::lock::{self, LockState, Proof};
use beebeeb_pass::pin::{PinFailure, PinRecord};

#[wasm_bindgen]
impl PassSession {
    /// Sets the PIN while unlocked and online; resolves the record the UI stores under KV `pin`.
    #[wasm_bindgen(js_name = pinSet)]
    pub async fn pin_set(&self, pin: &str, device_id: &str) -> Result<JsValue, JsError> {
        let master = self.auth.master_key().ok_or_else(|| JsError::new("locked"))?;
        let rec = beebeeb_pass::pin::pin_set(&self.driver, master, pin, device_id).await.map_err(pe)?;
        to_js(&rec)
    }

    /// Unlocks a locked session with the PIN: the server share opens the PIN blob (master key), which opens the
    /// sealed session. Rejects `pin_wrong:attempts_left:<n>`, `pin_gone` (3rd wrong try), or a 401 (`vault_closed`).
    #[wasm_bindgen(js_name = pinUnlock)]
    pub async fn pin_unlock(&mut self, pin_record: JsValue, pin: &str, device_id: &str, sealed_session: &[u8]) -> Result<(), JsError> {
        let json = js_sys::JSON::stringify(&pin_record)
            .map_err(|e| JsError::new(&format!("{e:?}")))?
            .as_string()
            .ok_or_else(|| JsError::new("bad pin record"))?;
        let rec: PinRecord = serde_json::from_str(&json).map_err(|_| JsError::new("bad pin record"))?;
        let master = match beebeeb_pass::pin::pin_unlock(&self.driver, &rec, pin, device_id).await.map_err(pe)? {
            Ok(m) => m,
            Err(PinFailure::Wrong { attempts_left }) => return Err(JsError::new(&format!("pin_wrong:attempts_left:{attempts_left}"))),
            Err(PinFailure::Exhausted) => return Err(JsError::new("pin_gone")),
        };
        let token = beebeeb_pass::persist::open_session(&master, device_id, sealed_session).map_err(pe)?;
        let r = lock::resume(&mut self.auth, &master, &token, Proof::Platform).await;
        if lock::lock_state(&self.auth) == LockState::VaultClosed {
            self.client = crate::session::new_client_for(&self.driver);
        }
        r.map_err(pe)
    }

    #[wasm_bindgen(js_name = pinRemove)]
    pub async fn pin_remove(&self, device_id: &str) -> Result<(), JsError> {
        beebeeb_pass::pin::pin_remove(&self.driver, device_id).await.map_err(pe)
    }
}

#[wasm_bindgen(js_name = pinValid)]
pub fn pin_valid(pin: &str) -> Result<bool, JsError> {
    Ok(beebeeb_pass::pin::pin_valid(pin))
}
