//! The signed-in side: sign-in, unlock, sync and the offline copy, over `beebeeb-pass`.
//!
//! `Session` owns the `AuthSession` (OPAQUE sign-in through core), the `SyncClient` and the keys. Every method
//! blocks, so the app calls them from a worker thread. The offline copy (`Snapshot`) is ciphertext only: the
//! server's own vault rows and re-sealed item envelopes, readable again with the master key and nothing else.

use std::path::Path;
use std::sync::Arc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::ProductKey;
use beebeeb_pass::api::{PassTransport, Role, VaultRow, unb64};
use beebeeb_pass::auth::{AuthSession, SignInOutcome};
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::envelope::unwrap_vault_key;
use beebeeb_pass::error::{PassError, TransportError};
use beebeeb_pass::http::HttpTransport;
use beebeeb_pass::local::LocalRoot;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, VaultMeta};
use beebeeb_pass::patient::{Patient, Waiting};
use beebeeb_pass::snapshot::{last_synced, snapshot_export, snapshot_load};
use beebeeb_pass::store::LocalTransport;
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::transport::AnyTransport;
use beebeeb_pass::travel::travel_state;
use uuid::Uuid;

use crate::keybag::write_atomic;
use crate::local::FsBackend;
use crate::net::{Net, block_on};
use crate::store::OpenVault;

const SNAPSHOT: &str = "cache.json";
const PERSONAL: &str = "Personal";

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
        write_atomic(&dir.join(SNAPSHOT), &self.0)
    }

    pub fn erase(dir: &Path) {
        let _ = crate::keybag::wipe_remove(&dir.join(SNAPSHOT));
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

pub struct Session {
    net: Net,
    pub(crate) auth: AuthSession<Net>,
    pub(crate) sync: Client,
    rows: Vec<VaultRow>,
    local: Option<LocalRoot>,
    /// The `online` of the last load, for `view_vault`.
    online: std::cell::Cell<bool>,
    /// The wait of a running "Turn on sync".
    pub waiting: Arc<Waiting>,
}

fn new_client(net: &Net) -> Client {
    SyncClient::new(
        AnyTransport::Remote(HttpTransport(net.clone())),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
}

fn now_ms() -> u64 {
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

impl Session {
    pub fn new(net: Net) -> Self {
        Self {
            auth: AuthSession::new(net.clone()),
            sync: new_client(&net),
            net,
            rows: Vec::new(),
            local: None,
            online: std::cell::Cell::new(true),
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
        beebeeb_pass::lock::lock(&mut self.auth);
        self.sync.lock();
        self.sync = new_client(&self.net);
        self.rows.clear();
        self.local = None;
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
    pub fn end_account(&mut self) {
        beebeeb_pass::lock::lock(&mut self.auth);
        block_on(self.auth.sign_out_remote());
    }

    pub fn sign_out(&mut self) {
        self.lock();
        // Revokes the session on the server (best effort), then forgets it here.
        block_on(self.auth.sign_out_remote());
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
        let mut client = SyncClient::new(
            AnyTransport::Local(store),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        );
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
        self.online.set(true);
        self.view(true)
    }

    /// The owned vaults: id, name, item count.
    pub fn vaults(&self) -> Vec<(Uuid, String, usize)> {
        self.rows
            .iter()
            .filter(|r| r.role == Role::Owner)
            .filter_map(|r| {
                let meta = self.sync.open_vault_meta(&r.id, &r.encrypted_meta).ok()?;
                let n = self.sync.cache().list_items(&r.id).ok()?.len();
                Some((r.id, meta.name, n))
            })
            .collect()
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
        new_client(&self.net)
    }

    /// One for "Turn on sync": it waits out the server's write limit.
    pub fn patient_client(&self) -> SyncClient<HttpTransport<Patient<Net>>, MemoryCache> {
        SyncClient::new(
            HttpTransport(Patient::new(self.net.clone(), self.waiting.clone())),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        )
    }

    /// Leave local mode: drop the local client and root, then load the account (the upgrade unlocked the auth).
    /// The local vault is put back when the account cannot be loaded (po-91), so a failed switch changes nothing.
    pub fn switch_to_account(&mut self) -> Result<(OpenVault, Snapshot), PassError> {
        let old_sync = std::mem::replace(&mut self.sync, new_client(&self.net));
        let old_local = self.local.take();
        let old_rows = std::mem::take(&mut self.rows);
        let r = self.load_online();
        if r.is_err() {
            self.sync = old_sync;
            self.local = old_local;
            self.rows = old_rows;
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
        let mut list = block_on(self.sync.transport().list_vaults())?;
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
            // Field-wise, so `self.sync` stays free to borrow mutably.
            let root = match &self.local {
                Some(l) => l.pass_root(),
                None => self.auth.pass_root()?,
            };
            block_on(self.sync.create_new_vault(
                root,
                &VaultMeta {
                    name: PERSONAL.into(),
                    icon: String::new(),
                    color: String::new(),
                },
            ))?;
            list = block_on(self.sync.transport().list_vaults())?;
        }
        for row in &list.vaults {
            let key = unwrap_vault_key(self.root()?, &row.id, &unb64(&row.wrapped_key)?)?;
            self.sync.add_vault_key(row.id, key);
            block_on(self.sync.pull(&row.id))?;
        }
        self.drop_unlisted(&list.vaults);
        self.rows = list.vaults;
        self.sync.set_vault_rows(self.rows.clone());
        self.sync.set_last_synced(now_ms());
        self.current(true)
    }

    /// Travel mode on and no vault of ours is visible: nothing is shown, and the copy holds only what the
    /// server still lists (the safe vaults, if any).
    fn travel_empty(&mut self, rows: Vec<VaultRow>) -> Result<(OpenVault, Snapshot), PassError> {
        for row in &rows {
            let key = unwrap_vault_key(self.root()?, &row.id, &unb64(&row.wrapped_key)?)?;
            self.sync.add_vault_key(row.id, key);
            block_on(self.sync.pull(&row.id))?;
        }
        self.drop_unlisted(&rows);
        self.rows = rows;
        self.sync.set_vault_rows(self.rows.clone());
        self.sync.set_last_synced(now_ms());
        Ok((
            OpenVault::new("Travel mode".into(), Uuid::nil(), Vec::new(), true)
                .synced(last_synced(&self.sync)),
            self.snapshot()?,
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

    /// One vault answered 403/404 or is unknown: purge it from the cache and the rows (so the next offline
    /// copy no longer holds it).
    pub fn purge_vault(&mut self, id: &Uuid) {
        let _ = self.sync.drop_vault(id);
        self.rows.retain(|r| r.id != *id);
    }

    /// Forget every vault and item held in memory; the keys of the sign-in stay (unlike `lock`).
    pub fn forget_vaults(&mut self) {
        self.sync.lock();
        self.sync = new_client(&self.net);
        self.rows.clear();
    }

    /// Rebuild from the offline copy: nothing goes over the network. The client is built around a cache filled
    /// from the copy, so a later online pull only fetches what changed since.
    pub fn load_offline(&mut self, snap: &Snapshot) -> Result<(OpenVault, Snapshot), PassError> {
        let mut client = new_client(&self.net);
        snapshot_load(&mut client, self.root()?, &snap.0)?;
        self.rows = client.vault_rows().to_vec();
        self.sync = client;
        self.current(false)
    }

    /// The vault the screens show: the first one this account owns.
    fn view(&self, online: bool) -> Result<OpenVault, PassError> {
        let row = self
            .rows
            .iter()
            .find(|r| r.role == Role::Owner)
            .ok_or(PassError::Format("no vault".into()))?;
        self.view_row(row, online)
    }

    fn view_row(&self, row: &VaultRow, online: bool) -> Result<OpenVault, PassError> {
        let meta = self.sync.open_vault_meta(&row.id, &row.encrypted_meta)?;
        let items = self
            .sync
            .cache()
            .list_items(&row.id)?
            .into_iter()
            .map(|(id, c)| (id, c.item))
            .collect();
        Ok(OpenVault::new(meta.name, row.id, items, online).synced(last_synced(&self.sync)))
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
        sess.end_account();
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
