//! Core-track stubs (c1 no-confirm-3, c2 account entry, c3 key proof, c5 export). Each returns
//! "not implemented" until its task fills it in; the task then moves the method next to its real home.

use crate::local::LocalCreate;
use crate::account::PassSignUp;
use crate::session::PassSession;
use crate::PassFfiError;

type R<T> = Result<T, PassFfiError>;

/// The account entry a local vault holds (c2). Never holds the master key or an unwrapped secret.
#[derive(uniffi::Record)]
pub struct AccountEntry {
    pub email: String,
    pub api_base: String,
    pub user_id: String,
    pub created_ms: i64,
}

/// c3: proves the words are the master key of the account `email` on `api_base`.
/// Fails with `PassFfiError::MasterKeyMismatch` when they are not.
#[uniffi::export]
pub fn prove_master_key(_api_base: String, _email: String, _words: Vec<String>) -> R<()> {
    Err(PassFfiError::not_implemented("prove_master_key"))
}

#[uniffi::export]
impl LocalCreate {
    /// c1: replaces the confirm-3 requirement.
    pub fn acknowledge_saved(&self) -> R<()> {
        Err(PassFfiError::not_implemented("acknowledge_saved"))
    }
}

#[uniffi::export]
impl PassSignUp {
    /// c1: replaces the confirm-3 requirement.
    pub fn acknowledge_saved(&self) -> R<()> {
        Err(PassFfiError::not_implemented("acknowledge_saved"))
    }
}

#[uniffi::export]
impl PassSession {
    /// c2: creates the account on the local master key and writes the account entry.
    pub fn create_account(
        &self,
        _email: String,
        _password: String,
        _email_code: String,
    ) -> R<()> {
        Err(PassFfiError::not_implemented("create_account"))
    }

    /// c2: the account entry of this vault, if any.
    pub fn account_entry(&self) -> R<Option<AccountEntry>> {
        Err(PassFfiError::not_implemented("account_entry"))
    }

    /// c5: Credential Exchange (FIDO CXF JSON) of the vaults.
    pub fn export_cxf(&self, _vault_ids: Vec<String>) -> R<Vec<u8>> {
        Err(PassFfiError::not_implemented("export_cxf"))
    }

    /// c6: export in local mode (no account, no step-up).
    pub fn export_local(&self, _vault_ids: Vec<String>, _format: String) -> R<Vec<u8>> {
        Err(PassFfiError::not_implemented("export_local"))
    }
}
