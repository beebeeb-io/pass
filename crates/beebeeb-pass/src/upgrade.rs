//! Local to account upgrade (po-11). Interfaces only.
use beebeeb_core::product_keys::ProductKey;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::PassTransport;
use crate::cache::PassCache;
use crate::error::PassError;
use crate::sync::{SyncClient, VaultInfo};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Target {
    Separate,
    Merge { into: Uuid },
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum DuplicateRule {
    KeepBoth,
    KeepNewer,
}
pub struct PlanVault {
    pub id: Uuid,
    pub name: String,
    pub items: usize,
    pub passkeys: usize,
    pub totp: usize,
    pub attachments: usize,
    pub attachment_bytes: u64,
    pub history_dropped: usize,
}
pub struct Duplicate {
    pub local_item: Uuid,
    pub account_item: Uuid,
    pub title: String,
    pub local_modified: i64,
    pub account_modified: i64,
}
pub struct UpgradePlan {
    pub vaults: Vec<PlanVault>,
    pub account_vaults: Vec<VaultInfo>,
    pub same_root: bool,
    pub duplicates: Vec<Duplicate>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Journal {}
pub struct Progress {
    pub done: u64,
    pub total: u64,
}
pub struct VerifyReport {
    pub items_ok: usize,
    pub items_total: usize,
    pub attachments_ok: usize,
    pub attachments_total: usize,
    pub mismatches: Vec<Uuid>,
}
pub const JOURNAL_FILE: &str = "upgrade.json";

fn nyb<T>() -> Result<T, PassError> {
    Err(PassError::Format("not built yet".into()))
}

pub async fn plan<L: PassTransport, LC: PassCache, R: PassTransport, RC: PassCache>(
    _local: &mut SyncClient<L, LC>,
    _local_root: &ProductKey,
    _remote: &mut SyncClient<R, RC>,
    _account_root: &ProductKey,
    _target: Option<&Target>,
) -> Result<UpgradePlan, PassError> {
    nyb()
}

#[allow(clippy::too_many_arguments)]
pub async fn run<L: PassTransport, LC: PassCache, R: PassTransport, RC: PassCache>(
    _local: &mut SyncClient<L, LC>,
    _local_root: &ProductKey,
    _remote: &mut SyncClient<R, RC>,
    _account_root: &ProductKey,
    _target: &Target,
    _rule: DuplicateRule,
    _journal: &mut Journal,
    _save: &mut dyn FnMut(&Journal) -> Result<(), PassError>,
    _progress: &mut dyn FnMut(Progress),
) -> Result<(), PassError> {
    nyb()
}

pub async fn verify<L: PassTransport, LC: PassCache, R: PassTransport, RC: PassCache>(
    _local: &mut SyncClient<L, LC>,
    _remote: &mut SyncClient<R, RC>,
    _journal: &mut Journal,
) -> Result<VerifyReport, PassError> {
    nyb()
}
