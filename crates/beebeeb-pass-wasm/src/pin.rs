//! Device PIN (task 35): thin wrappers over `beebeeb_pass::pin`.
//!
//! `pinValid` and `pinRemove` are final. `pinSet` and `pinUnlock` need session state task 35 does not own:
//! `PassSession` keeps only `pass_root`, never the master key `pin_set` seals, and `pinUnlock` must unlock
//! `auth` (`&mut`) and open `sealed_session` (`persist::open_session`, task 31). Until `session.rs` exposes a
//! master-key accessor they reject with `not_implemented`; the core functions are ready for them.

use wasm_bindgen::prelude::*;

use crate::session::{PassSession, pe};

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = pinSet)]
    pub async fn pin_set(&self, pin: &str, device_id: &str) -> Result<JsValue, JsError> {
        let _ = (pin, device_id);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = pinUnlock)]
    pub async fn pin_unlock(&self, pin_record: JsValue, pin: &str, device_id: &str, sealed_session: &[u8]) -> Result<(), JsError> {
        let _ = (pin_record, pin, device_id, sealed_session);
        Err(JsError::new("not_implemented"))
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
