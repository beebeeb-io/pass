//! An empty second "Personal" vault left by a first vault made twice goes by itself. The rules are core's
//! [`beebeeb_pass::twin::drop_empty_twin`]; a doubt keeps both and answers `nil`.

use beebeeb_pass::twin;

use crate::session::PassSession;
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// Drops an empty twin "Personal" vault when there are two, made within seconds, and neither is shared; returns
    /// the id of the vault that went, or `nil` when both stay. Never an error: any doubt keeps both.
    pub fn drop_empty_twin(&self) -> R<Option<String>> {
        let mut g = self.g();
        if g.is_local() {
            return Ok(None);
        }
        let g = &mut *g;
        Ok(block_on(twin::drop_empty_twin(&mut g.client, &g.auth))
            .ok()
            .flatten()
            .map(|id| id.to_string()))
    }
}
