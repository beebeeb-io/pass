//! Core-track stubs (c1 no-confirm-3, c2 account entry, c3 key proof, c5 export). Each returns
//! "not implemented" until its task fills it in; the task then moves the method next to its real home.

use std::sync::Arc;

use beebeeb_pass::auth::prove_phrase_for_email;

use crate::account::PassSignUp;
use crate::driver::{HttpFetch, NativeDriver};
use crate::local::LocalCreate;
use crate::session::PassSession;
use crate::{block_on, PassFfiError};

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
///
/// `fetch` is the host's HTTP (it adds the API base URL, so `api_base` of the epic's sketch is not a
/// parameter: this crate has no HTTP client of its own). Needs no session; stores and seals nothing.
#[uniffi::export]
pub fn prove_master_key(fetch: Arc<dyn HttpFetch>, email: String, words: Vec<String>) -> R<()> {
    let phrase = zeroize::Zeroizing::new(words.join(" "));
    let driver = NativeDriver::new(fetch);
    match block_on(prove_phrase_for_email(&driver, &email, &phrase)) {
        Err(beebeeb_pass::PassError::Auth(c)) if c == "wrong_words" => {
            Err(PassFfiError::MasterKeyMismatch)
        }
        r => Ok(r?),
    }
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
    pub fn create_account(&self, _email: String, _password: String, _email_code: String) -> R<()> {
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
