//! Lock state, password unlock and attempt counter (task 36), over the shared `beebeeb_pass::lock`.

use wasm_bindgen::prelude::*;

use crate::session::{PassSession, now_ms, pe, to_js};
use beebeeb_pass::lock::{self, LockState};

#[wasm_bindgen]
impl PassSession {
    /// `'signed_out' | 'open' | 'screen_locked' | 'vault_closed'` (core's two-level lock; a 401 reads as
    /// `vault_closed`).
    #[wasm_bindgen(js_name = lockState)]
    pub fn lock_state(&self) -> Result<String, JsError> {
        Ok(match lock::lock_state(&self.auth) {
            LockState::SignedOut => "signed_out",
            LockState::Open => "open",
            LockState::ScreenLocked => "screen_locked",
            LockState::VaultClosed => "vault_closed",
        }
        .into())
    }

    /// Opens `sealed` with the password, then the sealed session. Back-off on wrong passwords: rejects with
    /// `rate_limited:<untilMs>` or `local_check_off`; a wrong password rejects with `wrong_password`. A
    /// token the server refuses (401) ends the session: `vault_closed`, the UI shows the full sign-in.
    #[wasm_bindgen(js_name = unlockPassword)]
    pub async fn unlock_password(
        &mut self,
        sealed: &[u8],
        password: &str,
        sealed_session: &[u8],
        device_id: &str,
    ) -> Result<(), JsError> {
        let r = lock::unlock_password(
            &mut self.auth,
            sealed,
            password,
            sealed_session,
            device_id,
            now_ms() as u64,
        )
        .await;
        if lock::lock_state(&self.auth) == LockState::VaultClosed {
            self.client = crate::session::new_client_for(&self.driver);
        }
        r.map_err(|e| match e {
            beebeeb_pass::PassError::Auth(code) => JsError::new(&code),
            e => pe(e),
        })
    }

    /// `{failures, waitUntilMs}`; `waitUntilMs` 0 = no wait.
    #[wasm_bindgen(js_name = attemptState)]
    pub fn attempt_state(&self) -> Result<JsValue, JsError> {
        let a = lock::attempts();
        to_js(&serde_json::json!({ "failures": a.failures, "waitUntilMs": a.wait_until_ms }))
    }
}
