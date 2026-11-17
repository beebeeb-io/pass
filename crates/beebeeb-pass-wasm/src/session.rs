//! `PassSession`: the JS-facing handle. Holds `pass_root` and the shared [`SyncClient`], which holds the
//! unwrapped vault keys, the cache and the merge policy.

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::PassError;
use beebeeb_pass::auth::{AuthSession, SignInOutcome};
use beebeeb_pass::cache::MemoryCache;
use beebeeb_pass::http::HttpTransport;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, VaultMeta};
use beebeeb_pass::sync::SyncClient;
use js_sys::Function;
use uuid::Uuid;
use wasm_bindgen::prelude::*;

use crate::driver::FetchDriver;
use crate::tools::{parse_import, preview_json};

pub(crate) fn err<E: std::fmt::Display>(e: E) -> JsError {
    JsError::new(&e.to_string())
}
fn pe(e: PassError) -> JsError {
    match e {
        // Machine-readable so the UI can re-pull and retry.
        PassError::Transport(beebeeb_pass::TransportError::Conflict { current_revision }) => {
            JsError::new(&format!("conflict:{current_revision}"))
        }
        e => err(e),
    }
}
fn uuid(s: &str) -> Result<Uuid, JsError> {
    Uuid::parse_str(s).map_err(err)
}
pub(crate) fn to_js<T: serde::Serialize>(v: &T) -> Result<JsValue, JsError> {
    // JSON round trip keeps maps/objects plain and u64 revisions as numbers.
    js_sys::JSON::parse(&serde_json::to_string(v).map_err(err)?).map_err(|e| err(format!("{e:?}")))
}
fn item_from_js(item: &JsValue) -> Result<Item, JsError> {
    let json = js_sys::JSON::stringify(item)
        .map_err(|e| err(format!("{e:?}")))?
        .as_string()
        .ok_or_else(|| err("item is not JSON"))?;
    serde_json::from_str(&json).map_err(err)
}
fn now_ms() -> i64 {
    js_sys::Date::now() as i64
}

type Client = SyncClient<HttpTransport<FetchDriver>, MemoryCache>;

fn new_client(driver: &FetchDriver) -> Client {
    SyncClient::new(HttpTransport(driver.clone()), MemoryCache::new(), MergePolicy::LastWriterWins)
}

#[wasm_bindgen]
pub struct PassSession {
    auth: AuthSession<FetchDriver>,
    client: Client,
    driver: FetchDriver,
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
        PassSession { auth: AuthSession::new(driver.clone()), client: new_client(&driver), driver }
    }

    /// OPAQUE password sign-in (core's flow). Resolves `"signed_in"` or `"second_factor"`; rejects with
    /// core's code (`invalid_credentials`, `rate_limited`, ...). A new sign-in locks the session.
    #[wasm_bindgen(js_name = signIn)]
    pub async fn sign_in(&mut self, email: &str, password: &str) -> Result<String, JsError> {
        self.lock();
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
        let mk: [u8; 32] = master_key.try_into().map_err(|_| err("master key must be 32 bytes"))?;
        self.auth.unlock(&MasterKey::from_bytes(mk)).map_err(pe)
    }

    /// Unlocks with the 12-word recovery phrase. Needs a sign-in.
    #[wasm_bindgen(js_name = unlockWithRecoveryPhrase)]
    pub fn unlock_with_recovery_phrase(&mut self, phrase: &str) -> Result<(), JsError> {
        self.auth.unlock_with_recovery_phrase(phrase).map_err(pe)
    }

    /// Seals the master key behind the recovery `phrase` under the account `password` (Argon2id through core,
    /// AES-GCM through core's blob). The result (`salt || nonce || ciphertext`) is safe to keep on the device;
    /// it is useless without the password. Rejects an invalid phrase.
    #[wasm_bindgen(js_name = sealMasterKey)]
    pub fn seal_master_key(phrase: &str, password: &str) -> Result<Vec<u8>, JsError> {
        let master = beebeeb_core::recovery::recover_from_phrase(phrase).map_err(err)?;
        let mut salt = [0u8; SALT_LEN];
        getrandom::getrandom(&mut salt).map_err(err)?;
        seal_master(&master, password, &salt).map_err(err)
    }

    /// Unlocks from a blob made by `sealMasterKey`, with the account password. Needs a sign-in.
    /// A wrong password rejects with `wrong_password`.
    #[wasm_bindgen(js_name = unlockSealed)]
    pub fn unlock_sealed(&mut self, sealed: &[u8], password: &str) -> Result<(), JsError> {
        let master = open_sealed(sealed, password).map_err(err)?;
        self.auth.unlock(&master).map_err(pe)
    }

    /// Drops `pass_root`, every vault key and the decrypted cache. The sign-in stays.
    pub fn lock(&mut self) {
        self.auth.lock();
        self.client.lock();
        self.client = new_client(&self.driver);
    }

    /// Locks and forgets the session token (the host revokes the session server-side).
    #[wasm_bindgen(js_name = signOut)]
    pub fn sign_out(&mut self) {
        self.lock();
        self.auth.sign_out();
    }

    /// Locks, revokes the session on the server and forgets it locally. Resolves even when the server
    /// call fails: the session is signed out either way.
    #[wasm_bindgen(js_name = signOutRemote)]
    pub async fn sign_out_remote(&mut self) {
        self.lock();
        self.auth.sign_out_remote().await;
    }

    #[wasm_bindgen(js_name = isSignedIn)]
    pub fn is_signed_in(&self) -> bool {
        self.auth.is_signed_in()
    }

    #[wasm_bindgen(js_name = isUnlocked)]
    pub fn is_unlocked(&self) -> bool {
        self.auth.is_unlocked()
    }

    /// Lists vaults and unwraps their keys. Returns `[{id, role, revision, name, icon}]`.
    #[wasm_bindgen(js_name = listVaults)]
    pub async fn list_vaults(&mut self) -> Result<JsValue, JsError> {
        let vaults = self.client.list_vaults(self.auth.pass_root().map_err(pe)?).await.map_err(pe)?;
        to_js(&vaults)
    }

    /// Creates a vault with a fresh key, wrapped under `pass_root`. Returns `{id, revision}`.
    #[wasm_bindgen(js_name = createVault)]
    pub async fn create_vault(&mut self, name: &str, icon: &str) -> Result<JsValue, JsError> {
        let meta = VaultMeta { name: name.into(), icon: icon.into() };
        let (id, revision) =
            self.client.create_new_vault(self.auth.pass_root().map_err(pe)?, &meta).await.map_err(pe)?;
        to_js(&serde_json::json!({"id": id, "revision": revision}))
    }

    #[wasm_bindgen(js_name = updateVaultMeta)]
    pub async fn update_vault_meta(
        &self,
        vault_id: &str,
        name: &str,
        icon: &str,
        base_revision: f64,
    ) -> Result<f64, JsError> {
        let meta = VaultMeta { name: name.into(), icon: icon.into() };
        let rev = self
            .client
            .update_vault_meta(&uuid(vault_id)?, &meta, base_revision as u64)
            .await
            .map_err(pe)?;
        Ok(rev as f64)
    }

    /// Stateless pull since `since`. Returns `{revision, items: [{id, revision, deleted, item?}]}`.
    /// The session cache is untouched; use `syncVault` for the cached, incremental pull.
    #[wasm_bindgen(js_name = pullItems)]
    pub async fn pull_items(&self, vault_id: &str, since: f64) -> Result<JsValue, JsError> {
        let (revision, items) =
            self.client.fetch_since(&uuid(vault_id)?, since as u64).await.map_err(pe)?;
        to_js(&serde_json::json!({"revision": revision, "items": items}))
    }

    /// Seals and PUTs an item (`item` is the item JSON). `base_revision` 0 creates. Returns the new revision.
    /// A stale revision rejects with `conflict:<current_revision>` (no merge; see `saveItemMerged`).
    #[wasm_bindgen(js_name = saveItem)]
    pub async fn save_item(
        &self,
        vault_id: &str,
        item_id: &str,
        item: JsValue,
        base_revision: f64,
    ) -> Result<f64, JsError> {
        let item = item_from_js(&item)?;
        let rev = self
            .client
            .put_at(&uuid(vault_id)?, &uuid(item_id)?, &item, base_revision as u64)
            .await
            .map_err(pe)?;
        Ok(rev as f64)
    }

    #[wasm_bindgen(js_name = deleteItem)]
    pub async fn delete_item(
        &self,
        vault_id: &str,
        item_id: &str,
        base_revision: f64,
    ) -> Result<f64, JsError> {
        let rev = self
            .client
            .delete_at(&uuid(vault_id)?, &uuid(item_id)?, base_revision as u64)
            .await
            .map_err(pe)?;
        Ok(rev as f64)
    }

    /// Cached incremental pull. Returns `{revision, updated: [id], deleted: [id]}`.
    #[wasm_bindgen(js_name = syncVault)]
    pub async fn sync_vault(&mut self, vault_id: &str) -> Result<JsValue, JsError> {
        let r = self.client.pull(&uuid(vault_id)?).await.map_err(pe)?;
        to_js(&serde_json::json!({
            "revision": r.revision, "updated": r.updated, "deleted": r.deleted,
        }))
    }

    /// Saves through the shared merge: on a stale revision it pulls, merges field by field and retries.
    /// Returns `{item, revision, merged}`.
    #[wasm_bindgen(js_name = saveItemMerged)]
    pub async fn save_item_merged(
        &mut self,
        vault_id: &str,
        item_id: &str,
        item: JsValue,
    ) -> Result<JsValue, JsError> {
        let item = item_from_js(&item)?;
        let saved = self
            .client
            .save_item(&uuid(vault_id)?, &uuid(item_id)?, item)
            .await
            .map_err(pe)?;
        to_js(&serde_json::json!({
            "item": saved.item, "revision": saved.revision, "merged": saved.merged,
        }))
    }

    /// Writes an import into `vault_id` as new items (fresh ids). Pulls first so the vault limit holds.
    /// Returns `{imported, failed: [{label, reason}], preview}`; one failing item does not stop the rest.
    #[wasm_bindgen(js_name = importCommit)]
    pub async fn import_commit(
        &mut self,
        vault_id: &str,
        format: &str,
        data: &[u8],
    ) -> Result<JsValue, JsError> {
        let vid = uuid(vault_id)?;
        let stamp = now_ms();
        let import = parse_import(format, data, stamp)?;
        self.client.pull(&vid).await.map_err(pe)?;
        let (mut imported, mut failed) = (0usize, Vec::new());
        for mut item in import.items.iter().cloned() {
            item.created = stamp;
            item.updated = stamp;
            let label = item.title.clone();
            match self.client.save_item(&vid, &Uuid::new_v4(), item).await {
                Ok(_) => imported += 1,
                Err(e) => failed.push(serde_json::json!({"label": label, "reason": e.to_string()})),
            }
        }
        to_js(&serde_json::json!({
            "imported": imported, "failed": failed, "preview": preview_json(&import),
        }))
    }

    // ---- Pure envelope helpers (no network), used by tests and offline code ----

    /// Seals `item` (JSON) to envelope bytes under a vault key held by this session.
    #[wasm_bindgen(js_name = sealItem)]
    pub fn seal_item(&self, vault_id: &str, item_id: &str, item: JsValue) -> Result<Vec<u8>, JsError> {
        let item = item_from_js(&item)?;
        self.client.seal_item(&uuid(vault_id)?, &uuid(item_id)?, &item).map_err(pe)
    }

    #[wasm_bindgen(js_name = openItem)]
    pub fn open_item(&self, vault_id: &str, item_id: &str, envelope_bytes: &[u8]) -> Result<JsValue, JsError> {
        let item = self
            .client
            .open_item(&uuid(vault_id)?, &uuid(item_id)?, envelope_bytes)
            .map_err(pe)?;
        to_js(&item)
    }

    /// Creates a vault key locally (no network) and registers it; returns the wrapped key bytes.
    #[wasm_bindgen(js_name = newLocalVault)]
    pub fn new_local_vault(&mut self, vault_id: &str) -> Result<Vec<u8>, JsError> {
        self.client.new_local_vault(self.auth.pass_root().map_err(pe)?, uuid(vault_id)?).map_err(pe)
    }

    /// A fresh UUIDv4 for vaults and items.
    #[wasm_bindgen(js_name = newId)]
    pub fn new_id() -> String {
        Uuid::new_v4().to_string()
    }
}

const SALT_LEN: usize = 16;

fn seal_master(master: &MasterKey, password: &str, salt: &[u8; SALT_LEN]) -> Result<Vec<u8>, String> {
    let kek = beebeeb_core::kdf::derive_master_key(password, salt).map_err(|e| e.to_string())?;
    let blob = beebeeb_core::blob::encrypt_blob(&kek.to_bytes(), &master.to_bytes()[..]).map_err(|e| e.to_string())?;
    let mut out = salt.to_vec();
    out.extend_from_slice(&blob);
    Ok(out)
}

fn open_sealed(sealed: &[u8], password: &str) -> Result<MasterKey, String> {
    if sealed.len() <= SALT_LEN {
        return Err("wrong_password".into());
    }
    let (salt, blob) = sealed.split_at(SALT_LEN);
    let kek = beebeeb_core::kdf::derive_master_key(password, salt).map_err(|e| e.to_string())?;
    let plain = beebeeb_core::blob::decrypt_blob(&kek.to_bytes(), blob).map_err(|_| "wrong_password".to_string())?;
    let bytes: [u8; 32] = plain.as_slice().try_into().map_err(|_| "wrong_password".to_string())?;
    Ok(MasterKey::from_bytes(bytes))
}
