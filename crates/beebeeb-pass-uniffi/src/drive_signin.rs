//! "Continue as" with the Beebeeb Drive account on the phone (pass-drive-signin).
//! Wave-0 stubs: signatures only, every body answers "not_built". Task 03 fills them.

use std::sync::Arc;

use crate::driver::HttpFetch;
use crate::session::PassSession;
use crate::PassFfiError;

type R<T> = Result<T, PassFfiError>;

/// What `continue_as` ends in.
#[derive(uniffi::Enum, Debug, PartialEq, Eq)]
pub enum ContinueResult {
    SignedIn,
    NotEnabled,
}

/// The email of the account the host (Drive) token belongs to (GET /v1/auth/me).
#[uniffi::export]
pub fn drive_account_email(host_fetch: Arc<dyn HttpFetch>, host_token: String) -> R<String> {
    let _ = (host_fetch, host_token);
    Err(PassFfiError::msg("not_built"))
}

#[uniffi::export]
impl PassSession {
    /// Mints Pass's own session from the host's, then unlocks with the master key and proves it.
    pub fn continue_as(
        &self,
        host_fetch: Arc<dyn HttpFetch>,
        host_token: String,
        master_key: Vec<u8>,
        device_name: String,
    ) -> R<ContinueResult> {
        let _ = (host_fetch, host_token, master_key, device_name);
        Err(PassFfiError::msg("not_built"))
    }
}
