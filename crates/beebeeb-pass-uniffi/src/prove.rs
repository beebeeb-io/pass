//! Core-track stubs (c1 no-confirm-3, c2 account entry, c3 key proof, c5 export). Each returns
//! "not implemented" until its task fills it in; the task then moves the method next to its real home.

use crate::PassFfiError;
use crate::session::PassSession;

type R<T> = Result<T, PassFfiError>;

/// The account entry a local vault holds (c2). Never holds the master key or an unwrapped secret.
#[derive(uniffi::Record)]
pub struct AccountEntry {
    pub email: String,
    pub api_base: String,
    pub user_id: String,
    pub created_ms: i64,
}

#[uniffi::export]
impl PassSession {
    /// c6: export in local mode (no account, no step-up).
    pub fn export_local(&self, _vault_ids: Vec<String>, _format: String) -> R<Vec<u8>> {
        Err(PassFfiError::not_implemented("export_local"))
    }
}
