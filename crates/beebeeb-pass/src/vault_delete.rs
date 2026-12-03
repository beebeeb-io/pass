//! Deleting a whole vault, with the rules every client applies before it asks the server.
//!
//! Only the owner deletes a vault (the server refuses anyone else; a member leaves instead), and an account
//! keeps at least one vault of its own, so there is always somewhere to save a new item. The server's
//! `DELETE /vaults/{id}` takes the vault's list revision and removes every item, share and attachment of the
//! vault with it, so no item has to be deleted first. An offline store does the same in one write.

use beebeeb_core::product_keys::ProductKey;
use uuid::Uuid;

use crate::api::{PassTransport, Role};
use crate::cache::PassCache;
use crate::error::{PassError, TransportError};
use crate::sync::{SyncClient, VaultInfo};

/// Why a vault may not be deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteRefusal {
    /// The account does not list the vault (deleted elsewhere, or never there).
    NotFound,
    /// The vault is shared with this account; only its owner deletes it.
    NotOwner,
    /// It is the only vault this account owns.
    LastVault,
}

impl DeleteRefusal {
    /// Stable code for the hosts.
    pub fn code(self) -> &'static str {
        match self {
            DeleteRefusal::NotFound => "vault_not_found",
            DeleteRefusal::NotOwner => "not_owner",
            DeleteRefusal::LastVault => "last_vault",
        }
    }
}

/// A refusal before anything was sent, or the failure of the delete itself.
#[derive(Debug)]
pub enum DeleteVaultError {
    Refused(DeleteRefusal),
    Pass(PassError),
}

impl From<PassError> for DeleteVaultError {
    fn from(e: PassError) -> Self {
        DeleteVaultError::Pass(e)
    }
}

/// Whether `id` may be deleted given the account's vault list; on yes, the list revision to delete at.
pub fn may_delete(vaults: &[VaultInfo], id: &Uuid) -> Result<u64, DeleteRefusal> {
    let v = vaults
        .iter()
        .find(|v| v.id == *id)
        .ok_or(DeleteRefusal::NotFound)?;
    if v.role != Role::Owner {
        return Err(DeleteRefusal::NotOwner);
    }
    if vaults.iter().filter(|v| v.role == Role::Owner).count() < 2 {
        return Err(DeleteRefusal::LastVault);
    }
    Ok(v.revision)
}

/// Lists the vaults afresh, checks [`may_delete`] and deletes the vault with all its items, here and on the
/// server (so on every device of the account). A revision conflict (the vault was renamed meanwhile) is
/// retried once on the new list; after that it comes back as the error. On success the vault's key and cached
/// items are gone from this client.
pub async fn delete_owned_vault<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    pass_root: &ProductKey,
    id: &Uuid,
) -> Result<(), DeleteVaultError> {
    let mut tries = 0;
    loop {
        let listed = client.list_vaults(pass_root).await?;
        let revision = may_delete(&listed, id).map_err(DeleteVaultError::Refused)?;
        match client.delete_vault(id, revision).await {
            Err(PassError::Transport(TransportError::Conflict { .. })) if tries == 0 => tries += 1,
            r => return r.map_err(DeleteVaultError::Pass),
        }
    }
}
