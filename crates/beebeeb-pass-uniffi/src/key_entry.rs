//! The key entry ("Beebeeb Pass", epic Interfaces "Key entry"): `ensure_key_entry` and `key_entry` on
//! `PassSession`, plus the error mapping of its guards. The crate does the work (`beebeeb_pass::upgrade`).

use beebeeb_pass::api::Role;
use beebeeb_pass::local::LocalRootFile;
use beebeeb_pass::model::{KEY_ENTRY_PROTECTED, KeyEntryUpdate};
use beebeeb_pass::upgrade::{self as up, KeyEntryState, MASTER_KEY_MISMATCH};
use beebeeb_pass::{PassError, share};
use uuid::Uuid;

use crate::local::StorageBackend;
use crate::session::{Inner, PassSession};
use crate::{PassFfiError, block_on, now_ms};

type R<T> = Result<T, PassFfiError>;

/// Where the key entry is and what it holds (never the words themselves).
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct KeyEntryInfo {
    pub vault_id: String,
    pub item_id: String,
    pub has_words: bool,
    pub has_account: bool,
    /// Unix ms the entry was made.
    pub created: i64,
}

fn info(s: &KeyEntryState) -> KeyEntryInfo {
    KeyEntryInfo {
        vault_id: s.vault.to_string(),
        item_id: s.id.to_string(),
        has_words: s.summary.has_words,
        has_account: s.summary.has_account,
        created: s.summary.created_ms,
    }
}

/// The guard codes reach the host bare: `key_entry_protected`, and `MasterKeyMismatch` for words of another key.
pub(crate) fn ffi_err(e: PassError) -> PassFfiError {
    match e {
        PassError::Auth(c) if c == KEY_ENTRY_PROTECTED => PassFfiError::msg(c),
        PassError::Auth(c) if c == MASTER_KEY_MISMATCH => PassFfiError::MasterKeyMismatch,
        e => e.into(),
    }
}

/// The vaults this root owns, in list order (never a received one).
fn owned(g: &mut Inner) -> R<Vec<Uuid>> {
    let root = Inner::root_in(&g.auth, &g.local)?;
    let vaults = block_on(g.client.list_vaults(root))?;
    Ok(vaults
        .into_iter()
        .filter(|v| v.role == Role::Owner)
        .map(|v| v.id)
        .collect())
}

#[uniffi::export]
impl PassSession {
    /// Writes the key entry, or completes it: in local mode the words come from this vault's phrase seal; else
    /// `words` are written once they open the open master key (`master_key_mismatch`, nothing written); else the
    /// entry keeps the words it has. `account_password` is only for an account password Pass generated, never one the
    /// person typed; `None` keeps what the entry has, unless the entry was another account's. Never in a
    /// vault with members or a received one.
    /// Idempotent: no write when nothing changes.
    pub fn ensure_key_entry(
        &self,
        words: Option<String>,
        account_password: Option<String>,
    ) -> R<KeyEntryInfo> {
        let mut g = self.g();
        let g = &mut *g;
        let mut vaults = owned(g)?;
        let local_mode = g.is_local();
        let mut sealed = None;
        if local_mode {
            let local = g.local.as_ref().ok_or(PassError::Locked)?;
            if let Some(st) = g.storage.clone()
                && let Some(file) = block_on(LocalRootFile::load(&StorageBackend(st)))?
            {
                // An older root without a readable seal falls back to the offered words.
                sealed = local.phrase(&file).ok();
            }
        } else {
            g.acct()?;
            let mut free = Vec::with_capacity(vaults.len());
            for v in vaults {
                if !block_on(share::has_others(&g.auth, &v))? {
                    free.push(v);
                }
            }
            vaults = free;
        }
        let identity = if local_mode {
            None
        } else {
            // Best effort: an older server or a dropped connection leaves the account fields as they are.
            block_on(share::own_identity(&g.auth)).ok()
        };
        let master = match g.local.as_ref() {
            Some(l) => l.master(),
            None => g.auth.master_key().ok_or(PassError::Locked)?,
        };
        let fields = KeyEntryUpdate {
            words: None,
            email: identity.as_ref().map(|(_, e)| e.as_str()),
            password: account_password.as_deref(),
            api_base: None,
            user_id: identity.as_ref().map(|(u, _)| u.as_str()),
        };
        let state = block_on(up::ensure_key_entry(
            &mut g.client,
            &vaults,
            master,
            sealed.as_ref().map(|w| w.as_str()),
            words.as_deref(),
            fields,
            now_ms(),
        ))
        .map_err(ffi_err)?;
        Ok(info(&state))
    }

    /// The key entry of this session's own vaults, if any (no write).
    pub fn key_entry(&self) -> R<Option<KeyEntryInfo>> {
        let mut g = self.g();
        let g = &mut *g;
        let vaults = owned(g)?;
        let found = block_on(up::find_key_entry(&mut g.client, &vaults))?;
        Ok(found.and_then(|f| {
            let summary = beebeeb_pass::model::KeyEntrySummary::of(&f.item)?;
            Some(info(&KeyEntryState {
                vault: f.vault,
                id: f.id,
                summary,
                written: false,
            }))
        }))
    }
}
