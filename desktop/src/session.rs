//! The signed-in side: sign-in, unlock, sync and the offline copy, over `beebeeb-pass`.
//!
//! `Session` owns the `AuthSession` (OPAQUE sign-in through core), the `SyncClient` and the keys. Every method
//! blocks, so the app calls them from a worker thread. The offline copy (`Snapshot`) is ciphertext only: the
//! server's own vault rows and re-sealed item envelopes, readable again with the master key and nothing else.

use std::path::Path;

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::api::{PassTransport, Role, VaultRow, b64, unb64};
use beebeeb_pass::auth::{AuthSession, SignInOutcome};
use beebeeb_pass::cache::{CachedItem, MemoryCache, PassCache};
use beebeeb_pass::envelope::{decrypt_item, unwrap_vault_key};
use beebeeb_pass::error::{PassError, TransportError};
use beebeeb_pass::http::HttpTransport;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, VaultMeta};
use beebeeb_pass::sync::SyncClient;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::keybag::write_atomic;
use crate::net::{Net, block_on};
use crate::store::OpenVault;

const SNAPSHOT: &str = "cache.json";
const PERSONAL: &str = "Personal";

type Client = SyncClient<HttpTransport<Net>, MemoryCache>;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct SnapItem {
    pub id: Uuid,
    pub revision: u64,
    pub ciphertext: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct SnapVault {
    pub row: VaultRow,
    /// The vault's item revision when the copy was taken.
    pub revision: u64,
    pub items: Vec<SnapItem>,
}

/// The offline copy: envelopes as the server holds them, no plaintext and no key.
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Snapshot {
    pub vaults: Vec<SnapVault>,
}

impl Snapshot {
    pub fn load(dir: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(dir.join(SNAPSHOT)).ok()?).ok()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        write_atomic(&dir.join(SNAPSHOT), &serde_json::to_vec(self).map_err(std::io::Error::other)?)
    }

    pub fn erase(dir: &Path) {
        let _ = std::fs::remove_file(dir.join(SNAPSHOT));
    }
}

pub struct Session {
    net: Net,
    pub(crate) auth: AuthSession<Net>,
    pub(crate) sync: Client,
    rows: Vec<VaultRow>,
}

fn new_client(net: &Net) -> Client {
    SyncClient::new(HttpTransport(net.clone()), MemoryCache::new(), MergePolicy::LastWriterWins)
}

/// Is this the network being away (as opposed to the server refusing)?
pub fn is_offline(e: &PassError) -> bool {
    matches!(e, PassError::Transport(TransportError::Network(_)))
}

/// Did the server reject the session token?
pub fn is_unauthorized(e: &PassError) -> bool {
    matches!(e, PassError::Transport(TransportError::Http { status: 401, .. }))
}

impl Session {
    pub fn new(net: Net) -> Self {
        Self { auth: AuthSession::new(net.clone()), sync: new_client(&net), net, rows: Vec::new() }
    }

    /// The signed-in session, for the account calls (devices, sessions, step-up).
    pub fn auth(&self) -> &AuthSession<Net> {
        &self.auth
    }

    pub fn sign_in(&mut self, email: &str, password: &str) -> Result<SignInOutcome, PassError> {
        block_on(self.auth.sign_in(email, password))
    }

    pub fn second_factor(&mut self, code: &str) -> Result<(), PassError> {
        block_on(self.auth.verify_second_factor(code))
    }

    /// Use a token from the keybag instead of signing in again.
    pub fn adopt_session(&mut self, token: &str) {
        self.auth.adopt_session(token);
    }

    /// The current session token, to seal into the keybag.
    pub fn token(&self) -> Option<String> {
        self.net.token()
    }

    pub fn unlock(&mut self, master: &MasterKey) -> Result<(), PassError> {
        self.auth.unlock(master)
    }

    /// Drop every key and every plaintext item; the sign-in stays.
    pub fn lock(&mut self) {
        beebeeb_pass::lock::lock(&mut self.auth);
        self.sync.lock();
        self.sync = new_client(&self.net);
        self.rows.clear();
    }

    /// Unlock with the PIN: the server counts the tries. `Ok(Err(..))` is a wrong or exhausted PIN.
    pub fn pin_unlock(
        &self,
        record: &beebeeb_pass::pin::PinRecord,
        pin: &str,
        device_id: &str,
    ) -> Result<Result<MasterKey, beebeeb_pass::pin::PinFailure>, PassError> {
        block_on(beebeeb_pass::pin::pin_unlock(self.auth.driver(), record, pin, device_id))
    }

    /// Set a PIN: the server keeps a share, the record stays on this PC.
    pub fn pin_set(&self, master: &MasterKey, pin: &str, device_id: &str) -> Result<beebeeb_pass::pin::PinRecord, PassError> {
        block_on(beebeeb_pass::pin::pin_set(self.auth.driver(), master, pin, device_id))
    }

    pub fn sign_out(&mut self) {
        self.lock();
        // Revokes the session on the server (best effort), then forgets it here.
        block_on(self.auth.sign_out_remote());
    }

    /// Pull the server's vaults (creating "Personal" on a new account) and show the first one you own.
    pub fn load_online(&mut self) -> Result<(OpenVault, Snapshot), PassError> {
        let mut list = block_on(self.sync.transport().list_vaults())?;
        if !list.vaults.iter().any(|r| r.role == Role::Owner) {
            let root = self.auth.pass_root()?;
            block_on(self.sync.create_new_vault(root, &VaultMeta { name: PERSONAL.into(), icon: String::new(), color: String::new() }))?;
            list = block_on(self.sync.transport().list_vaults())?;
        }
        for row in &list.vaults {
            let key = unwrap_vault_key(self.auth.pass_root()?, &row.id, &unb64(&row.wrapped_key)?)?;
            self.sync.add_vault_key(row.id, key);
            block_on(self.sync.pull(&row.id))?;
        }
        self.rows = list.vaults;
        self.current(true)
    }

    /// Rebuild from the offline copy: nothing goes over the network. The client is built around a cache filled
    /// from the copy, so a later online pull only fetches what changed since.
    pub fn load_offline(&mut self, snap: &Snapshot) -> Result<(OpenVault, Snapshot), PassError> {
        let mut cache = MemoryCache::new();
        let mut keys = Vec::new();
        let mut rows = Vec::new();
        for v in &snap.vaults {
            let key = unwrap_vault_key(self.auth.pass_root()?, &v.row.id, &unb64(&v.row.wrapped_key)?)?;
            for it in &v.items {
                let item = decrypt_item(&key, &v.row.id, &it.id, &unb64(&it.ciphertext)?)?;
                cache.put_item(&v.row.id, &it.id, CachedItem { revision: it.revision, item })?;
            }
            cache.set_vault_revision(&v.row.id, v.revision)?;
            keys.push((v.row.id, key));
            rows.push(v.row.clone());
        }
        self.sync = SyncClient::new(HttpTransport(self.net.clone()), cache, MergePolicy::LastWriterWins);
        for (id, key) in keys {
            self.sync.add_vault_key(id, key);
        }
        self.rows = rows;
        self.current(false)
    }

    /// The vault the screens show: the first one this account owns.
    fn view(&self, online: bool) -> Result<OpenVault, PassError> {
        let row = self.rows.iter().find(|r| r.role == Role::Owner).ok_or(PassError::Format("no vault".into()))?;
        let meta = self.sync.open_vault_meta(&row.id, &row.encrypted_meta)?;
        let items = self.sync.cache().list_items(&row.id)?.into_iter().map(|(id, c)| (id, c.item)).collect();
        Ok(OpenVault::new(meta.name, row.id, items, online))
    }

    fn snapshot(&self) -> Result<Snapshot, PassError> {
        let mut vaults = Vec::new();
        for row in &self.rows {
            let mut items = Vec::new();
            for (id, c) in self.sync.cache().list_items(&row.id)? {
                items.push(SnapItem { id, revision: c.revision, ciphertext: b64(&self.sync.seal_item(&row.id, &id, &c.item)?) });
            }
            vaults.push(SnapVault { row: row.clone(), revision: self.sync.cache().vault_revision(&row.id)?, items });
        }
        Ok(Snapshot { vaults })
    }

    /// The vault the screens show, and the offline copy of everything, from what is in memory now.
    pub fn current(&self, online: bool) -> Result<(OpenVault, Snapshot), PassError> {
        Ok((self.view(online)?, self.snapshot()?))
    }

    /// Save one item to the server, merging field by field on a conflict. Call `current` for the new state.
    pub fn put(&mut self, vault: &Uuid, id: Uuid, item: Item) -> Result<(), PassError> {
        block_on(self.sync.save_item(vault, &id, item)).map(|_| ())
    }

    /// The sign-in and the sync client, for the crate's sharing and Send calls (`flow::share`, `flow::send`).
    pub fn with_parts<R>(&mut self, f: impl FnOnce(&AuthSession<Net>, &mut Client) -> R) -> R {
        f(&self.auth, &mut self.sync)
    }

    pub fn remove(&mut self, vault: &Uuid, id: &Uuid) -> Result<(), PassError> {
        block_on(self.sync.delete_item(vault, id)).map(|_| ())
    }

    #[cfg(test)]
    pub fn is_unlocked(&self) -> bool {
        self.auth.is_unlocked()
    }
}
