//! Synced last use (c4 fills this in). Stubs only: they return "not implemented".

use std::collections::HashMap;

use crate::PassFfiError;
use crate::session::PassSession;

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// Records that `key` (host or host+path, as SiteMatch builds it) was used for the item at `at_ms`.
    pub fn record_use(
        &self,
        _vault_id: String,
        _item_id: String,
        _key: String,
        _at_ms: i64,
    ) -> R<()> {
        Err(PassFfiError::not_implemented("record_use"))
    }

    /// Item id, then key, then last-used ms.
    pub fn last_used(&self, _vault_id: String) -> R<HashMap<String, HashMap<String, i64>>> {
        Err(PassFfiError::not_implemented("last_used"))
    }
}
