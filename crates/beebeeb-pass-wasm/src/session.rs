//! `PassSession`: the JS-facing handle. Holds `pass_root` and the shared [`SyncClient`], which holds the
//! unwrapped vault keys, the cache and the merge policy.

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::PassError;
use beebeeb_pass::auth::{AuthSession, SignInOutcome};
use beebeeb_pass::cache::MemoryCache;
use beebeeb_pass::entry_seal::EntryKeySlot;
use beebeeb_pass::http::HttpTransport;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::Item;
use beebeeb_pass::peers::PeerStore;
use beebeeb_pass::sync::SyncClient;
use js_sys::Function;
use std::cell::RefCell;
use uuid::Uuid;
use wasm_bindgen::prelude::*;

use crate::driver::FetchDriver;
use crate::entry::Entries;

pub(crate) fn err<E: std::fmt::Display>(e: E) -> JsError {
    JsError::new(&e.to_string())
}
thread_local! {
    static END_FLAG: std::cell::RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>> =
        const { std::cell::RefCell::new(None) };
}

/// Any 401 on a pass call means the server ended the session: flag it so the session reads as closed
/// (`vault_closed`) and refuses calls at once. A 401 that carries `attempts_left` is a wrong PIN, not that.
fn note_401(e: &PassError) {
    if let PassError::Transport(beebeeb_pass::TransportError::Http { status: 401, body }) = e
        && !body.contains("attempts_left")
    {
        END_FLAG.with(|f| {
            if let Some(f) = f.borrow().as_ref() {
                f.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        });
    }
}

pub(crate) fn pe(e: PassError) -> JsError {
    note_401(&e);
    match e {
        // Machine-readable so the UI can re-pull and retry.
        PassError::Transport(beebeeb_pass::TransportError::Conflict { current_revision }) => {
            JsError::new(&format!("conflict:{current_revision}"))
        }
        e => err(e),
    }
}
/// `pe`, but an auth code goes out bare (`wrong_password`, not `auth: wrong_password`).
pub(crate) fn code_err(e: PassError) -> JsError {
    match e {
        PassError::Auth(code) => JsError::new(&code),
        e => pe(e),
    }
}
pub(crate) fn uuid(s: &str) -> Result<Uuid, JsError> {
    Uuid::parse_str(s).map_err(err)
}
pub(crate) fn to_js<T: serde::Serialize>(v: &T) -> Result<JsValue, JsError> {
    // JSON round trip keeps maps/objects plain and u64 revisions as numbers.
    js_sys::JSON::parse(&serde_json::to_string(v).map_err(err)?).map_err(|e| err(format!("{e:?}")))
}
pub(crate) fn item_from_js(item: &JsValue) -> Result<Item, JsError> {
    let json = js_sys::JSON::stringify(item)
        .map_err(|e| err(format!("{e:?}")))?
        .as_string()
        .ok_or_else(|| err("item is not JSON"))?;
    serde_json::from_str(&json).map_err(err)
}
pub(crate) fn now_ms() -> i64 {
    js_sys::Date::now() as i64
}

pub(crate) type Client = SyncClient<HttpTransport<FetchDriver>, MemoryCache>;

pub(crate) fn new_client(driver: &FetchDriver, slot: EntryKeySlot) -> Client {
    SyncClient::new(
        HttpTransport(driver.clone()),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
    .with_entry_key(slot)
}

#[wasm_bindgen]
pub struct PassSession {
    pub(crate) auth: AuthSession<FetchDriver>,
    pub(crate) client: Client,
    pub(crate) driver: FetchDriver,
    pub(crate) entries: Entries,
    /// The pin store of this session, see `share.rs`.
    pub(crate) peers: RefCell<PeerStore>,
    /// An import that waits for the server's write limit (`importContinue`). Items in the clear: a lock drops it.
    pub(crate) import_job: Option<crate::items::ImportJob>,
}

impl PassSession {
    pub(crate) fn from_parts(auth: AuthSession<FetchDriver>, driver: FetchDriver) -> PassSession {
        PassSession {
            client: new_client(&driver, auth.entry_key()),
            auth,
            driver,
            entries: Entries::default(),
            peers: Default::default(),
            import_job: None,
        }
    }

    /// Drops the vault keys, the decrypted cache, the full key entries and a waiting import.
    pub(crate) fn reset_client(&mut self) {
        let st = self.client.pass_state();
        self.client = new_client(&self.driver, self.auth.entry_key());
        self.client.set_pass_state(st);
        self.entries = Entries::default();
        self.import_job = None;
    }
}

#[wasm_bindgen]
impl PassSession {
    /// For a host that is already signed in (it adds the auth in `fetch`): `master_key` is the 32-byte
    /// account master key; the session starts unlocked. Otherwise use `PassSession.signedOut`.
    #[wasm_bindgen(constructor)]
    pub fn new(master_key: &[u8], fetch: Function) -> Result<PassSession, JsError> {
        let mut s = Self::signed_out(fetch);
        s.auth.assume_signed_in();
        s.unlock(master_key)?;
        Ok(s)
    }

    /// A locked, signed-out session. `fetch`: see [`crate::driver`]. Then `signIn`, `unlock`.
    #[wasm_bindgen(js_name = signedOut)]
    pub fn signed_out(fetch: Function) -> PassSession {
        let driver = FetchDriver::new(fetch);
        let auth = AuthSession::new(driver.clone());
        END_FLAG.with(|f| *f.borrow_mut() = Some(auth.end_flag()));
        Self::from_parts(auth, driver)
    }

    /// OPAQUE password sign-in (core's flow). Resolves `"signed_in"` or `"second_factor"`; rejects with
    /// core's code (`invalid_credentials`, `rate_limited`, ...). A new sign-in locks the session.
    #[wasm_bindgen(js_name = signIn)]
    pub async fn sign_in(&mut self, email: &str, password: &str) -> Result<String, JsError> {
        self.lock();
        self.client.set_pass_state(None);
        let out = self.auth.sign_in(email, password).await.map_err(pe)?;
        Ok(match out {
            SignInOutcome::SignedIn => "signed_in",
            SignInOutcome::SecondFactor => "second_factor",
        }
        .into())
    }

    /// Finishes a sign-in that answered `"second_factor"` (6-digit or 8-digit backup code).
    #[wasm_bindgen(js_name = verifySecondFactor)]
    pub async fn verify_second_factor(&mut self, code: &str) -> Result<(), JsError> {
        self.auth.verify_second_factor(code).await.map_err(pe)
    }

    /// Unlocks with the 32-byte account master key (from the device key store). Needs a sign-in.
    pub fn unlock(&mut self, master_key: &[u8]) -> Result<(), JsError> {
        let mk: [u8; 32] = master_key
            .try_into()
            .map_err(|_| err("master key must be 32 bytes"))?;
        self.auth.unlock(&MasterKey::from_bytes(mk)).map_err(pe)
    }

    /// Unlocks with the 12 words of the master key. Needs a sign-in.
    #[wasm_bindgen(js_name = unlockWithRecoveryPhrase)]
    pub async fn unlock_with_recovery_phrase(&mut self, phrase: &str) -> Result<(), JsError> {
        self.auth
            .unlock_with_phrase_proved(phrase)
            .await
            .map_err(pe)
    }

    /// Seals the master key behind the recovery `phrase` under the account `password` (Argon2id through core,
    /// AES-GCM through core's blob). The result (`salt || nonce || ciphertext`) is safe to keep on the device;
    /// it is useless without the password. Rejects an invalid phrase.
    #[wasm_bindgen(js_name = sealMasterKey)]
    pub fn seal_master_key(phrase: &str, password: &str) -> Result<Vec<u8>, JsError> {
        let master = beebeeb_pass::auth::master_from_phrase(phrase).map_err(pe)?;
        beebeeb_pass::persist::seal_master(password, &master).map_err(pe)
    }

    /// Unlocks from a blob made by `sealMasterKey`, with the account password. Needs a sign-in.
    /// A wrong password rejects with `wrong_password`.
    #[wasm_bindgen(js_name = unlockSealed)]
    pub fn unlock_sealed(&mut self, sealed: &[u8], password: &str) -> Result<(), JsError> {
        let master = beebeeb_pass::persist::open_master(sealed, password).map_err(|e| match e {
            PassError::Auth(m) => err(m),
            e => err(e),
        })?;
        self.auth.unlock(&master).map_err(pe)
    }

    /// Pass "Lock": drops the master key, `pass_root`, every vault key, the token and the decrypted cache
    /// (core lock state `screen_locked`). The sealed copies in the host's KV resume it.
    pub fn lock(&mut self) {
        beebeeb_pass::link::link_clear_all();
        self.peers.borrow_mut().clear();
        beebeeb_pass::lock::lock(&mut self.auth);
        self.client.lock();
        self.reset_client();
    }

    /// Drops the master key, `pass_root`, every vault key and the cache, but keeps the token and the sign-in
    /// (a not-enabled account: "Check again" still needs the token).
    #[wasm_bindgen(js_name = dropKeys)]
    pub fn drop_keys(&mut self) {
        self.auth.drop_keys();
        self.client.lock();
        self.reset_client();
    }

    /// Locks and forgets the session token (the host revokes the session server-side).
    #[wasm_bindgen(js_name = signOut)]
    pub fn sign_out(&mut self) {
        self.lock();
        self.client.set_pass_state(None);
        self.auth.sign_out();
    }

    /// Locks, revokes the session on the server and forgets it locally. Resolves even when the server
    /// call fails: the session is signed out either way.
    #[wasm_bindgen(js_name = signOutRemote)]
    pub async fn sign_out_remote(&mut self) {
        // Revoke first: a lock drops the token the revoke call needs.
        self.auth.sign_out_remote().await;
        self.lock();
        self.client.set_pass_state(None);
    }

    #[wasm_bindgen(js_name = isSignedIn)]
    pub fn is_signed_in(&self) -> bool {
        self.auth.is_signed_in()
    }

    #[wasm_bindgen(js_name = isUnlocked)]
    pub fn is_unlocked(&self) -> bool {
        self.auth.is_unlocked()
    }

    /// Gives a session that holds the master key (after `unlock*`) its token back from a blob made by
    /// `sealSession` (device-bound). Rejects when the master key or `deviceId` differ from the sealing ones.
    /// A locked session resumes with `unlockPassword` / `pinUnlock` / `passkeyUnlock` instead.
    #[wasm_bindgen(js_name = resumeSealed)]
    pub async fn resume_sealed(
        &mut self,
        sealed_session: &[u8],
        device_id: &str,
    ) -> Result<(), JsError> {
        let master = self.auth.master_key().ok_or_else(|| err("locked"))?;
        let token =
            beebeeb_pass::persist::open_session(master, device_id, sealed_session).map_err(pe)?;
        self.auth.adopt_token_only(&token);
        Ok(())
    }

    /// Seals the session token for this device (HKDF of the master key, bound to `deviceId`). Needs an
    /// unlocked session that holds its token.
    #[wasm_bindgen(js_name = sealSession)]
    pub fn seal_session(&self, device_id: &str) -> Result<Vec<u8>, JsError> {
        let master = self.auth.master_key().ok_or_else(|| err("locked"))?;
        let token = self
            .auth
            .session_token()
            .ok_or_else(|| err("no_session_token"))?;
        beebeeb_pass::persist::seal_session(master, device_id, token).map_err(pe)
    }

    /// `navigator.onLine`; true when the host has no `navigator`.
    #[wasm_bindgen(js_name = isOnline)]
    pub fn is_online(&self) -> Result<bool, JsError> {
        let nav = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("navigator"))
            .unwrap_or(JsValue::UNDEFINED);
        if nav.is_undefined() || nav.is_null() {
            return Ok(true);
        }
        Ok(js_sys::Reflect::get(&nav, &JsValue::from_str("onLine"))
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(true))
    }

    /// A fresh UUIDv4 for vaults and items.
    #[wasm_bindgen(js_name = newId)]
    pub fn new_id() -> String {
        Uuid::new_v4().to_string()
    }
}
