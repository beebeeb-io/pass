//! Session resume (task pass-ext-feel 44): thin wrappers over `beebeeb_pass::resume`. The key rule stays in core.

use wasm_bindgen::prelude::*;

use crate::pin::PublicCalls;
use crate::session::{pe, PassSession};
use beebeeb_pass::lock::{self, LockState, Proof};

#[wasm_bindgen]
impl PassSession {
    /// Seals the unlocked session's master key under the 32-byte secret `r` (held by the host) and returns the blob. With
    /// `with_share` the server also holds a share (the blob then needs the network to open, and the server can revoke it);
    /// `minutes` is the user's "stay unlocked" time: the server keeps the share that long (at most 30 days). A server without the route rejects, and the host keeps a memory-only record.
    #[wasm_bindgen(js_name = exportResume)]
    pub async fn export_resume(
        &self,
        r: &[u8],
        device_id: &str,
        with_share: bool,
        minutes: u32,
    ) -> Result<Vec<u8>, JsError> {
        let master = self
            .auth
            .master_key()
            .ok_or_else(|| JsError::new("locked"))?;
        if !with_share {
            return beebeeb_pass::resume::export_resume(master, r, None).map_err(pe);
        }
        // The on-disk record is sealed under (local part, share), never under `r`; see `resumeLocalPart`.
        let local = beebeeb_pass::resume::local_part(r).map_err(pe)?;
        let share =
            beebeeb_pass::resume::share_set(&self.driver, &local[..], device_id, Some(minutes))
                .await
                .map_err(pe)?;
        beebeeb_pass::resume::export_resume(master, &local[..], Some(&share[..])).map_err(pe)
    }

    /// The secret the on-disk record keeps instead of `r` (one-way from `r`; opens nothing without the server share).
    #[wasm_bindgen(js_name = resumeLocalPart)]
    pub fn resume_local_part(&self, r: &[u8]) -> Result<Vec<u8>, JsError> {
        Ok(beebeeb_pass::resume::local_part(r).map_err(pe)?.to_vec())
    }

    /// Unlocks a locked session from a resume blob: opens it with `r` (and the server share when the blob has one), opens the
    /// sealed session and resumes it. Rejects `resume_gone` when the server no longer holds the share, or a 401
    /// (`vault_closed`) when the session ended.
    pub async fn resume(
        &mut self,
        blob: &[u8],
        r: &[u8],
        sealed_session: &[u8],
        device_id: &str,
    ) -> Result<(), JsError> {
        let share = if beebeeb_pass::resume::blob_needs_share(blob) {
            match beebeeb_pass::resume::share_get(&PublicCalls(self.driver.clone()), r, device_id)
                .await
                .map_err(pe)?
            {
                Some(s) => Some(s),
                None => return Err(JsError::new("resume_gone")),
            }
        } else {
            None
        };
        let master = beebeeb_pass::resume::open_resume(blob, r, share.as_ref().map(|s| &s[..]))
            .map_err(pe)?;
        let token =
            beebeeb_pass::persist::open_session(&master, device_id, sealed_session).map_err(pe)?;
        let res = lock::resume(&mut self.auth, &master, &token, Proof::Platform).await;
        if lock::lock_state(&self.auth) == LockState::VaultClosed {
            self.client = crate::session::new_client_for(&self.driver);
        }
        res.map_err(pe)
    }

    /// Asks the server to forget the share (best effort, while unlocked).
    #[wasm_bindgen(js_name = resumeRemove)]
    pub async fn resume_remove(&self, device_id: &str) -> Result<(), JsError> {
        beebeeb_pass::resume::share_remove(&self.driver, device_id)
            .await
            .map_err(pe)
    }
}
