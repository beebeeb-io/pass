//! Delete a whole vault this account owns, with every item in it: here and on Beebeeb (every device of the
//! account), or in the offline store. The rules (owner only, never the last owned vault) are core's
//! [`beebeeb_pass::vault_delete`]; a refusal comes back as `Failed` with its code (`not_owner`, `last_vault`,
//! `vault_not_found`, or
//! `key_entry_protected` for the vault with the Beebeeb Pass entry) and nothing is deleted.

use beebeeb_pass::vault_delete::{DeleteVaultError, delete_owned_vault};

use crate::session::{Inner, PassSession, uuid};
use crate::{PassFfiError, block_on};

#[uniffi::export]
impl PassSession {
    /// Deletes `vault_id` and all its items for good. Owner only, and not the last vault the account owns.
    pub fn delete_owned_vault(&self, vault_id: String) -> Result<(), PassFfiError> {
        let id = uuid(&vault_id)?;
        let mut g = self.g();
        let g = &mut *g;
        let root = Inner::root_in(&g.auth, &g.local)?;
        match block_on(delete_owned_vault(&mut g.client, root, &id)) {
            Ok(()) => Ok(()),
            Err(DeleteVaultError::Refused(r)) => Err(PassFfiError::msg(r.code())),
            Err(DeleteVaultError::Pass(e)) => Err(crate::key_entry::ffi_err(e)),
        }
    }
}
