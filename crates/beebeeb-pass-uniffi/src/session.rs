//! `PassSession`: the host-facing handle. Holds `pass_root` and the shared `SyncClient` (vault keys,
//! cache, merge policy). Methods are blocking; the mutex serialises calls.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::ProductKey;
use beebeeb_pass::PassError;
use beebeeb_pass::TransportError;
use beebeeb_pass::api::{VaultList, unb64};
use beebeeb_pass::auth::{AuthSession, KEY_BINDING_MISSING, SignInOutcome, prove_account_key};
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::entry_seal::EntryKeySlot;
use beebeeb_pass::envelope::{ItemKey, VaultKey, unwrap_vault_key};
use beebeeb_pass::http::{HttpDriver, HttpTransport};
use beebeeb_pass::local::LocalRoot;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, VaultMeta};
use beebeeb_pass::patient::Waiting;
use beebeeb_pass::peers::PeerStore;
use beebeeb_pass::persist;
use beebeeb_pass::store::LocalTransport;
use beebeeb_pass::sync::{HeldRow, RemoteItem, SyncClient};
use beebeeb_pass::api::PassTransport;
use beebeeb_pass::transport::AnyTransport;
use uuid::Uuid;

use crate::driver::{HttpFetch, NativeDriver};
use crate::import_push::{
    ImportClock, ImportProgress, Job, NoProgress, Pacer, Pushed, RealClock, push_all,
};
use crate::local::{LocalStorage, StorageBackend};
use crate::tools::{ImportPreview, parse_import, preview_of};
use crate::{PassFfiError, block_on, now_ms};

pub(crate) type Client = SyncClient<
    AnyTransport<HttpTransport<NativeDriver>, LocalTransport<StorageBackend>>,
    MemoryCache,
>;
type R<T> = Result<T, PassFfiError>;

pub(crate) fn new_client(driver: &NativeDriver, slot: EntryKeySlot) -> Client {
    SyncClient::new(
        AnyTransport::Remote(HttpTransport(driver.clone())),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
    .with_entry_key(slot)
}
pub(crate) fn new_local_client(
    store: LocalTransport<StorageBackend>,
    slot: EntryKeySlot,
) -> Client {
    SyncClient::new(
        AnyTransport::Local(store),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
    .with_entry_key(slot)
}
pub(crate) fn needs_account() -> PassFfiError {
    PassFfiError::msg("needs_account")
}
pub(crate) fn uuid(s: &str) -> R<Uuid> {
    Uuid::parse_str(s).map_err(PassFfiError::msg)
}
/// The answer of a list. `unread`: how many live items of the vault this version can't read; no word when there are none.
fn list_json(revision: u64, mut rows: Vec<RemoteItem>, unread: usize) -> R<String> {
    rows.retain(|r| !r.is_unread());
    let mut answer = serde_json::json!({"revision": revision, "items": rows});
    if unread > 0 {
        answer["unread"] = unread.into();
    }
    json(&answer)
}

pub(crate) fn json<T: serde::Serialize>(v: &T) -> R<String> {
    serde_json::to_string(v).map_err(|_| PassFfiError::msg("json encode failed"))
}
/// An auth failure as its bare code (`wrong_password`), like the lock calls.
fn code(e: PassError) -> PassFfiError {
    match e {
        PassError::Auth(c) => PassFfiError::msg(c),
        e => e.into(),
    }
}
pub(crate) fn item_from(json: &str) -> R<Item> {
    serde_json::from_str(json).map_err(|_| PassFfiError::msg("bad item json"))
}

/// Before a save of an existing item: the key it has now, which the save then keeps. The reads of the host (`pull_items`)
/// teach no keys, and a save without one makes a new key: whoever has a copy of the item could not open the next copy.
fn learn_item_key(g: &mut Inner, vault: &Uuid, item: &Uuid, base: u64) -> R<()> {
    if g.is_local() || g.client.item_key(vault, item).is_some() {
        return Ok(());
    }
    if base > 0 {
        block_on(g.client.learn_key(vault, item, base))?;
        return Ok(());
    }
    let held = g.client.cache().vault_revision(vault)?;
    g.client.cache_mut().set_vault_revision(vault, 0)?;
    match block_on(g.client.pull(vault)) {
        // No answer: the save would not get one either.
        Err(e @ PassError::Transport(_)) => {
            g.client.cache_mut().set_vault_revision(vault, held)?;
            Err(e.into())
        }
        // Another item of the vault that does not open is no reason to refuse this save.
        _ => Ok(()),
    }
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

/// One row of the host's sealed copy of a vault.
#[derive(uniffi::Record, Clone)]
pub struct CopyRow {
    pub id: String,
    pub revision: u64,
    pub keyed: bool,
    pub envelope: Vec<u8>,
}

/// One item the host hands to `seal_copy`.
#[derive(uniffi::Record)]
pub struct CopyItem {
    pub id: String,
    pub revision: u64,
    pub item: String,
}

/// One item as the session's cache holds it now.
#[derive(uniffi::Record)]
pub struct ItemNow {
    pub item_json: String,
    pub revision: u64,
}

pub(crate) struct Inner {
    pub(crate) auth: AuthSession<NativeDriver>,
    pub(crate) client: Client,
    pub(crate) driver: NativeDriver,
    /// Local mode: the unlocked root (`None` while locked) and the host's storage.
    pub(crate) local: Option<LocalRoot>,
    pub(crate) storage: Option<Arc<dyn LocalStorage>>,
    /// The pin store of this session, see `share.rs`.
    pub(crate) peers: Arc<Mutex<PeerStore>>,
    /// How many times this session was locked: writes that were planned before a lock stop there (`PassSession::push`).
    pub(crate) locks: u64,
    /// Set by `lock`: a client that runs beside the session stops sending (but a delete still goes out).
    pub(crate) over: Arc<AtomicBool>,
}

impl Inner {
    pub(crate) fn new(auth: AuthSession<NativeDriver>, driver: NativeDriver) -> Self {
        Self {
            client: new_client(&driver, auth.entry_key()),
            auth,
            driver,
            local: None,
            storage: None,
            peers: Arc::default(),
            locks: 0,
            over: Arc::new(AtomicBool::new(false)),
        }
    }

    /// A client of its own for one item of one vault, beside the session (no lock held while it may wait). `None` for a
    /// local vault, or when the session has no key for the vault. It holds only this vault's key, the session's pass
    /// state and vault rows, and, when the session's cache holds the item, that item and its key and the vault revision.
    pub(crate) fn beside(&self, vault: &Uuid, item: &Uuid) -> Option<Client> {
        if self.is_local() {
            return None;
        }
        let key = self.client.vault_key(vault)?;
        let mut c = new_client(&self.driver.until(self.over.clone()), self.auth.entry_key());
        c.add_vault_key(*vault, VaultKey::from_bytes(*key.as_bytes()));
        c.set_pass_state(self.client.pass_state());
        c.set_vault_rows(self.client.vault_rows().to_vec());
        if let Some(cached) = self.client.cache().get_item(vault, item).ok().flatten() {
            let _ = c.cache_mut().put_item(vault, item, cached);
            if let Ok(rev) = self.client.cache().vault_revision(vault) {
                let _ = c.cache_mut().set_vault_revision(vault, rev);
            }
            if let Some(ik) = self.client.item_key(vault, item) {
                c.set_item_key(*vault, *item, ItemKey::from_bytes(*ik.as_bytes()));
            }
        }
        Some(c)
    }

    pub(crate) fn is_local(&self) -> bool {
        self.storage.is_some()
    }

    /// The vault root: the local one in local mode, else the account's `pass_root`.
    pub(crate) fn root_in<'a>(
        auth: &'a AuthSession<NativeDriver>,
        local: &'a Option<LocalRoot>,
    ) -> R<&'a ProductKey> {
        match local {
            Some(l) => Ok(l.pass_root()),
            None => Ok(auth.pass_root()?),
        }
    }

    #[allow(dead_code)] // the Interfaces name; call sites that split-borrow use `root_in`
    pub(crate) fn root(&self) -> R<&ProductKey> {
        Self::root_in(&self.auth, &self.local)
    }

    /// The account side, or `needs_account` in local mode.
    pub(crate) fn acct(&self) -> R<&Self> {
        if self.is_local() {
            Err(needs_account())
        } else {
            Ok(self)
        }
    }

    pub(crate) fn lock(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        self.over = Arc::new(AtomicBool::new(false));
        self.locks += 1;
        self.peers.lock().unwrap_or_else(|e| e.into_inner()).clear();
        beebeeb_pass::lock::lock(&mut self.auth);
        self.client.lock();
        self.local = None;
        // A locked local session must never reach HTTP: rebuild over the local store.
        let state = self.client.pass_state();
        self.client = match self.storage.clone() {
            Some(st) => {
                match block_on(LocalTransport::open(crate::local::StorageBackend(st))) {
                    Ok(store) => new_local_client(store, EntryKeySlot::default()),
                    // Unreadable store: keep the old (already locked) local client.
                    Err(_) => std::mem::replace(
                        &mut self.client,
                        new_client(&self.driver, EntryKeySlot::default()),
                    ),
                }
            }
            None => {
                let mut c = new_client(&self.driver, self.auth.entry_key());
                c.set_pass_state(state);
                c
            }
        };
    }
}

#[derive(uniffi::Object)]
pub struct PassSession {
    inner: Mutex<Inner>,
    /// Time for the import push queue (pacing, waits); a virtual clock in tests.
    clock: Mutex<Arc<dyn ImportClock>>,
    /// Writes sent to the server in the last window, kept across imports so a second import right after
    /// the first one still stays under the server's limit.
    pacer: Mutex<Pacer>,
    /// The wait of a running "Turn on sync", outside the lock that run holds.
    pub(crate) waiting: Arc<Waiting>,
    /// The pin store of `inner`, outside its lock: a screen asks about it while a call runs.
    pub(crate) peers: Arc<Mutex<PeerStore>>,
}

impl PassSession {
    /// Wraps a session that sign-up or recovery just produced.
    pub(crate) fn from_auth(auth: AuthSession<NativeDriver>, driver: NativeDriver) -> Arc<Self> {
        Self::from_inner(Inner::new(auth, driver))
    }

    pub(crate) fn from_inner(inner: Inner) -> Arc<Self> {
        Arc::new(Self {
            peers: inner.peers.clone(),
            inner: Mutex::new(inner),
            clock: Mutex::new(Arc::new(RealClock::new())),
            pacer: Mutex::new(Pacer::new()),
            waiting: Arc::default(),
        })
    }

    /// The guard, or `needs_account` in local mode (every account-only call goes through here).
    pub(crate) fn ga(&self) -> R<MutexGuard<'_, Inner>> {
        let g = self.g();
        g.acct()?;
        Ok(g)
    }

    pub(crate) fn g(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Replaces the clock of the import push queue (tests drive a virtual one; not exported to hosts).
    pub fn set_import_clock(&self, clock: Arc<dyn ImportClock>) {
        *self.clock.lock().unwrap_or_else(|e| e.into_inner()) = clock;
    }

    /// Runs the push queue on this session's client; the lock is taken per chunk, never across a wait. `planned` is
    /// `Inner::locks` when the jobs were made: once Pass was locked since, the rest is not written, also when it is open again.
    pub(crate) fn push(
        &self,
        vid: &Uuid,
        jobs: Vec<Job>,
        planned: u64,
        progress: &Arc<dyn ImportProgress>,
    ) -> Pushed {
        let clock = self.clock.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let with = |f: &mut dyn FnMut(&mut Client)| {
            let mut g = self.g();
            if g.locks == planned {
                f(&mut g.client);
            }
        };
        let mut pacer = self.pacer.lock().unwrap_or_else(|e| e.into_inner());
        push_all(&with, vid, jobs, &*clock, &mut pacer, progress)
    }

    /// Installs a master key this device kept on the signed-in session, once the account proves it is its key.
    /// `address_known`: the host kept the address the key was sealed for, and it is the one signed in to.
    fn unlock_kept(&self, master: MasterKey, address_known: bool) -> R<()> {
        let mut g = self.ga()?;
        match block_on(prove_account_key(&g.driver, &master)) {
            Ok(()) => {}
            // The oldest accounts have nothing to prove against. The same address is enough then; without it the key could be
            // another account's.
            Err(PassError::Auth(c)) if c == KEY_BINDING_MISSING && address_known => {}
            Err(e) => return Err(code(e)),
        }
        Ok(g.auth.unlock(&master)?)
    }

    /// The write window, or `None` while an import, an erase or a Trash action holds it.
    pub(crate) fn pacer_now(&self) -> Option<MutexGuard<'_, Pacer>> {
        self.pacer.try_lock().ok()
    }

    pub(crate) fn clock_now(&self) -> Arc<dyn ImportClock> {
        self.clock.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Runs the erase's deletes on this session's client, paced with the same window as imports.
    pub(crate) fn delete_queue(
        &self,
        jobs: Vec<crate::erase::Del>,
        progress: &Arc<dyn ImportProgress>,
    ) -> crate::erase::EraseOutcome {
        let clock = self.clock.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let with = |f: &mut dyn FnMut(&mut Client)| f(&mut self.g().client);
        let mut pacer = self.pacer.lock().unwrap_or_else(|e| e.into_inner());
        crate::erase::delete_all(&with, jobs, &*clock, &mut pacer, progress)
    }

    /// A listing of one vault without holding the session's lock while the network may wait. A lock that comes
    /// meanwhile ends it ("locked"). `live`: only the server's own answer, never "nothing new".
    fn listing(&self, vault_id: &str, since: u64, live: bool) -> R<String> {
        let vid = uuid(vault_id)?;
        let (driver, locks) = {
            let g = self.g();
            if g.is_local() {
                let (revision, items) = if live {
                    block_on(g.client.fetch_live(&vid, since))?
                } else {
                    block_on(g.client.fetch_since(&vid, since))?
                };
                return list_json(revision, items, g.client.unread(&vid));
            }
            (g.driver.until(g.over.clone()), g.locks)
        };
        let answer = block_on(HttpTransport(driver).list_items(&vid, since));
        let mut g = self.g();
        if g.locks != locks {
            return Err(PassError::Locked.into());
        }
        let (revision, rows) = match answer {
            Ok(resp) => {
                let (mut rows, keys) = g.client.open_rows(&vid, &resp)?;
                g.client.learn_keys(&vid, resp.revision, keys);
                // Every vault of the server has a revision: 0 is the offline answer for one this device never pulled. Not "empty".
                if !live && since == 0 && resp.revision == 0 && rows.is_empty() {
                    return Err(PassFfiError::msg(
                        "network: this vault has no copy on this device",
                    ));
                }
                if since == 0 {
                    rows.extend(g.client.held_unread(&vid)?);
                }
                (g.client.listed_revision(&vid, &resp), rows)
            }
            Err(e) => {
                if live
                    || (since == 0
                        && matches!(
                            &e,
                            TransportError::Http {
                                status: 403 | 404,
                                ..
                            }
                        )
                        && e.plan_refusal().is_none())
                {
                    return Err(PassError::Transport(e).into());
                }
                let (revision, rows) = g.client.held_rows(&vid, since, e)?;
                if revision == 0 && since == 0 {
                    return Err(PassFfiError::msg(
                        "network: this vault has no copy on this device",
                    ));
                }
                (revision, rows)
            }
        };
        let unread = g.client.unread(&vid);
        drop(g);
        list_json(revision, rows, unread)
    }

}

#[uniffi::export]
impl PassSession {
    /// A locked, signed-out session. Then `sign_in` and `unlock*`.
    #[uniffi::constructor]
    pub fn signed_out(fetch: Arc<dyn HttpFetch>) -> Arc<Self> {
        let driver = NativeDriver::new(fetch);
        Self::from_auth(AuthSession::new(driver.clone()), driver)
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
        let mut g = self.ga()?;
        g.lock();
        g.client.set_pass_state(None);
        Ok(match block_on(g.auth.sign_in(&email, &password))? {
            SignInOutcome::SignedIn => SignInResult::SignedIn,
            SignInOutcome::SecondFactor => SignInResult::SecondFactor,
        })
    }

    /// Finishes a sign-in that answered `SecondFactor` (6-digit or 8-digit backup code).
    pub fn verify_second_factor(&self, code: String) -> R<()> {
        Ok(block_on(self.ga()?.auth.verify_second_factor(&code))?)
    }

    /// Unlocks with the 32-byte account master key (from the device key store). Needs a sign-in.
    pub fn unlock(&self, master_key: Vec<u8>) -> R<()> {
        let master_key = zeroize::Zeroizing::new(master_key);
        let mk: [u8; 32] = master_key
            .as_slice()
            .try_into()
            .map_err(|_| PassFfiError::msg("master key must be 32 bytes"))?;
        Ok(self.ga()?.auth.unlock(&MasterKey::from_bytes(mk))?)
    }

    /// Unlocks with the 12 words of the master key. Needs a sign-in.
    pub fn unlock_with_recovery_phrase(&self, phrase: String) -> R<()> {
        // First sign-in: the words are proved against the account before any key is installed.
        Ok(block_on(
            self.ga()?.auth.unlock_with_phrase_proved(&phrase),
        )?)
    }

    /// After a new sign-in on a device that still holds the account's sealed master key: opens it with the password, so the
    /// 12 words are not asked. The key is proved against the account first; another account's is `wrong_words` and
    /// nothing is installed. A blob under another password (it was changed elsewhere) is `wrong_password`.
    /// `address_known` false: the host does not know whose key it kept, so an account the server cannot check a key for is
    /// `key_binding_missing` (ask for the 12 words).
    pub fn unlock_sealed(&self, sealed: Vec<u8>, password: String, address_known: bool) -> R<()> {
        let master = persist::open_master(&sealed, &password).map_err(code)?;
        self.unlock_kept(master, address_known)
    }

    /// `unlock_sealed` for a `seal_master_key_secret` blob and its 32-byte device secret.
    pub fn unlock_sealed_secret(
        &self,
        sealed: Vec<u8>,
        secret: Vec<u8>,
        address_known: bool,
    ) -> R<()> {
        let secret = zeroize::Zeroizing::new(secret);
        let master = persist::open_master_secret(&sealed, &secret).map_err(code)?;
        self.unlock_kept(master, address_known)
    }

    /// Drops `pass_root`, every vault key and the decrypted cache. The sign-in stays.
    pub fn lock(&self) {
        self.g().lock();
    }

    /// Locks and forgets the session token (the host revokes the session server-side).
    pub fn sign_out(&self) {
        let mut g = self.g();
        g.lock();
        g.client.set_pass_state(None);
        g.auth.sign_out();
    }

    /// `sign_out` that also ends the session at the server, when there is one. It waits for a call that still runs, so a
    /// sign-in that ends late is ended with it. The local sign-out happens whatever the server answers.
    pub fn sign_out_remote(&self) {
        let mut g = self.g();
        // The lock takes the token out of the driver: the last call has a driver of its own, as in `upgrade_leave`.
        let last = g.auth.is_signed_in().then(|| g.driver.apart());
        g.lock();
        g.client.set_pass_state(None);
        g.auth.sign_out();
        drop(g);
        if let Some(d) = last {
            // Best effort: signed out here, whatever the server answers.
            let _ = block_on(d.request("POST", "/v1/auth/logout", None));
        }
    }

    pub fn is_signed_in(&self) -> bool {
        self.g().auth.is_signed_in()
    }

    pub fn is_unlocked(&self) -> bool {
        let g = self.g();
        g.local.is_some() || g.auth.is_unlocked()
    }

    /// c2: the account entry of this session's vaults (newest wins), if any. Local mode or account.
    pub fn account_entry(&self) -> R<Option<crate::prove::AccountEntry>> {
        let mut g = self.g();
        let g = &mut *g;
        let root = Inner::root_in(&g.auth, &g.local)?;
        let vaults = block_on(g.client.list_vaults(root))?;
        let mut found = Vec::new();
        for v in &vaults {
            let (_, rows) = block_on(g.client.fetch_since(&v.id, 0))?;
            found.extend(rows.into_iter().filter_map(|r| r.item));
        }
        Ok(
            beebeeb_pass::upgrade::find_account_entry(&found).map(|e| crate::prove::AccountEntry {
                email: e.email,
                api_base: e.api_base,
                user_id: e.user_id,
                created_ms: e.created_ms,
            }),
        )
    }

    /// Lists vaults and unwraps their keys. JSON `[{id, role, revision, name, icon}]`.
    pub fn list_vaults(&self) -> R<String> {
        let mut g = self.g();
        let g = &mut *g;
        let root = Inner::root_in(&g.auth, &g.local)?;
        json(&block_on(g.client.list_vaults(root))?)
    }

    /// The vault list as the server sends it (wrapped keys, sealed names, roles; no plaintext), for the host to keep:
    /// `vault_rows_load` puts it back after an unlock with no network. `None` when the last list did not come from the
    /// server, so a host never replaces its copy with itself.
    pub fn vault_rows_export(&self) -> R<Option<Vec<u8>>> {
        let g = self.ga()?;
        if !g.client.vault_rows_live() {
            return Ok(None);
        }
        let list = VaultList {
            vaults: g.client.vault_rows().to_vec(),
        };
        Ok(Some(json(&list)?.into_bytes()))
    }

    /// Gives an unlocked session that has listed no vault yet the kept rows, so `list_vaults` answers offline. Nothing is
    /// taken over when one key does not open (another account's copy). A session that has rows keeps its own.
    pub fn vault_rows_load(&self, bytes: Vec<u8>) -> R<()> {
        let mut g = self.ga()?;
        if !g.client.vault_rows().is_empty() {
            return Ok(());
        }
        let list: VaultList =
            serde_json::from_slice(&bytes).map_err(|_| PassFfiError::msg("bad vault rows"))?;
        let root = g.auth.pass_root()?;
        let mut keys = Vec::with_capacity(list.vaults.len());
        for r in &list.vaults {
            keys.push((
                r.id,
                unwrap_vault_key(root, &r.id, &unb64(&r.wrapped_key)?)?,
            ));
        }
        for (id, key) in keys {
            g.client.add_vault_key(id, key);
        }
        g.client.set_vault_rows(list.vaults);
        Ok(())
    }

    /// Creates a vault with a fresh key, wrapped under `pass_root`.
    pub fn create_vault(&self, name: String, icon: String) -> R<VaultCreated> {
        let mut g = self.g();
        let g = &mut *g;
        let root = Inner::root_in(&g.auth, &g.local)?;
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
        let root = Inner::root_in(&g.auth, &g.local)?;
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

    /// Deletes a vault (owner only). The one with the Beebeeb Pass entry is refused (`key_entry_protected`).
    pub fn delete_vault(&self, vault_id: String, base_revision: u64) -> R<()> {
        let vid = uuid(&vault_id)?;
        let mut g = self.g();
        block_on(beebeeb_pass::vault_delete::refuse_key_entry(
            &g.client, &vid,
        ))
        .map_err(crate::key_entry::ffi_err)?;
        Ok(block_on(g.client.delete_vault(&vid, base_revision))?)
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
        self.listing(&vault_id, since, false)
    }

    /// `pull_items` with only the server's own answer: no network fails, where `pull_items` says "nothing new".
    pub fn pull_items_live(&self, vault_id: String, since: u64) -> R<String> {
        self.listing(&vault_id, since, true)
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
        block_on(
            g.client
                .put_at(&uuid(&vault_id)?, &uuid(&item_id)?, &item, base_revision),
        )
        .map_err(crate::key_entry::ffi_err)
    }

    /// Deletes an item for good. The Beebeeb Pass entry is refused (`key_entry_protected`).
    pub fn delete_item(&self, vault_id: String, item_id: String, base_revision: u64) -> R<u64> {
        let mut g = self.g();
        block_on(
            g.client
                .delete_at_guarded(&uuid(&vault_id)?, &uuid(&item_id)?, base_revision),
        )
        .map_err(crate::key_entry::ffi_err)
    }

    /// Moves an item to the trash (recoverable): sets its `trashed` mark, the one web and desktop use,
    /// and writes it at `base_revision` as any edit (sealed, synced; local mode too). Nothing else of the
    /// item changes. Returns the new revision. A stale `base_revision` is `Conflict`, nothing written;
    /// the Beebeeb Pass entry is refused (`key_entry_protected`). `delete_item` deletes for good.
    pub fn trash_item(&self, vault_id: String, item_id: String, base_revision: u64) -> R<u64> {
        let mut g = self.g();
        block_on(
            g.client
                .trash_item(&uuid(&vault_id)?, &uuid(&item_id)?, base_revision, now_ms()),
        )
        .map_err(crate::key_entry::ffi_err)
    }

    /// Takes an item out of the trash: clears its `trashed` mark and writes it at `base_revision`, so the
    /// item is back as it was. Returns the new revision; conflicts as `trash_item`.
    pub fn restore_item(&self, vault_id: String, item_id: String, base_revision: u64) -> R<u64> {
        let mut g = self.g();
        let (vault, item) = (uuid(&vault_id)?, uuid(&item_id)?);
        let settled = crate::key_entry::settle(&mut g, &vault, &item)?;
        let base = settled.unwrap_or(base_revision);
        block_on(g.client.restore_item(&vault, &item, base)).map_err(crate::key_entry::ffi_err)
    }

    /// Moves an item to another vault: the item is written into the target first (re-sealed under the target
    /// vault key), then deleted from the source, so a failure in between keeps the item in both. An
    /// item with attachments is refused (`item_has_attachments`). Returns the item's revision in the target vault.
    pub fn move_item(&self, from_vault_id: String, to_vault_id: String, item_id: String) -> R<u64> {
        let mut g = self.g();
        Ok(block_on(g.client.move_item(
            &uuid(&from_vault_id)?,
            &uuid(&to_vault_id)?,
            &uuid(&item_id)?,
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
        )
        .map_err(crate::key_entry::ffi_err)?;
        Ok(SavedItem {
            item_json: json(&saved.item)?,
            revision: saved.revision,
            merged: saved.merged,
        })
    }

    /// The editor's save of an existing item: `base_json` / `base_revision` are the stored copy the user started
    /// from. If the item changed on another device meanwhile, it pulls and merges field by field against that
    /// base (different fields: both kept, `merged` true); the same field changed on both sides is
    /// `PassFfiError::Conflict`, nothing written, so the caller keeps the draft. So is an item that was moved to
    /// the trash since the base. Independent of the client's own policy (delete and autofill keep
    /// last-writer-wins).
    pub fn save_item_edit(
        &self,
        vault_id: String,
        item_id: String,
        item_json: String,
        base_json: String,
        base_revision: u64,
    ) -> R<SavedItem> {
        let item = item_from(&item_json)?;
        let base = item_from(&base_json)?;
        let mut g = self.g();
        let (vault, id) = (uuid(&vault_id)?, uuid(&item_id)?);
        learn_item_key(&mut g, &vault, &id, base_revision)?;
        // What it writes is merged with the edit below, as a change from another device.
        crate::key_entry::settle(&mut g, &vault, &id)?;
        let saved = block_on(g.client.save_item_from(
            &vault,
            &id,
            item,
            Some(base),
            base_revision,
            MergePolicy::Surface,
        ))
        .map_err(crate::key_entry::ffi_err)?;
        Ok(SavedItem {
            item_json: json(&saved.item)?,
            revision: saved.revision,
            merged: saved.merged,
        })
    }

    /// Writes an import into `vault_id` as new items (every item added; see `import_commit_mode`).
    pub fn import_commit(
        &self,
        vault_id: String,
        format: String,
        data: Vec<u8>,
        password: Option<String>,
    ) -> R<ImportOutcome> {
        self.import_commit_mode(vault_id, format, data, password, false)
    }

    /// What an import into `vault_id` would do with "Update matching items" on: counts of items updated,
    /// added and unchanged, existing duplicates found, and how many live items the vault holds. Writes nothing.
    /// `other_vault_unread` when another vault of this account gave no answer.
    pub fn import_plan(
        &self,
        vault_id: String,
        format: String,
        data: Vec<u8>,
        password: Option<String>,
    ) -> R<ImportPlanCounts> {
        let vid = uuid(&vault_id)?;
        let import = parse_import(&format, &data, now_ms(), password)?;
        let mut g = self.g();
        let mut m = single_vault_matcher(&mut g, &vid, true)?;
        let existing = m.live() as u64;
        let p = m.plan(&vid, &import.items, true, now_ms());
        Ok(ImportPlanCounts {
            existing,
            updated: p.updated as u64,
            added: p.added as u64,
            unchanged: p.unchanged as u64,
            duplicates_found: m.duplicates_found() as u64,
            identical_in_file: p.identical_in_file as u64,
        })
    }

    /// Writes an import into `vault_id`. With `update_matching` an imported item that matches one already in
    /// the vault (its stored source id, else type + title + username + first url) updates it in place;
    /// the rest are added and items the import does not contain are left alone. Without it every item is
    /// added. One failing item does not stop the rest; failures are in `failed` as `label: reason`.
    /// With `update_matching` it fails with `other_vault_unread`, nothing written, when another vault of this
    /// account gave no answer: what is in there would be added again.
    pub fn import_commit_mode(
        &self,
        vault_id: String,
        format: String,
        data: Vec<u8>,
        password: Option<String>,
        update_matching: bool,
    ) -> R<ImportOutcome> {
        self.import_commit_progress(
            vault_id,
            format,
            data,
            password,
            update_matching,
            Arc::new(NoProgress),
        )
    }

    /// `import_commit_mode` with progress: `progress` hears saved / total after every chunk, and the
    /// seconds the server asked to wait while it does (the host shows "syncing"). Writes to a synced vault
    /// are paced under the server's write limit and a 429 is waited out, never reported as skipped.
    pub fn import_commit_progress(
        &self,
        vault_id: String,
        format: String,
        data: Vec<u8>,
        password: Option<String>,
        update_matching: bool,
        progress: Arc<dyn ImportProgress>,
    ) -> R<ImportOutcome> {
        let vid = uuid(&vault_id)?;
        let stamp = now_ms();
        let mut import = parse_import(&format, &data, stamp, password)?;
        let planned = self.g().locks;
        let left = crate::import_vaults::leave_key_entry(&mut self.g(), &vid, &mut import)?;
        let mut m = single_vault_matcher(&mut self.g(), &vid, update_matching)?;
        let mut plan = m.plan(&vid, &import.items, update_matching, stamp);
        plan.duplicates_found = m.duplicates_found();
        // What is updated or already the same: its shared copies are refreshed at the end.
        let mut changed = crate::import_vaults::same_in(&m, &vid, &plan);
        let jobs = crate::import_vaults::jobs_of(&m, &vid, &mut plan, stamp);
        let mut pushed = Pushed {
            failed: left,
            ..Default::default()
        };
        let total = jobs.len() as u64;
        if total == 0 {
            progress.on_progress(0, 0, 0);
        }
        let mut base = 0u64;
        for (v, jobs) in crate::import_vaults::per_vault(jobs) {
            let n = jobs.len() as u64;
            let step: Arc<dyn ImportProgress> = Arc::new(crate::import_vaults::Offset {
                inner: progress.clone(),
                base,
                total,
            });
            let p = self.push(&v, jobs, planned, &step);
            changed.extend(p.updated.iter().map(|id| (v, *id)));
            base += n;
            pushed.done.extend(p.done);
            pushed.failed.extend(p.failed);
            pushed.pending.extend(p.pending);
        }
        self.refresh_shared(&changed, planned);
        Ok(ImportOutcome {
            imported: pushed.done.iter().filter(|u| !**u).count() as u64,
            updated: pushed.done.iter().filter(|u| **u).count() as u64,
            unchanged: plan.unchanged as u64,
            duplicates_found: plan.duplicates_found as u64,
            identical_in_file: plan.identical_in_file as u64,
            failed: pushed.failed,
            pending: pushed.pending,
            preview: preview_of(&import),
        })
    }

    /// What the clean-up can remove from `vault_id`: items an import marked, and (best guess, for builds that
    /// left no marker) unedited items created in one batch at the same instant.
    pub fn import_cleanup_scan(&self, vault_id: String) -> R<CleanupScan> {
        let vid = uuid(&vault_id)?;
        let mut g = self.g();
        let items = live_items(&mut g.client, &vid)?;
        let (marked, legacy) = beebeeb_pass_import::cleanup_candidates(&items, LEGACY_BATCH);
        Ok(CleanupScan {
            total: items.iter().filter(|(_, i)| i.trashed.is_none()).count() as u64,
            marked: marked.len() as u64,
            legacy_batches: legacy.len() as u64,
        })
    }

    /// Moves items to the trash (recoverable; nothing is deleted for good). `scope`: `marked` (items an
    /// import wrote), `legacy` (marked plus the best-guess batches of earlier builds) or `all` (every item).
    pub fn import_cleanup_run(&self, vault_id: String, scope: String) -> R<CleanupOutcome> {
        let vid = uuid(&vault_id)?;
        let stamp = now_ms();
        let planned = self.g().locks;
        let items = live_items(&mut self.g().client, &vid)?;
        let (marked, legacy) = beebeeb_pass_import::cleanup_candidates(&items, LEGACY_BATCH);
        let pick: std::collections::HashSet<Uuid> = match scope.as_str() {
            "marked" => marked.into_iter().collect(),
            "legacy" => marked.into_iter().chain(legacy).collect(),
            "all" => items
                .iter()
                .filter(|(_, i)| i.trashed.is_none())
                .map(|(id, _)| *id)
                .collect(),
            _ => return Err(PassFfiError::msg("unknown_scope")),
        };
        let jobs = items
            .into_iter()
            .filter(|(id, _)| pick.contains(id))
            .map(|(id, mut item)| {
                item.trashed = Some(stamp);
                item.updated = stamp;
                (id, item, true)
            })
            .collect();
        let pushed = self.push(
            &vid,
            jobs,
            planned,
            &(Arc::new(NoProgress) as Arc<dyn ImportProgress>),
        );
        let mut failed = pushed.failed;
        failed.extend(pushed.pending);
        Ok(CleanupOutcome {
            trashed: pushed.done.len() as u64,
            failed,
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

    /// Opens the host's sealed copy of a vault with the session's key. On an account the rows are taken into the
    /// cache when the vault has no revision here yet, so a later pull asks only for what changed. A local vault opens
    /// every row with `open_item` and keeps nothing. `list`: JSON of a pull (`{revision, items}`) else `None`.
    pub fn load_copy(
        &self,
        vault_id: String,
        revision: u64,
        rows: Vec<CopyRow>,
        list: bool,
    ) -> R<Option<String>> {
        let vid = uuid(&vault_id)?;
        let mut g = self.g();
        if g.is_local() {
            let mut items = Vec::with_capacity(rows.len());
            for row in &rows {
                let iid = uuid(&row.id)?;
                let item = g.client.open_item(&vid, &iid, &row.envelope)?;
                items.push(RemoteItem {
                    id: iid,
                    revision: row.revision,
                    deleted: false,
                    item: Some(item),
                });
            }
            if !list {
                return Ok(None);
            }
            return Ok(Some(json(
                &serde_json::json!({"revision": revision, "items": items}),
            )?));
        }
        let held: Vec<HeldRow> = rows
            .iter()
            .map(|r| {
                Ok(HeldRow {
                    id: uuid(&r.id)?,
                    revision: r.revision,
                    keyed: r.keyed,
                    envelope: r.envelope.clone(),
                })
            })
            .collect::<R<Vec<_>>>()?;
        let items = g.client.take_copy(&vid, revision, &held)?;
        if !list {
            return Ok(None);
        }
        let unread = g.client.unread(&vid);
        drop(g);
        Ok(Some(list_json(revision, items, unread)?))
    }

    /// Seals the host's items as a copy of the vault: `keyed` says whether the item has a key of its own here. The
    /// first error returns, nothing more sealed.
    pub fn seal_copy(&self, vault_id: String, items: Vec<CopyItem>) -> R<Vec<CopyRow>> {
        let vid = uuid(&vault_id)?;
        let g = self.g();
        let mut out = Vec::with_capacity(items.len());
        for it in items {
            let iid = uuid(&it.id)?;
            let item = item_from(&it.item)?;
            let keyed = g.client.item_key(&vid, &iid).is_some();
            let envelope = g.client.seal_item(&vid, &iid, &item)?;
            out.push(CopyRow {
                id: it.id,
                revision: it.revision,
                keyed,
                envelope,
            });
        }
        Ok(out)
    }

    /// The vault revision the session's cache holds: 0 for an offline vault or none pulled yet.
    pub fn copy_revision(&self, vault_id: String) -> R<u64> {
        let vid = uuid(&vault_id)?;
        let g = self.g();
        if g.is_local() {
            return Ok(0);
        }
        Ok(g.client.cache().vault_revision(&vid)?)
    }

    /// Pulls the vault and returns one item as its cache holds it now. `None`: the server answered and has no such
    /// live item. No network is an error. Account only.
    pub fn item_now(&self, vault_id: String, item_id: String) -> R<Option<ItemNow>> {
        let (vid, iid) = (uuid(&vault_id)?, uuid(&item_id)?);
        let mut g = self.ga()?;
        block_on(g.client.pull(&vid))?;
        let cached = g.client.cache().get_item(&vid, &iid)?;
        drop(g);
        match cached {
            Some(c) => Ok(Some(ItemNow {
                item_json: json(&c.item)?,
                revision: c.revision,
            })),
            None => Ok(None),
        }
    }

    /// Pulls the vault and returns every cached item of it in pull JSON (Trash items included, with their mark).
    /// Account only.
    pub fn items_now(&self, vault_id: String) -> R<String> {
        let vid = uuid(&vault_id)?;
        let mut g = self.ga()?;
        block_on(g.client.pull(&vid))?;
        let mut items = Vec::new();
        for (id, c) in g.client.cache().list_items(&vid)? {
            items.push(RemoteItem {
                id,
                revision: c.revision,
                deleted: false,
                item: Some(c.item),
            });
        }
        let revision = g.client.cache().vault_revision(&vid)?;
        let unread = g.client.unread(&vid);
        drop(g);
        items.sort_by_key(|r| r.id);
        list_json(revision, items, unread)
    }

    // ---- One item, for a host that fills one credential ----

    /// One live item of an offline vault as JSON, read from the store this session opened: no other item is
    /// decrypted. `None` when the store has no such live item. `not_local` on an account session.
    pub fn stored_item(&self, vault_id: String, item_id: String) -> R<Option<String>> {
        let (vid, iid) = (uuid(&vault_id)?, uuid(&item_id)?);
        let mut g = self.g();
        let g = &mut *g;
        let root = Inner::root_in(&g.auth, &g.local)?;
        if !g.client.transport().is_local() {
            return Err(PassFfiError::msg("not_local"));
        }
        if g.client.vault_key(&vid).is_none() {
            block_on(g.client.list_vaults(root))?; // the local store's own list, no network
        }
        let sealed = g
            .client
            .transport()
            .local()
            .and_then(|l| l.stored_ciphertext(&vid, &iid));
        match sealed {
            Some(ct) => Ok(Some(json(&g.client.open_item(&vid, &iid, &ct)?)?)),
            None => Ok(None),
        }
    }

    /// The vault's key as the server lists it (wrapped under the account root, base64), from the last
    /// `list_vaults`. Ciphertext: the host keeps it beside its sealed items for `open_item_with_key`.
    pub fn wrapped_vault_key(&self, vault_id: String) -> R<Option<String>> {
        let vid = uuid(&vault_id)?;
        let g = self.g();
        let row = g.client.vault_rows().iter().find(|r| r.id == vid);
        Ok(row.map(|r| r.wrapped_key.clone()))
    }

    /// `open_item` without `list_vaults` first (no network): `wrapped_key` comes from `wrapped_vault_key`. The
    /// unwrapped key is remembered as after `list_vaults`, so `pull_items` can follow; `lock` drops it. A key the session
    /// already has stays: an item sealed before "Turn on sync" brings the old key of a vault that has another one now.
    pub fn open_item_with_key(
        &self,
        vault_id: String,
        wrapped_key: String,
        item_id: String,
        envelope: Vec<u8>,
    ) -> R<String> {
        let (vid, iid) = (uuid(&vault_id)?, uuid(&item_id)?);
        let mut g = self.g();
        let g = &mut *g;
        let root = Inner::root_in(&g.auth, &g.local)?;
        let wrapped = beebeeb_pass::api::unb64(&wrapped_key)?;
        let key = beebeeb_pass::envelope::unwrap_vault_key(root, &vid, &wrapped)?;
        let mut item = beebeeb_pass::envelope::decrypt_item_keyed(&key, &vid, &iid, &envelope)?.0;
        g.client.opened_entry(&mut item);
        if g.client.vault_key(&vid).is_none() {
            g.client.add_vault_key(vid, key);
        }
        json(&item)
    }

    /// Creates a vault key locally (no network) and registers it; returns the wrapped key bytes.
    pub fn new_local_vault(&self, vault_id: String) -> R<Vec<u8>> {
        let mut g = self.g();
        let g = &mut *g;
        let root = Inner::root_in(&g.auth, &g.local)?;
        Ok(g.client.new_local_vault(root, uuid(&vault_id)?)?)
    }
}

#[derive(uniffi::Record)]
pub struct ImportOutcome {
    /// Items added.
    pub imported: u64,
    /// Existing items updated in place.
    pub updated: u64,
    /// Matched items whose content was already the same (not written).
    pub unchanged: u64,
    /// Existing items that matched an imported one but were not the one updated (vault items, not file
    /// items: not part of the sum below).
    pub duplicates_found: u64,
    /// File items dropped because an identical one is earlier in the same file.
    pub identical_in_file: u64,
    /// Items the vault refused for good, `label: reason`.
    pub failed: Vec<crate::tools::SkippedItem>,
    /// Items not written because the server kept asking to wait; importing the same file again with
    /// "Update matching items" writes them. Never counted as skipped.
    pub pending: Vec<crate::tools::SkippedItem>,
    /// Every file item is one of: imported + updated + unchanged + identical_in_file + failed + pending
    /// (= preview.total); preview.skipped holds what the parser could not take.
    pub preview: ImportPreview,
}

/// A fresh UUIDv4 for vaults and items.
#[uniffi::export]
pub fn new_id() -> String {
    Uuid::new_v4().to_string()
}

/// Counts of an import with "Update matching items" on.
#[derive(uniffi::Record, Debug)]
pub struct ImportPlanCounts {
    /// Live items in the vaults the import matches against: the target and every vault the account owns
    /// (0: nothing to update, "add everything" is the same thing).
    pub existing: u64,
    pub updated: u64,
    pub added: u64,
    pub unchanged: u64,
    pub duplicates_found: u64,
    pub identical_in_file: u64,
}

#[derive(uniffi::Record, Debug)]
pub struct CleanupScan {
    pub total: u64,
    /// Items an import marked (source id or import marker).
    pub marked: u64,
    /// Unmarked, unedited items created in one batch at one instant (what builds before the marker wrote).
    pub legacy_batches: u64,
}

#[derive(uniffi::Record, Debug)]
pub struct CleanupOutcome {
    pub trashed: u64,
    pub failed: Vec<crate::tools::SkippedItem>,
}

/// A batch of this many unedited unmarked items with one creation instant is taken for an import.
const LEGACY_BATCH: usize = 10;

/// The matcher of a single-vault import into `vid`: that vault's items (its read error is returned) and,
/// with `everywhere`, those of every other vault this account owns, so an item an earlier import put in
/// another vault is updated where it sits instead of being added again. `other_vault_unread` when one of those
/// gave no answer.
fn single_vault_matcher(
    g: &mut Inner,
    vid: &Uuid,
    everywhere: bool,
) -> R<beebeeb_pass_import::Matcher> {
    let mut pool: Vec<beebeeb_pass_import::Existing> = live_items(&mut g.client, vid)?
        .into_iter()
        .map(|(id, i)| (*vid, id, i))
        .collect();
    if everywhere {
        let others: Vec<Uuid> = crate::import_vaults::owned_vaults(g)?
            .into_iter()
            .filter(|v| v != vid)
            .collect();
        let (more, bad) = crate::import_vaults::pool_of(&mut g.client, &others);
        crate::import_vaults::all_read(&bad)?;
        pool.extend(more);
    }
    Ok(beebeeb_pass_import::Matcher::new(pool))
}

/// [`all_items`] without the Beebeeb Pass entry and without what is held of an item this version can't read: what works on
/// many items at once (erase, import clean-up, import matching) leaves them alone.
pub(crate) fn live_items(c: &mut Client, vid: &Uuid) -> R<Vec<(Uuid, Item)>> {
    let mut v = all_items(c, vid)?;
    v.retain(|(id, i)| !i.is_key_entry() && !c.is_unread(vid, id));
    Ok(v)
}

/// The vault's cached items after a pull, oldest first (a stable order for "the first match").
pub(crate) fn all_items(c: &mut Client, vid: &Uuid) -> R<Vec<(Uuid, Item)>> {
    use beebeeb_pass::cache::PassCache;
    block_on(c.pull(vid))?;
    let mut v: Vec<(Uuid, Item)> = c
        .cache()
        .list_items(vid)
        .map_err(PassFfiError::msg)?
        .into_iter()
        .map(|(id, ci)| (id, ci.item))
        .collect();
    v.sort_by_key(|(id, i)| (i.created, *id));
    Ok(v)
}
