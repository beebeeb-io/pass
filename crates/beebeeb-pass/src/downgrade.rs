//! Account to local downgrade (po-12). Interfaces only.
use beebeeb_core::product_keys::ProductKey;
use uuid::Uuid;

use crate::api::PassTransport;
use crate::cache::PassCache;
use crate::error::PassError;
use crate::local::LocalRoot;
use crate::store::{LocalBackend, LocalTransport};
use crate::sync::SyncClient;
use crate::upgrade::{PlanVault, Progress, VerifyReport};

pub struct DowngradePlan {
    pub vaults: Vec<PlanVault>,
    pub skipped_shared: Vec<(Uuid, String)>,
}

pub async fn plan<R: PassTransport, RC: PassCache>(
    _remote: &mut SyncClient<R, RC>,
    _account_root: &ProductKey,
) -> Result<DowngradePlan, PassError> {
    Err(PassError::Format("not built yet".into()))
}

pub async fn run<R: PassTransport, RC: PassCache, B: LocalBackend>(
    _remote: &mut SyncClient<R, RC>,
    _account_root: &ProductKey,
    _local: &LocalTransport<B>,
    _new_root: &LocalRoot,
    _vaults: &[Uuid],
    _progress: &mut dyn FnMut(Progress),
) -> Result<VerifyReport, PassError> {
    Err(PassError::Format("not built yet".into()))
}
