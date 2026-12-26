//! The key entry ("Beebeeb Pass", epic Interfaces "Key entry"): `ensure_key_entry` and `key_entry` on
//! `PassSession`, plus the error mapping of its guards. The crate does the work (`beebeeb_pass::upgrade`).

use beebeeb_pass::api::Role;
use beebeeb_pass::entry_move::{MOVE_BY_ITSELF, seal_open_entries, settle_entry};
use beebeeb_pass::local::LocalRootFile;
use beebeeb_pass::model::{
    KEY_ENTRY_NOT_YOURS, KEY_ENTRY_OPEN, KEY_ENTRY_PROTECTED, KeyEntryUpdate,
};
use beebeeb_pass::travel::{TRAVEL_MODE, refuse_travelling};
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
    /// It has no 12 words of its own, but some that are locked with another master key.
    pub locked: bool,
    /// Unix ms the entry was made.
    pub created: i64,
    /// How many entries this call stored again in their own envelope first (0 from `key_entry`): the list is to be read
    /// again when it is above 0.
    pub moved: u32,
}

fn info(s: &KeyEntryState, moved: u32) -> KeyEntryInfo {
    KeyEntryInfo {
        vault_id: s.vault.to_string(),
        item_id: s.id.to_string(),
        has_words: s.summary.has_words,
        has_account: s.summary.has_account,
        locked: s.summary.locked,
        created: s.summary.created_ms,
        moved,
    }
}

/// The guard codes reach the host bare: `key_entry_protected`, `key_entry_not_yours`, `key_entry_open`, `travel_mode`, and
/// `MasterKeyMismatch` for words of another key.
pub(crate) fn ffi_err(e: PassError) -> PassFfiError {
    match e {
        PassError::Auth(c)
            if [
                KEY_ENTRY_PROTECTED,
                KEY_ENTRY_NOT_YOURS,
                KEY_ENTRY_OPEN,
                TRAVEL_MODE,
            ]
            .contains(&c.as_str()) =>
        {
            PassFfiError::msg(c)
        }
        PassError::Auth(c) if c == MASTER_KEY_MISMATCH => PassFfiError::MasterKeyMismatch,
        e => e.into(),
    }
}

/// The vaults this root owns, in list order (never a received one).
fn owned(g: &mut Inner) -> R<Vec<Uuid>> {
    let root = Inner::root_in(&g.auth, &g.local)?;
    let vaults = block_on(g.client.list_vaults_live(root))?;
    Ok(vaults
        .into_iter()
        .filter(|v| v.role == Role::Owner)
        .map(|v| v.id)
        .collect())
}

/// Before a save of `item`: an entry that was not looked at yet is written in its own envelope first. `Some`: its new revision.
pub(crate) fn settle(g: &mut Inner, vault: &Uuid, item: &Uuid) -> R<Option<u64>> {
    let auth = (!g.is_local()).then_some(&g.auth);
    let Ok(root) = Inner::root_in(&g.auth, &g.local) else {
        return Ok(None); // locked: the save itself says so
    };
    block_on(settle_entry(auth, &mut g.client, root, vault, item)).map_err(ffi_err)
}

#[uniffi::export]
impl PassSession {
    /// Writes the key entry, or completes it: in local mode the words come from this vault's phrase seal; else
    /// `words` are written once they open the open master key (`master_key_mismatch`, nothing written); else the
    /// entry keeps the words it has. `account_password` is only for an account password Pass generated, never one the
    /// person typed (Guus 12-22); `None` keeps what the entry has, unless the entry was another account's. Never in a
    /// vault with members or a received one. In an account it fails with `travel_mode`, nothing written, while travel mode
    /// is on (the entry may be in a hidden vault), and with the failure when that is not known.
    /// Before all that, also in travel mode, every own entry that is not yet stored in its own envelope is; one that did not
    /// work is no error of this call and is tried at the next one.
    /// Idempotent: no write when nothing changes.
    pub fn ensure_key_entry(
        &self,
        words: Option<String>,
        account_password: Option<String>,
    ) -> R<KeyEntryInfo> {
        let mut g = self.g();
        let g = &mut *g;
        let local_mode = g.is_local();
        let mut vaults = owned(g)?;
        let mut moved = 0;
        if MOVE_BY_ITSELF {
            let root = Inner::root_in(&g.auth, &g.local)?;
            let auth = (!local_mode).then_some(&g.auth);
            let client = &mut g.client;
            moved = block_on(seal_open_entries(auth, client, root, &vaults, true))
                .done
                .len() as u32;
        }
        if !local_mode {
            block_on(refuse_travelling(&g.auth, TRAVEL_MODE)).map_err(ffi_err)?;
        }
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
        Ok(info(&state, moved))
    }

    /// The key entry of this session's own vaults, if any (no write).
    pub fn key_entry(&self) -> R<Option<KeyEntryInfo>> {
        let mut g = self.g();
        let g = &mut *g;
        let vaults = owned(g)?;
        let found = block_on(up::find_key_entry(&mut g.client, &vaults))?;
        Ok(found.and_then(|f| {
            let summary = beebeeb_pass::model::KeyEntrySummary::of(&f.item)?;
            let state = KeyEntryState {
                vault: f.vault,
                id: f.id,
                summary,
                written: false,
            };
            Some(info(&state, 0))
        }))
    }
}
