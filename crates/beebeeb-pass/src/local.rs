//! Local-store root: password, device secrets and recovery phrase seals (po-03). Interfaces only.
use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::ProductKey;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::PassError;
use crate::store::LocalBackend;

pub const ROOT_FILE: &str = "root.json";
pub const PASSWORD_CREDENTIAL: &str = "password";

fn nyb<T>() -> Result<T, PassError> {
    Err(PassError::Format("not built yet".into()))
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LocalRootFile {
    pub v: u32,
    pub store_id: Uuid,
    pub created_ms: i64,
    pub phrase_saved: bool,
}

impl LocalRootFile {
    pub async fn load<B: LocalBackend>(_b: &B) -> Result<Option<Self>, PassError> {
        nyb()
    }
    pub async fn save<B: LocalBackend>(&self, _b: &B) -> Result<(), PassError> {
        nyb()
    }
    pub fn has_secret(&self, _credential: &str) -> bool {
        false
    }
    pub fn remove_secret(&mut self, _credential: &str) {}
    pub fn without_device_secrets(&self) -> Self {
        self.clone()
    }
}

pub struct LocalRoot {
    store_id: Uuid,
}

impl LocalRoot {
    pub fn password_check(password: &str) -> beebeeb_core::onboarding::PasswordEvaluation {
        beebeeb_core::onboarding::evaluate_password(
            password,
            &beebeeb_core::onboarding::PasswordPolicy::from_server(0),
        )
    }
    pub fn create(_password: &str, _now_ms: i64) -> Result<(LocalRoot, LocalRootFile), PassError> {
        nyb()
    }
    pub fn open_password(_f: &LocalRootFile, _password: &str) -> Result<LocalRoot, PassError> {
        nyb()
    }
    pub fn open_secret(
        _f: &LocalRootFile,
        _credential: &str,
        _secret: &[u8; 32],
    ) -> Result<LocalRoot, PassError> {
        nyb()
    }
    pub fn open_phrase(_f: &LocalRootFile, _phrase: &str) -> Result<LocalRoot, PassError> {
        nyb()
    }
    pub fn set_password(&self, _f: &mut LocalRootFile, _password: &str) -> Result<(), PassError> {
        nyb()
    }
    pub fn add_secret(
        &self,
        _f: &mut LocalRootFile,
        _credential: &str,
        _secret: &[u8; 32],
    ) -> Result<(), PassError> {
        nyb()
    }
    pub fn phrase(&self, _f: &LocalRootFile) -> Result<Zeroizing<String>, PassError> {
        nyb()
    }
    pub fn pass_root(&self) -> &ProductKey {
        unimplemented!("not built yet")
    }
    pub fn master(&self) -> &MasterKey {
        unimplemented!("not built yet")
    }
    pub fn store_id(&self) -> Uuid {
        self.store_id
    }
}
