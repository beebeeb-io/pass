//! Synced last use of a login. Mirrors the core `usage` module.

use std::collections::HashMap;

use crate::session::{PassSession, uuid};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// Records that `key` (host or host+path, as SiteMatch builds it) was used for the item at `at_ms`.
    /// Sealed with the vault key, outside item history; the newest time per key wins across devices.
    pub fn record_use(&self, vault_id: String, item_id: String, key: String, at_ms: i64) -> R<()> {
        let mut g = self.g();
        block_on(
            g.client
                .record_use(&uuid(&vault_id)?, &item_id, &key, at_ms),
        )?;
        Ok(())
    }

    /// Item id, then key, then last-used ms.
    pub fn last_used(&self, vault_id: String) -> R<HashMap<String, HashMap<String, i64>>> {
        let mut g = self.g();
        let m = block_on(g.client.last_used(&uuid(&vault_id)?))?;
        Ok(m.into_iter()
            .map(|(i, k)| (i, k.into_iter().collect()))
            .collect())
    }
}
