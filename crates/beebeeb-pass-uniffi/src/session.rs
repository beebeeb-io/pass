//! `PassSession`: the host-facing handle. Holds `pass_root` and the shared `SyncClient` (vault keys,
//! cache, merge policy). Methods are blocking; the mutex serialises calls.

use std::sync::{Arc, Mutex, MutexGuard};

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::auth::{AuthSession, SignInOutcome};
use beebeeb_pass::cache::MemoryCache;
use beebeeb_pass::http::HttpTransport;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, VaultMeta};
use beebeeb_pass::sync::SyncClient;
use uuid::Uuid;

use crate::driver::{HttpFetch, NativeDriver};
use crate::tools::{ImportPreview, parse_import, preview_of};
use crate::{PassFfiError, block_on, now_ms};

pub(crate) type Client = SyncClient<HttpTransport<NativeDriver>, MemoryCache>;
type R<T> = Result<T, PassFfiError>;

pub(crate) fn new_client(driver: &NativeDriver) -> Client {
    SyncClient::new(
        HttpTransport(driver.clone()),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
}
pub(crate) fn uuid(s: &str) -> R<Uuid> {
    Uuid::parse_str(s).map_err(PassFfiError::msg)
}
pub(crate) fn json<T: serde::Serialize>(v: &T) -> R<String> {
    serde_json::to_string(v).map_err(PassFfiError::msg)
}
fn item_from(json: &str) -> R<Item> {
    serde_json::from_str(json).map_err(PassFfiError::msg)
}

#[derive(uniffi::Enum, Debug, PartialEq, Eq)]
pub enum SignInResult {
    SignedIn,
    SecondFactor,
}

#[derive(uniffi::Record)]
pub struct VaultCreated {
    pub id: String,
    pub revision: u64,
}

#[derive(uniffi::Record)]
pub struct SyncResult {
    pub revision: u64,
    pub updated: Vec<String>,
    pub deleted: Vec<String>,
}

#[derive(uniffi::Record)]
pub struct SavedItem {
    /// The item as stored (after any merge), JSON.
    pub item_json: String,
    pub revision: u64,
    pub merged: bool,
}

pub(crate) struct Inner {
    pub(crate) auth: AuthSession<NativeDriver>,
    pub(crate) client: Client,
    pub(crate) driver: NativeDriver,
}

impl Inner {
    pub(crate) fn lock(&mut self) {
        crate::share::peers_reset();
        beebeeb_pass::lock::lock(&mut self.auth);
        self.client.lock();
        self.client = new_client(&self.driver);
    }
}

#[derive(uniffi::Object)]
pub struct PassSession {
    inner: Mutex<Inner>,
}

impl PassSession {
    /// Wraps a session that sign-up or recovery just produced.
    pub(crate) fn from_auth(auth: AuthSession<NativeDriver>, driver: NativeDriver) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(Inner {
                auth,
                client: new_client(&driver),
                driver,
            }),
        })
    }

    pub(crate) fn g(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[uniffi::export]
impl PassSession {
    /// A locked, signed-out session. Then `sign_in` and `unlock*`.
    #[uniffi::constructor]
    pub fn signed_out(fetch: Arc<dyn HttpFetch>) -> Arc<Self> {
        let driver = NativeDriver::new(fetch);
        Arc::new(Self {
            inner: Mutex::new(Inner {
                auth: AuthSession::new(driver.clone()),
                client: new_client(&driver),
                driver,
            }),
        })
    }

    /// For a host that is already signed in (its `fetch` adds the auth): starts unlocked from the
    /// 32-byte account master key.
    #[uniffi::constructor]
    pub fn with_master_key(fetch: Arc<dyn HttpFetch>, master_key: Vec<u8>) -> R<Arc<Self>> {
        let s = Self::signed_out(fetch);
        s.g().auth.assume_signed_in();
        s.unlock(master_key)?;
        Ok(s)
    }

    /// OPAQUE password sign-in. A new sign-in locks the session.
    pub fn sign_in(&self, email: String, password: String) -> R<SignInResult> {
        let mut g = self.g();
        g.lock();
        Ok(match block_on(g.auth.sign_in(&email, &password))? {
            SignInOutcome::SignedIn => SignInResult::SignedIn,
            SignInOutcome::SecondFactor => SignInResult::SecondFactor,
        })
    }

    /// Finishes a sign-in that answered `SecondFactor` (6-digit or 8-digit backup code).
    pub fn verify_second_factor(&self, code: String) -> R<()> {
        Ok(block_on(self.g().auth.verify_second_factor(&code))?)
    }

    /// Unlocks with the 32-byte account master key (from the device key store). Needs a sign-in.
    pub fn unlock(&self, master_key: Vec<u8>) -> R<()> {
        let master_key = zeroize::Zeroizing::new(master_key);
        let mk: [u8; 32] = master_key
            .as_slice()
            .try_into()
            .map_err(|_| PassFfiError::msg("master key must be 32 bytes"))?;
        Ok(self.g().auth.unlock(&MasterKey::from_bytes(mk))?)
    }

    /// Unlocks with the 12-word recovery phrase. Needs a sign-in.
    pub fn unlock_with_recovery_phrase(&self, phrase: String) -> R<()> {
        Ok(self.g().auth.unlock_with_recovery_phrase(&phrase)?)
    }

    /// Drops `pass_root`, every vault key and the decrypted cache. The sign-in stays.
    pub fn lock(&self) {
        self.g().lock();
    }

    /// Locks and forgets the session token (the host revokes the session server-side).
    pub fn sign_out(&self) {
        let mut g = self.g();
        g.lock();
        g.auth.sign_out();
    }

    pub fn is_signed_in(&self) -> bool {
        self.g().auth.is_signed_in()
    }

    pub fn is_unlocked(&self) -> bool {
        self.g().auth.is_unlocked()
    }

    /// Lists vaults and unwraps their keys. JSON `[{id, role, revision, name, icon}]`.
    pub fn list_vaults(&self) -> R<String> {
        let mut g = self.g();
        let g = &mut *g;
        let root = g.auth.pass_root()?;
        json(&block_on(g.client.list_vaults(root))?)
    }

    /// Creates a vault with a fresh key, wrapped under `pass_root`.
    pub fn create_vault(&self, name: String, icon: String) -> R<VaultCreated> {
        let mut g = self.g();
        let g = &mut *g;
        let root = g.auth.pass_root()?;
        let (id, revision) = block_on(g.client.create_new_vault(
            root,
            &VaultMeta {
                name,
                icon,
                color: String::new(),
            },
        ))?;
        Ok(VaultCreated {
            id: id.to_string(),
            revision,
        })
    }

    /// Like `create_vault`, with a colour (wasm `createVault(name, icon, color)`).
    pub fn create_vault_with_color(
        &self,
        name: String,
        icon: String,
        color: String,
    ) -> R<VaultCreated> {
        let mut g = self.g();
        let g = &mut *g;
        let root = g.auth.pass_root()?;
        let (id, revision) = block_on(
            g.client
                .create_new_vault(root, &VaultMeta { name, icon, color }),
        )?;
        Ok(VaultCreated {
            id: id.to_string(),
            revision,
        })
    }

    /// Like `update_vault_meta`, with a colour (wasm `updateVaultMeta(.., color)`).
    pub fn update_vault_meta_with_color(
        &self,
        vault_id: String,
        name: String,
        icon: String,
        color: String,
        base_revision: u64,
    ) -> R<u64> {
        let g = self.g();
        Ok(block_on(g.client.update_vault_meta(
            &uuid(&vault_id)?,
            &VaultMeta { name, icon, color },
            base_revision,
        ))?)
    }

    /// Deletes a vault (owner only).
    pub fn delete_vault(&self, vault_id: String, base_revision: u64) -> R<()> {
        let mut g = self.g();
        Ok(block_on(
            g.client.delete_vault(&uuid(&vault_id)?, base_revision),
        )?)
    }

    pub fn update_vault_meta(
        &self,
        vault_id: String,
        name: String,
        icon: String,
        base_revision: u64,
    ) -> R<u64> {
        let g = self.g();
        Ok(block_on(g.client.update_vault_meta(
            &uuid(&vault_id)?,
            &VaultMeta {
                name,
                icon,
                color: String::new(),
            },
            base_revision,
        ))?)
    }

    /// Stateless pull since `since`. JSON `{revision, items: [{id, revision, deleted, item?}]}`.
    pub fn pull_items(&self, vault_id: String, since: u64) -> R<String> {
        let g = self.g();
        let (revision, items) = block_on(g.client.fetch_since(&uuid(&vault_id)?, since))?;
        json(&serde_json::json!({"revision": revision, "items": items}))
    }

    /// Seals and PUTs an item (JSON). `base_revision` 0 creates. A stale revision fails with
    /// `PassFfiError::Conflict` (no merge; see `save_item_merged`).
    pub fn save_item(
        &self,
        vault_id: String,
        item_id: String,
        item_json: String,
        base_revision: u64,
    ) -> R<u64> {
        let item = item_from(&item_json)?;
        let g = self.g();
        Ok(block_on(g.client.put_at(
            &uuid(&vault_id)?,
            &uuid(&item_id)?,
            &item,
            base_revision,
        ))?)
    }

    pub fn delete_item(&self, vault_id: String, item_id: String, base_revision: u64) -> R<u64> {
        let g = self.g();
        Ok(block_on(g.client.delete_at(
            &uuid(&vault_id)?,
            &uuid(&item_id)?,
            base_revision,
        ))?)
    }

    /// Cached incremental pull.
    pub fn sync_vault(&self, vault_id: String) -> R<SyncResult> {
        let mut g = self.g();
        let r = block_on(g.client.pull(&uuid(&vault_id)?))?;
        Ok(SyncResult {
            revision: r.revision,
            updated: r.updated.iter().map(|u| u.to_string()).collect(),
            deleted: r.deleted.iter().map(|u| u.to_string()).collect(),
        })
    }

    /// Saves through the shared merge: on a stale revision it pulls, merges field by field and retries.
    pub fn save_item_merged(
        &self,
        vault_id: String,
        item_id: String,
        item_json: String,
    ) -> R<SavedItem> {
        let item = item_from(&item_json)?;
        let mut g = self.g();
        let saved = block_on(
            g.client
                .save_item(&uuid(&vault_id)?, &uuid(&item_id)?, item),
        )?;
        Ok(SavedItem {
            item_json: json(&saved.item)?,
            revision: saved.revision,
            merged: saved.merged,
        })
    }

    /// Writes an import into `vault_id` as new items. One failing item does not stop the rest; failures
    /// are in `failed` as `label: reason`.
    pub fn import_commit(
        &self,
        vault_id: String,
        format: String,
        data: Vec<u8>,
    ) -> R<ImportOutcome> {
        let vid = uuid(&vault_id)?;
        let stamp = now_ms();
        let import = parse_import(&format, &data, stamp)?;
        let mut g = self.g();
        block_on(g.client.pull(&vid))?;
        let (mut imported, mut failed) = (0u64, Vec::new());
        for mut item in import.items.iter().cloned() {
            item.created = stamp;
            item.updated = stamp;
            let label = item.title.clone();
            match block_on(g.client.save_item(&vid, &Uuid::new_v4(), item)) {
                Ok(_) => imported += 1,
                Err(e) => failed.push(crate::tools::SkippedItem {
                    label,
                    reason: e.to_string(),
                }),
            }
        }
        Ok(ImportOutcome {
            imported,
            failed,
            preview: preview_of(&import),
        })
    }

    // ---- Pure envelope helpers (no network) ----

    pub fn seal_item(&self, vault_id: String, item_id: String, item_json: String) -> R<Vec<u8>> {
        let item = item_from(&item_json)?;
        Ok(self
            .g()
            .client
            .seal_item(&uuid(&vault_id)?, &uuid(&item_id)?, &item)?)
    }

    pub fn open_item(&self, vault_id: String, item_id: String, envelope: Vec<u8>) -> R<String> {
        json(
            &self
                .g()
                .client
                .open_item(&uuid(&vault_id)?, &uuid(&item_id)?, &envelope)?,
        )
    }

    /// Creates a vault key locally (no network) and registers it; returns the wrapped key bytes.
    pub fn new_local_vault(&self, vault_id: String) -> R<Vec<u8>> {
        let mut g = self.g();
        let g = &mut *g;
        let root = g.auth.pass_root()?;
        Ok(g.client.new_local_vault(root, uuid(&vault_id)?)?)
    }
}

#[derive(uniffi::Record)]
pub struct ImportOutcome {
    pub imported: u64,
    pub failed: Vec<crate::tools::SkippedItem>,
    pub preview: ImportPreview,
}

/// A fresh UUIDv4 for vaults and items.
#[uniffi::export]
pub fn new_id() -> String {
    Uuid::new_v4().to_string()
}
