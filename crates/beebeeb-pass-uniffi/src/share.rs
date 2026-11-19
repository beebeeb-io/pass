//! Vault and item sharing. Mirrors wasm `share.rs`; JSON out.

use beebeeb_pass::api::Role;
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::share;

use crate::session::{PassSession, json, uuid};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

fn role(s: &str) -> R<Role> {
    serde_json::from_value(serde_json::Value::String(s.to_string()))
        .map_err(|_| PassFfiError::msg("role must be owner, manager, editor or viewer"))
}

#[uniffi::export]
impl PassSession {
    /// JSON `[{user_id, email, role}]`.
    pub fn members(&self, vault_id: String) -> R<String> {
        json(&block_on(share::members(&self.g().auth, &uuid(&vault_id)?))?)
    }

    pub fn invite(&self, vault_id: String, email: String, role_name: String) -> R<()> {
        Ok(block_on(share::invite(&self.g().auth, &uuid(&vault_id)?, &email, role(&role_name)?))?)
    }

    /// JSON `[{id, vault_id, vault_name, role, inviter_email, status}]`.
    pub fn invites(&self) -> R<String> {
        json(&block_on(share::invites(&self.g().auth))?)
    }

    pub fn vault_invites(&self, vault_id: String) -> R<String> {
        json(&block_on(share::vault_invites(&self.g().auth, &uuid(&vault_id)?))?)
    }

    pub fn accept_invite(&self, id: String) -> R<()> {
        Ok(block_on(share::accept_invite(&self.g().auth, &id))?)
    }

    pub fn approve_invite(&self, vault_id: String, invite_id: String) -> R<()> {
        let mut g = self.g();
        let g = &mut *g;
        Ok(block_on(share::approve_invite(&g.auth, &mut g.client, &uuid(&vault_id)?, &invite_id))?)
    }

    pub fn finish_invite(&self, invite_id: String) -> R<()> {
        let mut g = self.g();
        let g = &mut *g;
        Ok(block_on(share::finish_invite(&g.auth, &mut g.client, &invite_id))?)
    }

    /// Safety number, the same on both sides.
    pub fn fingerprint(&self, user_id: String) -> R<String> {
        Ok(block_on(share::fingerprint(&self.g().auth, &user_id))?)
    }

    pub fn set_role(&self, vault_id: String, user_id: String, role_name: String) -> R<()> {
        Ok(block_on(share::set_role(&self.g().auth, &uuid(&vault_id)?, &user_id, role(&role_name)?))?)
    }

    pub fn remove_member(&self, vault_id: String, user_id: String) -> R<()> {
        Ok(block_on(share::remove_member(&self.g().auth, &uuid(&vault_id)?, &user_id))?)
    }

    pub fn transfer_ownership(&self, vault_id: String, user_id: String) -> R<()> {
        Ok(block_on(share::transfer_ownership(&self.g().auth, &uuid(&vault_id)?, &user_id))?)
    }

    pub fn leave_vault(&self, vault_id: String) -> R<()> {
        Ok(block_on(share::leave_vault(&self.g().auth, &uuid(&vault_id)?))?)
    }

    pub fn share_item(&self, vault_id: String, item_id: String, email: String, role_name: String) -> R<()> {
        let (vid, iid) = (uuid(&vault_id)?, uuid(&item_id)?);
        let role = role(&role_name)?;
        let mut g = self.g();
        let g = &mut *g;
        // Same as wasm: learn the item key by re-pulling the vault from revision 0.
        if g.client.item_key(&vid, &iid).is_none() {
            g.client.cache_mut().set_vault_revision(&vid, 0)?;
            block_on(g.client.pull(&vid))?;
        }
        Ok(block_on(share::share_item(&g.auth, &mut g.client, &vid, &iid, &email, role))?)
    }

    pub fn shared_items(&self) -> R<String> {
        json(&block_on(share::shared_items(&self.g().auth))?)
    }

    /// JSON `{id, item}`.
    pub fn open_shared_item(&self, share_id: String) -> R<String> {
        let (id, item) = block_on(share::open_shared_item(&self.g().auth, &share_id))?;
        json(&serde_json::json!({"id": id, "item": item}))
    }
}
