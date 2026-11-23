//! The signed-in side: sign-in, unlock, sync and the offline copy, over `beebeeb-pass`.
//!
//! `Session` owns the `AuthSession` (OPAQUE sign-in through core), the `SyncClient` and the keys. Every method
//! blocks, so the app calls them from a worker thread. The offline copy (`Snapshot`) is ciphertext only: the
//! server's own vault rows and re-sealed item envelopes, readable again with the master key and nothing else.

use std::path::Path;

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::api::{PassTransport, Role, VaultRow, unb64};
use beebeeb_pass::auth::{AuthSession, SignInOutcome};
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::envelope::unwrap_vault_key;
use beebeeb_pass::error::{PassError, TransportError};
use beebeeb_pass::http::HttpTransport;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, VaultMeta};
use beebeeb_pass::snapshot::{last_synced, snapshot_export, snapshot_load};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::travel::travel_state;
use uuid::Uuid;

use crate::keybag::write_atomic;
use crate::net::{Net, block_on};
use crate::store::OpenVault;

const SNAPSHOT: &str = "cache.json";
const PERSONAL: &str = "Personal";

type Client = SyncClient<HttpTransport<Net>, MemoryCache>;

/// The offline copy: the crate's snapshot bytes (envelopes as the server holds them and the time of the last
/// sync; no plaintext and no key).
#[derive(Clone, Default)]
pub struct Snapshot(Vec<u8>);

impl Snapshot {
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
}

fn new_client(net: &Net) -> Client {
    SyncClient::new(
        HttpTransport(net.clone()),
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
    }

    /// Unlock with the PIN: the server counts the tries. `Ok(Err(..))` is a wrong or exhausted PIN.
    pub fn pin_unlock(
        &self,
        record: &beebeeb_pass::pin::PinRecord,
        pin: &str,
        device_id: &str,
    ) -> Result<Result<MasterKey, beebeeb_pass::pin::PinFailure>, PassError> {
        block_on(beebeeb_pass::pin::pin_unlock(
            self.auth.driver(),
            record,
            pin,
            device_id,
        ))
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
            let root = self.auth.pass_root()?;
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
            let key = unwrap_vault_key(self.auth.pass_root()?, &row.id, &unb64(&row.wrapped_key)?)?;
            self.sync.add_vault_key(row.id, key);
            block_on(self.sync.pull(&row.id))?;
        }
        self.rows = list.vaults;
        self.sync.set_vault_rows(self.rows.clone());
        self.sync.set_last_synced(now_ms());
        self.current(true)
    }

    /// Travel mode on and no vault of ours is visible: nothing is shown, and the copy holds only what the
    /// server still lists (the safe vaults, if any).
    fn travel_empty(&mut self, rows: Vec<VaultRow>) -> Result<(OpenVault, Snapshot), PassError> {
        for row in &rows {
            let key = unwrap_vault_key(self.auth.pass_root()?, &row.id, &unb64(&row.wrapped_key)?)?;
            self.sync.add_vault_key(row.id, key);
            block_on(self.sync.pull(&row.id))?;
        }
        self.rows = rows;
        self.sync.set_vault_rows(self.rows.clone());
        self.sync.set_last_synced(now_ms());
        Ok((
            OpenVault::new("Travel mode".into(), Uuid::nil(), Vec::new(), true)
                .synced(last_synced(&self.sync)),
            self.snapshot()?,
        ))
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
        snapshot_load(&mut client, self.auth.pass_root()?, &snap.0)?;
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
        snapshot_export(&self.sync).map(Snapshot)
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
