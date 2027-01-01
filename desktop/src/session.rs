//! The signed-in side: sign-in, unlock, sync and the offline copy, over `beebeeb-pass`.
//!
//! `Session` owns the `AuthSession` (OPAQUE sign-in through core), the `SyncClient` and the keys. Every method
//! blocks, so the app calls them from a worker thread. The offline copy (`Snapshot`) is ciphertext only: the
//! server's own vault rows and re-sealed item envelopes, readable again with the master key and nothing else.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::ProductKey;
use beebeeb_pass::access::PassState;
use beebeeb_pass::api::{PassTransport, Role, VaultRow, unb64};
use beebeeb_pass::auth::{AuthSession, SignInOutcome};
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::entry_guard::{self, guard_write, is_protected};
use beebeeb_pass::entry_move::{MOVE_BY_ITSELF, seal_open_entries};
use beebeeb_pass::entry_seal::EntryKeySlot;
use beebeeb_pass::envelope::{VaultKey, unwrap_vault_key};
use beebeeb_pass::error::{PassError, TransportError};
use beebeeb_pass::http::HttpDriver as _;
use beebeeb_pass::http::HttpTransport;
use beebeeb_pass::local::{LocalRoot, LocalRootFile};
use beebeeb_pass::merge::{MergePolicy, merge_items};
use beebeeb_pass::model::{Item, VaultMeta, key_entry_words, normalize_words};
use beebeeb_pass::patient::{Patient, Waiting};
use beebeeb_pass::snapshot::{last_synced, snapshot_export, snapshot_load};
use beebeeb_pass::store::LocalTransport;
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::transport::AnyTransport;
use beebeeb_pass::trash::{TRASH_ERASE_MAX, TrashTime, TrashWatch};
use beebeeb_pass::travel::travel_state;
use uuid::Uuid;

use crate::keybag::write_atomic;
use crate::local::FsBackend;
use crate::net::{Net, block_on};
use crate::store::OpenVault;

const SNAPSHOT: &str = "cache.json";
const PERSONAL: &str = "Personal";
/// In `Item::extra` of the screens' copy of the key entry in a local vault: its 12 words open this vault. Not there when
/// that is not known.
pub const OPENS_HERE: &str = "bb_opens_here";
/// Since when this app has seen each item in the trash (`beebeeb_pass::trash`): ids and times, no names.
const TRASH_WATCH: &str = "trash.json";

/// What `Session::put_imported` did with an item of an import file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brought {
    /// Saved, or taken out of Trash.
    In,
    /// Already in this vault: left as it is.
    Here,
}

/// Goes with the vault it belongs to. Without it everything in the trash gets its 30 days again.
pub fn forget_trash_watch(dir: &Path) {
    let _ = crate::keybag::wipe_remove(&dir.join(TRASH_WATCH));
}

/// Stop the trash clock where it stands: while the plan has ended nothing may be erased, and the days left
/// are the same when it is paid again.
pub fn pause_trash(dir: &Path) {
    let path = dir.join(TRASH_WATCH);
    let mut watch = TrashWatch::from_bytes(std::fs::read(&path).ok().as_deref());
    if watch.pause()
        && let Ok(bytes) = watch.to_bytes()
    {
        let _ = write_atomic(&path, &bytes);
    }
}

pub type Client =
    SyncClient<AnyTransport<HttpTransport<Net>, LocalTransport<FsBackend>>, MemoryCache>;

/// The offline copy: the crate's snapshot bytes (envelopes as the server holds them and the time of the last
/// sync; no plaintext and no key).
#[derive(Clone, Default)]
pub struct Snapshot(pub(crate) Vec<u8>);

impl Snapshot {
    /// Nothing to save (local mode: `cache.json` is account-only).
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn on_disk(dir: &Path) -> bool {
        dir.join(SNAPSHOT).is_file()
    }

    pub fn load(dir: &Path) -> Option<Self> {
        let bytes = std::fs::read(dir.join(SNAPSHOT)).ok()?;
        match upgrade(&bytes) {
            Some(new) => {
                // An old-format copy loads once and is rewritten in the current format.
                let _ = write_atomic(&dir.join(SNAPSHOT), &new);
                Some(Self(new))
            }
            None => Some(Self(bytes)),
        }
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        if self.is_empty() {
            return Ok(());
        }
        write_atomic(&dir.join(SNAPSHOT), &self.0)
    }

    pub fn erase(dir: &Path) {
        let _ = crate::keybag::wipe_remove(&dir.join(SNAPSHOT));
        forget_trash_watch(dir);
    }
}

/// A copy from before the crate snapshot is `{"vaults":[..]}` with no `v` and no `last_synced`; the rest is
/// the same shape. Returns the current form, or None when it is not an old copy.
fn upgrade(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let o = v.as_object_mut()?;
    if o.contains_key("v") || !o.contains_key("vaults") {
        return None;
    }
    o.insert("v".into(), 1.into());
    o.entry("last_synced").or_insert(0.into());
    serde_json::to_vec(&v).ok()
}

/// A sign-in that is over here. The server hears it from `tell`, on a thread of its own: nobody waits for a network that
/// does not answer.
#[must_use]
pub struct Ended(Option<Net>);

impl Ended {
    pub fn tell(self) {
        if let Some(net) = self.0 {
            let _ = rune::task::spawn("pass-logout", move || {
                let _ = block_on(net.request("POST", "/v1/auth/logout", None));
            });
        }
    }
}

pub struct Session {
    net: Net,
    pub(crate) auth: AuthSession<Net>,
    pub(crate) sync: Client,
    pub(crate) rows: Vec<VaultRow>,
    /// How many vaults of others the last load could not read and left out.
    unread: usize,
    local: Option<LocalRoot>,
    /// The root file of `local`, with this vault's own 12 words sealed in it.
    local_file: Option<LocalRootFile>,
    /// The `online` of the last load, for `view_vault`.
    pub(crate) online: std::cell::Cell<bool>,
    /// Once true, the clients from `until_lock` stop going out: the session was locked. `lock` puts a new one in place.
    over: Arc<AtomicBool>,
    /// The wait of a running "Turn on sync" or "Go offline", and how a lock stops it.
    pub waiting: Arc<Waiting>,
}

/// `slot`: the key of the Beebeeb Pass entry, shared with the sign-in it comes from. It is filled at unlock, also after
/// this client was made.
pub(crate) fn new_client(net: &Net, slot: EntryKeySlot) -> Client {
    SyncClient::new(
        AnyTransport::Remote(HttpTransport(net.clone())),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
    .with_entry_key(slot)
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Is this the network being away (as opposed to the server refusing)?
pub fn is_offline(e: &PassError) -> bool {
    matches!(e, PassError::Transport(TransportError::Network(_)))
}

/// Did the server reject the session token?
pub fn is_unauthorized(e: &PassError) -> bool {
    matches!(
        e,
        PassError::Transport(TransportError::Http { status: 401, .. })
    )
}

/// What one look at the old trash did.
pub struct Swept {
    /// Something was pulled or erased: the screen and the offline copy are behind.
    pub changed: bool,
    /// As many went as one look may erase: there may be more.
    pub more: bool,
}

/// An edit made from `base`, put onto the copy that is stored now.
fn onto_stored(id: Uuid, now: Item, item: Item, base: &Item) -> Result<Item, PassError> {
    // The screen's copy of the key entry is blank: take only the flags it changed, onto what is stored.
    if is_protected(&now) {
        let mut out = now;
        if item.trashed != base.trashed {
            out.trashed = item.trashed;
        }
        if item.archived != base.archived {
            out.archived = item.archived;
        }
        if item.favorite != base.favorite {
            out.favorite = item.favorite;
        }
        if item.pinned != base.pinned {
            out.pinned = item.pinned;
        }
        if item.tags != base.tags {
            out.tags = item.tags;
        }
        return Ok(out);
    }
    if now == *base {
        return Ok(item);
    }
    merge_items(Some(base), &item, &now, MergePolicy::LastWriterWins).map_err(|fields| {
        PassError::Conflict {
            item_id: id,
            fields,
        }
    })
}

impl Session {
    pub fn new(net: Net) -> Self {
        let auth = AuthSession::new(net.clone());
        Self {
            sync: new_client(&net, auth.entry_key()),
            auth,
            net,
            rows: Vec::new(),
            unread: 0,
            local: None,
            local_file: None,
            online: std::cell::Cell::new(true),
            over: Arc::new(AtomicBool::new(false)),
            waiting: Arc::default(),
        }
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

    /// This sign-in over a client of its own, to read who is signed in without keeping the session from other jobs. It
    /// has the token and no key. `None` in a local vault and without a token.
    pub fn reader(&self) -> Option<AuthSession<Net>> {
        if self.is_local() {
            return None;
        }
        let token = zeroize::Zeroizing::new(self.token()?);
        let mut auth = AuthSession::new(self.net.apart(&token)?);
        auth.adopt_session(&token);
        Some(auth)
    }

    /// The account's plan state. None in a local vault, and on an older server until it refuses (`Full`).
    pub fn pass_state(&self) -> Option<PassState> {
        if self.is_local() {
            None
        } else {
            self.net.pass_state()
        }
    }

    /// A client of this session over a `Net` whose requests stop once this session is locked.
    pub(crate) fn until_lock(&self) -> Net {
        self.net.until(self.over.clone())
    }

    /// True once this session was locked; a new one is put in place at each lock.
    pub(crate) fn over(&self) -> Arc<AtomicBool> {
        self.over.clone()
    }

    /// A client for one vault, beside the session: the same token and plan, only this vault's key. For work that runs
    /// without holding the session. `None` in a local vault or when this vault's key is not here.
    pub(crate) fn beside(&self, vault: &Uuid) -> Option<Client> {
        self.beside_on(vault, self.until_lock())
    }

    /// `beside` for an upload: after a lock it can still take back a file it did not finish.
    pub(crate) fn beside_upload(&self, vault: &Uuid) -> Option<Client> {
        self.beside_on(vault, self.net.until_own(self.over.clone()))
    }

    fn beside_on(&self, vault: &Uuid, net: Net) -> Option<Client> {
        if self.is_local() {
            return None;
        }
        let key = VaultKey::from_bytes(*self.sync.vault_key(vault)?.as_bytes());
        let mut c = new_client(&net, self.auth.entry_key());
        c.add_vault_key(*vault, key);
        c.set_pass_state(self.pass_state());
        c.set_vault_rows(self.rows.clone());
        Some(c)
    }

    fn offline_plan(&self) -> bool {
        self.pass_state() == Some(PassState::Offline)
    }

    /// Tell the sync client the state last known: what it does with an empty list depends on it.
    fn tell_client(&mut self) {
        self.sync.set_pass_state(self.pass_state());
    }

    /// What a paired browser extension needs to unlock beside this app: the live master key and session token,
    /// for `email`'s account. `None` while locked or without a session. Built at send time, never stored.
    pub fn handoff(&self, email: &str) -> Option<beebeeb_pass::pair::Handoff> {
        if self.local.is_some() {
            return None;
        }
        let master = MasterKey::from_bytes(*self.auth.master_key()?.to_bytes());
        let token = zeroize::Zeroizing::new(self.token()?);
        Some(beebeeb_pass::pair::Handoff {
            master,
            token,
            account: beebeeb_pass::pair::account_tag(email),
        })
    }

    pub fn unlock(&mut self, master: &MasterKey) -> Result<(), PassError> {
        self.auth.unlock(master)
    }

    /// Drop every key and every plaintext item; the sign-in stays.
    pub fn lock(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        self.over = Arc::new(AtomicBool::new(false));
        beebeeb_pass::lock::lock(&mut self.auth);
        self.sync.lock();
        self.sync = new_client(&self.net, self.auth.entry_key());
        self.rows.clear();
        self.unread = 0;
        self.local = None;
        self.local_file = None;
    }

    /// Unlock with the PIN: the server counts the tries. `Ok(Err(..))` is a wrong or exhausted PIN.
    pub fn pin_unlock(
        &self,
        record: &beebeeb_pass::pin::PinRecord,
        pin: &str,
        device_id: &str,
    ) -> Result<Result<MasterKey, beebeeb_pass::pin::PinFailure>, PassError> {
        if self.local.is_some() {
            return Err(PassError::Auth("no PIN in local mode".into()));
        }
        block_on(beebeeb_pass::pin::pin_unlock(
            self.auth.driver(),
            record,
            pin,
            device_id,
        ))
    }

    /// End the account session only: keys dropped and the session revoked, while the sync client and the local
    /// vault stay as they are (an upgrade that is cancelled while local mode is open).
    pub fn end_account(&mut self) -> Ended {
        let token = self.token();
        beebeeb_pass::lock::lock(&mut self.auth);
        self.forget(token)
    }

    /// Lock the vault that is open. Next to an offline vault only "Turn on sync" signs in, and nothing here keeps that
    /// sign-in: it ends too. After the switch the session is the account's, and stays.
    pub fn lock_vault(&mut self) -> Ended {
        if self.is_local() && self.auth.has_sign_in() {
            return self.sign_out();
        }
        self.lock();
        Ended(None)
    }

    pub fn sign_out(&mut self) -> Ended {
        let token = self.token();
        self.lock();
        self.forget(token)
    }

    /// Forgets the sign-in here. The lock before it dropped the token along with the keys, and the server only ends the
    /// session whose token comes with the request: the answer does that, best effort.
    fn forget(&mut self, token: Option<String>) -> Ended {
        let Some(token) = token.filter(|_| self.auth.is_signed_in()) else {
            self.auth.sign_out();
            return Ended(None);
        };
        if let Some(net) = self.net.apart(&token) {
            self.auth.sign_out();
            return Ended(Some(net));
        }
        self.auth.adopt_token_only(&token);
        block_on(self.auth.sign_out_remote());
        Ended(None)
    }

    pub fn is_local(&self) -> bool {
        self.local.is_some()
    }

    pub fn local_root(&self) -> Option<&LocalRoot> {
        self.local.as_ref()
    }

    /// The key every vault key is wrapped under: the local root's in local mode, else the account's.
    pub fn root(&self) -> Result<&ProductKey, PassError> {
        match &self.local {
            Some(l) => Ok(l.pass_root()),
            None => self.auth.pass_root(),
        }
    }

    /// Open the on-device vaults (creating "Personal" when there is none). No request, no `Net`.
    pub fn open_local(
        &mut self,
        root: LocalRoot,
        store: LocalTransport<FsBackend>,
    ) -> Result<OpenVault, PassError> {
        let file = block_on(LocalRootFile::load(store.backend()));
        let mut client = SyncClient::new(
            AnyTransport::Local(store),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        )
        .with_entry_key(root.entry_key());
        let mut infos = block_on(client.list_vaults(root.pass_root()))?;
        if !infos.iter().any(|v| v.role == Role::Owner) {
            block_on(client.create_new_vault(
                root.pass_root(),
                &VaultMeta {
                    name: PERSONAL.into(),
                    icon: String::new(),
                    color: String::new(),
                },
            ))?;
            infos = block_on(client.list_vaults(root.pass_root()))?;
        }
        for v in &infos {
            block_on(client.pull(&v.id))?;
        }
        self.rows = client.vault_rows().to_vec();
        client.set_last_synced(now_ms());
        self.sync = client;
        self.local = Some(root);
        self.local_file = file.ok().flatten();
        self.online.set(true);
        self.settle_entries();
        self.view(true)
    }

    /// Keeps the fields of the Beebeeb Pass entries in the vaults you own in their own envelope. No request when there is
    /// nothing to do. What could not be written now is tried again at the next load, so this never stops a vault from
    /// opening.
    pub(crate) fn settle_entries(&mut self) {
        if !MOVE_BY_ITSELF {
            return;
        }
        // An ended plan takes no writes: the first load with a plan does this.
        if matches!(
            self.pass_state(),
            Some(PassState::ReadOnly | PassState::Offline)
        ) {
            return;
        }
        let owned: Vec<Uuid> = self
            .sync
            .vault_rows()
            .iter()
            .filter(|r| r.role == Role::Owner)
            .map(|r| r.id)
            .collect();
        // Field-wise, so `self.sync` stays free to borrow mutably.
        let root = match &self.local {
            Some(l) => l.pass_root(),
            None => match self.auth.pass_root() {
                Ok(root) => root,
                Err(_) => return, // locked: nothing is open
            },
        };
        let auth = self.local.is_none().then_some(&self.auth);
        let _ = block_on(seal_open_entries(auth, &mut self.sync, root, &owned, false));
    }

    /// The owned vaults: id, name, item count.
    pub fn vaults(&self) -> Vec<(Uuid, String, usize)> {
        self.vaults_shown()
            .into_iter()
            .filter(|v| v.3 == Role::Owner)
            .map(|(id, name, n, _)| (id, name, n))
            .collect()
    }

    /// Every vault, also those of others: id, name, item count and what this account may do in it. Your own come first.
    /// For what is only shown; what writes, counts or copies your own vaults asks `vaults`.
    pub fn vaults_shown(&self) -> Vec<(Uuid, String, usize, Role)> {
        let mut out: Vec<_> = self
            .rows
            .iter()
            .filter_map(|r| {
                let meta = self.sync.open_vault_meta(&r.id, &r.encrypted_meta).ok()?;
                let n = self.sync.cache().count_live(&r.id).ok()?;
                Some((r.id, meta.name, n, r.role))
            })
            .collect();
        out.sort_by_key(|v| v.3 != Role::Owner);
        out
    }

    /// This account left a vault of somebody else: its key and items go from memory and from the copy on this computer.
    /// Nothing when it is not held here, also because Pass was locked meanwhile.
    pub fn leave_behind(&mut self, vault: &Uuid, dir: &Path) {
        if !self.rows.iter().any(|r| r.id == *vault) {
            return;
        }
        let _ = self.sync.drop_vault(vault);
        self.rows.retain(|r| r.id != *vault);
        if self.rows.is_empty() {
            Snapshot::erase(dir);
        } else if let Ok(snap) = self.snapshot() {
            let _ = snap.save(dir);
        }
    }

    /// Whether the vaults came from the server at the last load, not from the offline copy.
    pub fn is_online(&self) -> bool {
        self.online.get() && !self.offline_plan()
    }

    /// One vault by id, as the screens show it.
    pub fn view_vault(&self, id: &Uuid) -> Result<OpenVault, PassError> {
        let row = self
            .rows
            .iter()
            .find(|r| r.id == *id)
            .ok_or(PassError::Format("no vault".into()))?;
        self.view_row(row, self.online.get())
    }

    /// A fresh account client over this `Net`.
    pub fn account_client(&self) -> Client {
        new_client(&self.net, self.auth.entry_key())
    }

    /// One for "Turn on sync" and "Go offline": it waits when the server asks to slow down, and `waiting` can stop it,
    /// also before this client is made (`State::session_waiting` begins the job).
    pub fn patient_client(&self) -> SyncClient<HttpTransport<Patient<Net>>, MemoryCache> {
        SyncClient::new(
            HttpTransport(Patient::started(self.net.clone(), self.waiting.clone())),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        )
        .with_entry_key(self.auth.entry_key())
    }

    /// Leave local mode: drop the local client and root, then load the account (the upgrade unlocked the auth).
    /// The local vault is put back when the account cannot be loaded (po-91), so a failed switch changes nothing.
    pub fn switch_to_account(&mut self) -> Result<(OpenVault, Snapshot), PassError> {
        let old_sync =
            std::mem::replace(&mut self.sync, new_client(&self.net, self.auth.entry_key()));
        let old_local = self.local.take();
        let old_rows = std::mem::take(&mut self.rows);
        let old_unread = self.unread;
        let r = self.load_online();
        if r.is_err() {
            self.sync = old_sync;
            self.local = old_local;
            self.rows = old_rows;
            self.unread = old_unread;
        } else {
            self.local_file = None;
        }
        r
    }

    /// The local root, the account's sign-in and the local sync client together (the upgrade reads the local
    /// root while it writes through the client). `None` outside local mode.
    pub fn with_upgrade_parts<R>(
        &mut self,
        f: impl FnOnce(&LocalRoot, &AuthSession<Net>, &mut Client) -> R,
    ) -> Option<R> {
        let root = self.local.as_ref()?;
        Some(f(root, &self.auth, &mut self.sync))
    }

    /// Pull the server's vaults (creating "Personal" on a new account) and show the first one you own.
    pub fn load_online(&mut self) -> Result<(OpenVault, Snapshot), PassError> {
        self.tell_client();
        let mut list = block_on(self.sync.transport().list_vaults())?;
        // A list without anything, while vaults were held and the plan may not be full, is not the truth yet:
        // the server hides them from an ended plan. Ask about each held one; a refused list keeps them.
        if list.vaults.is_empty()
            && !self.sync.vault_rows().is_empty()
            && self.pass_state() != Some(PassState::Full)
        {
            let (kept, live) = block_on(self.sync.list_rows())?;
            if !live {
                self.rows = kept;
                return Ok((self.view(true)?, Snapshot::default()));
            }
            // Every held vault is gone: go on with the empty list.
            list.vaults = kept;
        }
        if !list.vaults.iter().any(|r| r.role == Role::Owner) {
            // Travel mode hides vaults from the list: an empty list then is not a new account. Never create
            // "Personal" over it; show an empty state.
            // A server without the settings route (404) has no travel mode; any other failure stops here.
            let travelling = match block_on(travel_state(&self.auth)) {
                Err(PassError::Transport(TransportError::Http { status: 404, .. })) => false,
                other => other?,
            };
            if travelling {
                return self.travel_empty(list.vaults);
            }
            // Another device may have made it meanwhile, or Travel mode was turned off between the two questions.
            list = block_on(self.sync.transport().list_vaults())?;
        }
        if !list.vaults.iter().any(|r| r.role == Role::Owner) {
            // Field-wise, so `self.sync` stays free to borrow mutably.
            let root = match &self.local {
                Some(l) => l.pass_root(),
                None => self.auth.pass_root()?,
            };
            match block_on(self.sync.create_new_vault(
                root,
                &VaultMeta {
                    name: PERSONAL.into(),
                    icon: String::new(),
                    color: String::new(),
                },
            )) {
                Ok(_) => list = block_on(self.sync.transport().list_vaults())?,
                // The plan does not let one be made: go on with the list as it is. Every other error is the error.
                Err(e) if e.plan_refusal().is_some() => {}
                Err(e) => return Err(e),
            }
        }
        self.pull_rows(&mut list.vaults)?;
        self.drop_unlisted(&list.vaults);
        self.rows = list.vaults;
        self.sync.set_vault_rows(self.rows.clone());
        self.sync.set_last_synced(now_ms());
        if self.rows.is_empty() {
            return Ok((OpenVault::nothing(), Snapshot::default()));
        }
        self.settle_entries();
        self.current(true)
    }

    /// Take the key of each vault and pull its items. A vault of somebody else that can't be read leaves `rows`, so that it
    /// never keeps the others shut. A key wrap that does not open stays an error for every vault: that wrap is your own, so
    /// the words are wrong.
    fn pull_rows(&mut self, rows: &mut Vec<VaultRow>) -> Result<(), PassError> {
        let mut unread = Vec::new();
        for row in rows.iter() {
            let key = unwrap_vault_key(self.root()?, &row.id, &unb64(&row.wrapped_key)?)?;
            // Another key under the same id: the vault was deleted and made again ("Go offline", then "Turn on sync"), and
            // counts its changes from the start. What is held is of the old one: read all of it.
            let held = self.sync.vault_key(&row.id);
            if held.is_some_and(|k| k.as_bytes() != key.as_bytes()) {
                self.sync.drop_vault(&row.id)?;
            }
            self.sync.add_vault_key(row.id, key);
            let pulled = block_on(self.sync.pull(&row.id)).map(|_| ());
            if row.role == Role::Owner {
                pulled?;
                continue;
            }
            let read = pulled.and_then(|()| {
                self.sync
                    .open_vault_meta(&row.id, &row.encrypted_meta)
                    .map(|_| ())
            });
            match read {
                Ok(()) => {}
                Err(e) if e.is_unreadable() => unread.push(row.id),
                Err(e) => return Err(e),
            }
        }
        for id in &unread {
            let _ = self.sync.drop_vault(id);
        }
        rows.retain(|r| !unread.contains(&r.id));
        self.unread = unread.len();
        Ok(())
    }

    /// How many vaults of others the last load left out because they could not be read.
    pub fn unread_shared(&self) -> usize {
        self.unread
    }

    /// Load from nothing, as a first load: drops what is held in memory first, and puts it back when the server
    /// cannot be loaded.
    pub fn load_from_start(&mut self) -> Result<(OpenVault, Snapshot), PassError> {
        let old_sync =
            std::mem::replace(&mut self.sync, new_client(&self.net, self.auth.entry_key()));
        let old_rows = std::mem::take(&mut self.rows);
        let old_unread = self.unread;
        let r = self.load_online();
        if r.is_err() {
            self.sync = old_sync;
            self.rows = old_rows;
            self.unread = old_unread;
        }
        r
    }

    /// Travel mode on and no vault of ours is visible: nothing is shown, and the copy holds only what the
    /// server still lists (the safe vaults, if any).
    fn travel_empty(
        &mut self,
        mut rows: Vec<VaultRow>,
    ) -> Result<(OpenVault, Snapshot), PassError> {
        self.pull_rows(&mut rows)?;
        self.drop_unlisted(&rows);
        self.rows = rows;
        self.sync.set_vault_rows(self.rows.clone());
        self.sync.set_last_synced(now_ms());
        // These came from the server, also when the load began with the copy.
        self.online.set(true);
        let snap = if self.rows.is_empty()
            && matches!(
                self.pass_state(),
                Some(PassState::ReadOnly | PassState::Offline)
            ) {
            Snapshot::default()
        } else {
            self.snapshot()?
        };
        Ok((
            OpenVault::new(
                "Travel mode".into(),
                Uuid::nil(),
                Vec::new(),
                !self.offline_plan(),
            )
            .synced(last_synced(&self.sync)),
            snap,
        ))
    }

    /// Drop from the in-memory cache every vault we held that the server no longer lists (removed by its
    /// owner), so neither the screens nor the offline copy keep its items.
    fn drop_unlisted(&mut self, listed: &[VaultRow]) {
        let gone: Vec<Uuid> = self
            .rows
            .iter()
            .map(|r| r.id)
            .filter(|id| !listed.iter().any(|r| r.id == *id))
            .collect();
        for id in gone {
            let _ = self.sync.drop_vault(&id);
        }
    }

    /// Forget every vault and item held in memory; the keys of the sign-in stay (unlike `lock`).
    pub fn forget_vaults(&mut self) {
        self.sync.lock();
        self.sync = new_client(&self.net, self.auth.entry_key());
        self.rows.clear();
        self.unread = 0;
    }

    /// Rebuild from the offline copy: nothing goes over the network. The client is built around a cache filled
    /// from the copy, so a later online pull only fetches what changed since.
    pub fn load_offline(&mut self, snap: &Snapshot) -> Result<(OpenVault, Snapshot), PassError> {
        let mut client = new_client(&self.net, self.auth.entry_key());
        snapshot_load(&mut client, self.root()?, &snap.0)?;
        self.rows = client.vault_rows().to_vec();
        self.unread = 0;
        self.sync = client;
        self.tell_client();
        self.current(false)
    }

    /// The copy on this device opened ahead of the server: as `load_offline`, but the vault counts as online (no
    /// offline line while the server is asked) and carries `behind`. No new snapshot is made.
    pub fn open_copy(&mut self, snap: &Snapshot) -> Result<OpenVault, PassError> {
        let mut client = new_client(&self.net, self.auth.entry_key());
        snapshot_load(&mut client, self.root()?, &snap.0)?;
        self.rows = client.vault_rows().to_vec();
        self.unread = 0;
        self.sync = client;
        self.tell_client();
        self.online.set(true);
        let mut open = self.view(true)?;
        open.behind = true;
        Ok(open)
    }

    /// The vault the screens show: the first one this account owns.
    pub(crate) fn view(&self, online: bool) -> Result<OpenVault, PassError> {
        let row = self
            .rows
            .iter()
            .find(|r| r.role == Role::Owner)
            .or_else(|| self.rows.first())
            .ok_or(PassError::Format("no vault".into()))?;
        self.view_row(row, online)
    }

    fn view_row(&self, row: &VaultRow, online: bool) -> Result<OpenVault, PassError> {
        let meta = self.sync.open_vault_meta(&row.id, &row.encrypted_meta)?;
        // The screens never hold the key entry's words or password (`entry_guard`).
        let items = self
            .full_items(&row.id)?
            .into_iter()
            .map(|(id, item)| {
                let mut out = entry_guard::withhold(&item);
                if let Some(words) = key_entry_words(&item)
                    && let Some(opens) = self.opens_here(&words)
                {
                    out.extra.insert(OPENS_HERE.into(), opens.into());
                }
                (id, out)
            })
            .collect();
        let mut open = OpenVault::new(meta.name, row.id, items, online && !self.offline_plan())
            .synced(last_synced(&self.sync));
        open.received = row.role != Role::Owner;
        open.role = row.role;
        Ok(open)
    }

    /// Whether these 12 words open the local vault: only its own ones do. They are read from their seal for this, which is
    /// quick; deriving a key from `words` takes a second. `None`: no local vault, or its own words could not be read.
    fn opens_here(&self, words: &str) -> Option<bool> {
        let own = self
            .local
            .as_ref()?
            .phrase(self.local_file.as_ref()?)
            .ok()?;
        Some(normalize_words(words) == normalize_words(&own))
    }

    /// A vault's items as stored, the key entry with its secrets: for what writes a file or checks them, never
    /// for the screens (they get `view_row`'s withheld copy).
    pub fn full_items(&self, vault: &Uuid) -> Result<Vec<(Uuid, Item)>, PassError> {
        Ok(self
            .sync
            .cache()
            .list_items(vault)?
            .into_iter()
            .map(|(id, c)| (id, c.item))
            .collect())
    }

    /// One item as stored (see `full_items`).
    pub fn full_item(&self, vault: &Uuid, id: &Uuid) -> Result<Option<Item>, PassError> {
        Ok(self.sync.cache().get_item(vault, id)?.map(|c| c.item))
    }

    /// This item has content this version can't read: what is held of it stays, and nothing writes it.
    pub fn is_unread(&self, vault: &Uuid, id: &Uuid) -> bool {
        self.sync.is_unread(vault, id)
    }

    fn snapshot(&self) -> Result<Snapshot, PassError> {
        if self.local.is_some() {
            return Ok(Snapshot::default());
        }
        snapshot_export(&self.sync).map(Snapshot)
    }

    /// The vault the screens show, and the offline copy of everything, from what is in memory now.
    pub fn current(&self, online: bool) -> Result<(OpenVault, Snapshot), PassError> {
        self.online.set(online);
        Ok((self.view(online)?, self.snapshot()?))
    }

    /// `current` for the vault something was written in, which need not be the first one.
    pub fn current_of(
        &self,
        vault: &Uuid,
        online: bool,
    ) -> Result<(OpenVault, Snapshot), PassError> {
        let (first, snap) = self.current(online)?;
        Ok((self.view_vault(vault).unwrap_or(first), snap))
    }

    /// Save one item to the server, merging field by field on a conflict. Call `current` for the new state.
    /// Of the key entry only the flags and tags are written (`entry_guard::guard_write`).
    pub fn put(&mut self, vault: &Uuid, id: Uuid, item: Item) -> Result<(), PassError> {
        let item = guard_write(self.full_item(vault, &id)?.as_ref(), item)?;
        block_on(self.sync.save_item(vault, &id, item)).map(|_| ())
    }

    /// Save an item read from an import file. It holds full values, so it may bring the key entry back; it never
    /// writes over one, and never writes a screen's withheld copy. The answer says whether it was already here.
    pub fn put_imported(
        &mut self,
        vault: &Uuid,
        id: Uuid,
        mut item: Item,
    ) -> Result<Brought, PassError> {
        if item.extra.contains_key(entry_guard::WITHHELD) {
            return Err(beebeeb_pass::model::key_entry_protected());
        }
        if let Some(mut here) = self.full_item(vault, &id)? {
            // The id is made from what the file says: this very item came in before. What it got in Pass since (files, a
            // newer password, its history) stays; the file never writes over it. One in Trash only comes out of it.
            // An item that is in the trash of the file itself stays there.
            if is_protected(&here) || here.trashed.is_none() || item.trashed.is_some() {
                return Ok(Brought::Here);
            }
            here.trashed = None;
            here.updated = item.updated;
            item = here;
        }
        block_on(self.sync.save_item(vault, &id, item)).map(|_| Brought::In)
    }

    /// Save an edit made from `base`, the copy the screen showed. A pull that landed since moved the cache on, so
    /// the edit is first merged with what is there now; without that the save undoes the other device's change.
    pub fn put_edit(
        &mut self,
        vault: &Uuid,
        id: Uuid,
        item: Item,
        base: &Item,
    ) -> Result<(), PassError> {
        let item = match self.sync.cache().get_item(vault, &id)? {
            Some(now) => onto_stored(id, now.item, item, base)?,
            None => item,
        };
        self.put(vault, id, item)
    }

    /// `put_edit` for an item that must still exist (favourite, archive, trash, restore): it is looked up on the server
    /// first. One that was deleted for good is not written back, its files are gone too: false, and nothing is saved.
    pub fn put_existing(
        &mut self,
        vault: &Uuid,
        id: Uuid,
        item: &Item,
        base: &Item,
    ) -> Result<bool, PassError> {
        let mut last = None;
        for _ in 0..3 {
            block_on(self.sync.pull(vault))?;
            let Some(now) = self.sync.cache().get_item(vault, &id)? else {
                return Ok(false);
            };
            let next = onto_stored(id, now.item.clone(), item.clone(), base)?;
            let next = guard_write(Some(&now.item), next)?;
            // `Surface`: a change or a delete that lands in between comes back here, it is never written over.
            match block_on(self.sync.save_item_from(
                vault,
                &id,
                next,
                Some(now.item),
                now.revision,
                MergePolicy::Surface,
            )) {
                Ok(_) => return Ok(true),
                Err(e @ PassError::Conflict { .. }) => last = Some(e),
                Err(e) => return Err(e),
            }
        }
        last.map_or(Ok(false), Err)
    }

    /// The sign-in and the sync client, for the crate's sharing and Send calls (`flow::share`, `flow::send`).
    pub fn with_parts<R>(&mut self, f: impl FnOnce(&AuthSession<Net>, &mut Client) -> R) -> R {
        self.tell_client();
        f(&self.auth, &mut self.sync)
    }

    /// For each of these entries "Beebeeb Pass" of an import file why it may not go into `vault`, if it may not
    /// (`entry_guard::keep_entries_out`). A local vault has no account to ask.
    pub fn keep_entries_out(
        &mut self,
        vault: &Uuid,
        entries: &[Item],
    ) -> Result<Vec<Option<&'static str>>, PassError> {
        let (root, auth) = match &self.local {
            Some(l) => (l.pass_root(), None),
            None => (self.auth.pass_root()?, Some(&self.auth)),
        };
        Ok(block_on(entry_guard::keep_entries_out(
            auth,
            &mut self.sync,
            root,
            vault,
            entries,
        )))
    }

    /// Deletes for good what has been in the trash for 30 days, by the crate's rule (`beebeeb_pass::trash`). `keep` stays.
    /// Only after an online load or in local mode, never on an offline copy.
    pub fn empty_old_trash(&mut self, dir: &Path, keep: &[Uuid]) -> Swept {
        self.tell_client();
        if matches!(
            self.pass_state(),
            Some(PassState::ReadOnly | PassState::Offline)
        ) {
            pause_trash(dir);
            return Swept {
                changed: false,
                more: false,
            };
        }
        if !self.online.get() || self.rows.is_empty() {
            return Swept {
                changed: false,
                more: false,
            };
        }
        let path = dir.join(TRASH_WATCH);
        let mut watch = TrashWatch::from_bytes(std::fs::read(&path).ok().as_deref());
        let time = TrashTime {
            device_ms: i64::try_from(now_ms()).unwrap_or(0),
            // A vault without an account asks no server; a time left over from an earlier sign-in is not used.
            server_ms: self
                .local
                .is_none()
                .then(|| self.net.server_now_ms())
                .flatten(),
        };
        let before = self.revisions();
        let gone = block_on(self.sync.empty_old_trash(&mut watch, time, keep));
        if let Ok(bytes) = watch.to_bytes() {
            let _ = write_atomic(&path, &bytes);
        }
        Swept {
            changed: !gone.is_empty() || self.revisions() != before,
            more: gone.len() >= TRASH_ERASE_MAX,
        }
    }

    /// How far each vault was pulled.
    fn revisions(&self) -> Vec<u64> {
        let cache = self.sync.cache();
        let of = |r: &VaultRow| cache.vault_revision(&r.id).unwrap_or(0);
        self.rows.iter().map(of).collect()
    }

    pub fn is_unlocked(&self) -> bool {
        self.auth.is_unlocked()
    }
}

#[cfg(test)]
mod upgrade_tests {
    use super::upgrade;

    #[test]
    fn an_old_copy_gains_a_version_and_a_never_synced_time() {
        let new = upgrade(br#"{"vaults":[]}"#).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&new).unwrap();
        assert_eq!(
            (v["v"].as_u64(), v["last_synced"].as_u64()),
            (Some(1), Some(0))
        );
        assert!(upgrade(&new).is_none(), "a current copy is left alone");
        assert!(upgrade(b"not json").is_none());
    }
}

#[cfg(test)]
mod local_tests {
    use beebeeb_pass::local::{LocalRoot, LocalRootFile};
    use beebeeb_pass::model::{Item, ItemType};

    use super::*;
    use crate::net::fake::Server;

    const PW: &str = "correct horse battery staple 91!";

    fn titles(v: &OpenVault) -> Vec<String> {
        let mut t: Vec<String> = v.items.iter().map(|(_, i)| i.title.clone()).collect();
        t.sort();
        t
    }

    fn open(dir: &Path, server: &Server, create: bool) -> (Session, OpenVault) {
        let mut sess = Session::new(Net::new(server.clone()));
        let backend = || FsBackend::new(dir);
        let root = if create {
            let (root, file) = LocalRoot::create(PW, 0).unwrap();
            block_on(file.save(&backend())).unwrap();
            root
        } else {
            let file: LocalRootFile = block_on(LocalRootFile::load(&backend())).unwrap().unwrap();
            LocalRoot::open_password(&file, PW).unwrap()
        };
        let store = block_on(LocalTransport::open(backend())).unwrap();
        let v = sess.open_local(root, store).unwrap();
        (sess, v)
    }

    #[test]
    fn local_vault_survives_lock_and_reopen_without_a_request() {
        let dir = std::env::temp_dir().join(format!("bbpass-sess-{}", Uuid::new_v4()));
        let server = Server::default();
        let (mut sess, v) = open(&dir, &server, true);
        assert!(sess.is_local() && v.name == "Personal");
        for t in ["one", "two"] {
            sess.put(&v.vault_id, Uuid::new_v4(), Item::new(ItemType::Note, t, 1))
                .unwrap();
        }
        let (cur, snap) = sess.current(true).unwrap();
        assert_eq!(titles(&cur), ["one", "two"]);
        assert!(snap.is_empty(), "cache.json is account-only");
        assert!(sess.handoff("a@b.c").is_none());
        sess.lock();
        assert!(!sess.is_local() && sess.local_root().is_none());

        let (sess2, v2) = open(&dir, &server, false);
        assert_eq!(titles(&v2), ["one", "two"]);
        assert_eq!(sess2.vaults().len(), 1);
        assert_eq!(server.calls(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn view_vault_shows_each_local_vaults_items() {
        let dir = std::env::temp_dir().join(format!("bbpass-sess-{}", Uuid::new_v4()));
        let server = Server::default();
        let (mut sess, v) = open(&dir, &server, true);
        let root = sess.local.as_ref().unwrap().pass_root();
        let (second, _) = block_on(sess.sync.create_new_vault(
            root,
            &VaultMeta {
                name: "Work".into(),
                icon: String::new(),
                color: String::new(),
            },
        ))
        .unwrap();
        let infos = block_on(sess.sync.list_vaults(root)).unwrap();
        sess.rows = sess.sync.vault_rows().to_vec();
        assert_eq!(infos.len(), 2);
        sess.put(
            &v.vault_id,
            Uuid::new_v4(),
            Item::new(ItemType::Note, "p", 1),
        )
        .unwrap();
        sess.put(&second, Uuid::new_v4(), Item::new(ItemType::Note, "w", 1))
            .unwrap();
        assert_eq!(titles(&sess.view_vault(&v.vault_id).unwrap()), ["p"]);
        assert_eq!(titles(&sess.view_vault(&second).unwrap()), ["w"]);
        let mut names: Vec<_> = sess.vaults().into_iter().map(|(_, n, c)| (n, c)).collect();
        names.sort();
        assert_eq!(
            names,
            [("Personal".to_string(), 1), ("Work".to_string(), 1)]
        );
        assert_eq!(server.calls(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_shared_vault_is_shown_after_your_own_and_is_never_one_of_them() {
        let dir = std::env::temp_dir().join(format!("bbpass-sess-{}", Uuid::new_v4()));
        let server = Server::default();
        let (mut sess, v) = open(&dir, &server, true);
        let root = sess.local.as_ref().unwrap().pass_root();
        let (shared, _) = block_on(sess.sync.create_new_vault(
            root,
            &VaultMeta {
                name: "Ops".into(),
                icon: String::new(),
                color: String::new(),
            },
        ))
        .unwrap();
        block_on(sess.sync.list_vaults(root)).unwrap();
        sess.rows = sess.sync.vault_rows().to_vec();
        for r in &mut sess.rows {
            if r.id == shared {
                r.role = Role::Viewer;
            }
        }
        // Whatever order the server gives.
        sess.rows.sort_by_key(|r| r.role == Role::Owner);
        let own: Vec<Uuid> = sess.vaults().into_iter().map(|(id, ..)| id).collect();
        assert_eq!(own, [v.vault_id]);
        let shown: Vec<_> = sess
            .vaults_shown()
            .into_iter()
            .map(|(id, _, _, role)| (id, role))
            .collect();
        assert_eq!(shown, [(v.vault_id, Role::Owner), (shared, Role::Viewer)]);
        assert!(sess.view_vault(&shared).unwrap().only_look());
        assert!(!sess.view_vault(&v.vault_id).unwrap().only_look());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn po90_end_account_leaves_the_local_vault_alone() {
        let dir = std::env::temp_dir().join(format!("bbpass-sess-{}", Uuid::new_v4()));
        let server = Server::default();
        let (mut sess, v) = open(&dir, &server, true);
        sess.adopt_session("tok");
        sess.put(
            &v.vault_id,
            Uuid::new_v4(),
            Item::new(ItemType::Note, "kept", 1),
        )
        .unwrap();
        assert!(sess.auth().is_signed_in());
        sess.end_account().tell();
        assert!(!sess.auth().is_signed_in() && !sess.is_unlocked());
        assert!(sess.is_local(), "local mode stays");
        let (cur, _) = sess.current(true).unwrap();
        assert_eq!(titles(&cur), ["kept"]);
        sess.put(
            &v.vault_id,
            Uuid::new_v4(),
            Item::new(ItemType::Note, "more", 2),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
