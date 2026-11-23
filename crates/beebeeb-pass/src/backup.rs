//! Local-store backup file (po-13). Interfaces only.
use uuid::Uuid;

use crate::error::PassError;
use crate::local::LocalRootFile;
use crate::store::LocalBackend;

pub const BACKUP_V: u32 = 1;
pub const BACKUP_EXT: &str = "bbpass-backup";

pub struct BackupInfo {
    pub created_ms: i64,
    pub store_id: Uuid,
    pub vaults: usize,
    pub items: usize,
    pub attachments: usize,
}

/// ZIP (stored), ciphertext only, device seals stripped.
pub async fn backup_write<B: LocalBackend>(
    _backend: &B,
    _now_ms: i64,
) -> Result<Vec<u8>, PassError> {
    Err(PassError::Format("not built yet".into()))
}
pub fn backup_peek(_bytes: &[u8]) -> Result<BackupInfo, PassError> {
    Err(PassError::Format("not built yet".into()))
}
/// Refuses a non-empty backend.
pub async fn backup_restore<B: LocalBackend>(
    _bytes: &[u8],
    _into: &B,
) -> Result<LocalRootFile, PassError> {
    Err(PassError::Format("not built yet".into()))
}
