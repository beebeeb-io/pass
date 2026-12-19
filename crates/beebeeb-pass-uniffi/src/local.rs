//! Local-store session constructors and calls: a `PassSession` with no account, on host storage.

use std::sync::Arc;

use beebeeb_pass::PassError;
use beebeeb_pass::local::{
    LocalCreate as CoreLocalCreate, LocalRoot, LocalRootFile, PASSWORD_CREDENTIAL,
    master_key_word_suggestions,
};
use beebeeb_pass::model::VaultMeta;
use beebeeb_pass::store::{LocalBackend, LocalTransport};

use crate::driver::{HttpFetch, NativeDriver};
use crate::session::{Inner, PassSession, new_local_client};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

/// The host's file store (app-group files on iOS). Names are flat, `/` separates a prefix (`att/`).
/// `write` must replace atomically; `remove` of an absent name is Ok.
#[uniffi::export(with_foreign)]
pub trait LocalStorage: Send + Sync {
    fn read(&self, name: String) -> Result<Option<Vec<u8>>, PassFfiError>;
    fn write(&self, name: String, bytes: Vec<u8>) -> Result<(), PassFfiError>;
    fn remove(&self, name: String) -> Result<(), PassFfiError>;
    fn list(&self, prefix: String) -> Result<Vec<String>, PassFfiError>;
}

#[derive(uniffi::Record)]
pub struct PasswordCheckFfi {
    pub ok: bool,
    pub score: u8,
    pub min_length: u32,
}

/// The adapter that lets the shared store run on the host's [`LocalStorage`].
#[derive(Clone)]
pub struct StorageBackend(pub(crate) Arc<dyn LocalStorage>);

fn pe(e: PassFfiError) -> PassError {
    PassError::Cache(e.to_string())
}

impl LocalBackend for StorageBackend {
    async fn read(&self, name: &str) -> Result<Option<Vec<u8>>, PassError> {
        self.0.read(name.to_string()).map_err(pe)
    }
    async fn write(&self, name: &str, bytes: &[u8]) -> Result<(), PassError> {
        self.0.write(name.to_string(), bytes.to_vec()).map_err(pe)
    }
    async fn remove(&self, name: &str) -> Result<(), PassError> {
        self.0.remove(name.to_string()).map_err(pe)
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, PassError> {
        self.0.list(prefix.to_string()).map_err(pe)
    }
}

#[uniffi::export]
pub fn local_password_check(password: String) -> PasswordCheckFfi {
    let e = LocalRoot::password_check(&password);
    PasswordCheckFfi {
        ok: e.meets_minimum,
        score: e.strength.level(),
        min_length: e.min_length,
    }
}

/// Verify-only: are these 12 words this store's? Err `wrong_words` if not; no password, no write.
#[uniffi::export]
pub fn local_check_master_key(storage: Arc<dyn LocalStorage>, words: String) -> R<()> {
    let b = StorageBackend(storage);
    let file = load_file(&b)?;
    Ok(LocalRoot::check_master_key(&file, &words)?)
}

/// Remove this local vault from the device after checking the 12 words (`wrong_words` if wrong,
/// nothing touched). Deletes the vault file, attachments, device unlock secrets and snapshot.
#[uniffi::export]
pub fn remove_local_vault_from_device(storage: Arc<dyn LocalStorage>, words: String) -> R<()> {
    let b = StorageBackend(storage);
    let file = load_file(&b)?;
    Ok(block_on(LocalRoot::remove_from_device(&file, &words, &b))?)
}

/// Erase this vault and start over (the offline lock screen's last way out): deletes every file of this
/// local vault (vault file, attachments, device unlock secrets, snapshot), root file last, with no word
/// check. Reads and returns no key. Running it again after a failure finishes the job.
#[uniffi::export]
pub fn local_erase_from_device(storage: Arc<dyn LocalStorage>) -> R<()> {
    Ok(block_on(LocalRoot::erase_from_device(&StorageBackend(
        storage,
    )))?)
}

/// BIP39 word suggestions for a typed prefix (case-insensitive), at most `limit`.
#[uniffi::export]
pub fn local_word_suggestions(prefix: String, limit: u32) -> Vec<String> {
    master_key_word_suggestions(&prefix, limit as usize)
}

#[uniffi::export]
pub fn local_exists(storage: Arc<dyn LocalStorage>) -> bool {
    matches!(
        block_on(LocalRootFile::load(&StorageBackend(storage))),
        Ok(Some(_))
    )
}

fn secret32(secret: Vec<u8>) -> R<zeroize::Zeroizing<[u8; 32]>> {
    let secret = zeroize::Zeroizing::new(secret);
    let a: [u8; 32] = secret
        .as_slice()
        .try_into()
        .map_err(|_| PassFfiError::msg("secret must be 32 bytes"))?;
    Ok(zeroize::Zeroizing::new(a))
}

fn load_file(b: &StorageBackend) -> R<LocalRootFile> {
    block_on(LocalRootFile::load(b))?.ok_or_else(|| PassFfiError::msg("no_local_vault"))
}

/// A session over the opened local store, unlocked with `root`.
fn open_session(
    storage: Arc<dyn LocalStorage>,
    fetch: Arc<dyn HttpFetch>,
    root: LocalRoot,
) -> R<Arc<PassSession>> {
    let store = block_on(LocalTransport::open(StorageBackend(storage.clone())))?;
    let driver = NativeDriver::new(fetch);
    let mut inner = Inner::new(beebeeb_pass::auth::AuthSession::new(driver.clone()), driver);
    inner.client = new_local_client(store);
    inner.local = Some(root);
    inner.storage = Some(storage);
    Ok(PassSession::from_inner(inner))
}

impl PassSession {
    fn require_unlocked_local(&self) -> R<()> {
        let g = self.g();
        g.local.as_ref().ok_or(PassError::Locked)?;
        Ok(())
    }

    /// The local root file, or `needs_account`-free `no_local_vault` outside local mode.
    fn local_file(&self) -> R<(StorageBackend, LocalRootFile)> {
        let g = self.g();
        let Some(st) = g.storage.clone() else {
            return Err(PassFfiError::msg("not_local"));
        };
        drop(g);
        let b = StorageBackend(st);
        let f = load_file(&b)?;
        Ok((b, f))
    }
}

/// Opens the session over a freshly saved root and gives it the "Personal" vault.
fn new_local_session(
    storage: Arc<dyn LocalStorage>,
    fetch: Arc<dyn HttpFetch>,
    root: LocalRoot,
) -> R<Arc<PassSession>> {
    let s = open_session(storage, fetch, root)?;
    {
        let mut g = s.g();
        let g = &mut *g;
        let root = Inner::root_in(&g.auth, &g.local)?;
        block_on(g.client.create_new_vault(
            root,
            &VaultMeta {
                name: "Personal".into(),
                icon: String::new(),
                color: String::new(),
            },
        ))?;
    }
    Ok(s)
}

/// A local create in progress, master key first: `words`, `confirm_words`, then `finish` with the
/// password. Errors: `wrong_words`, `phrase_not_confirmed`, `wrong_state` (spent).
#[derive(uniffi::Object)]
pub struct LocalCreate {
    inner: std::sync::Mutex<Option<CoreLocalCreate>>,
}

impl LocalCreate {
    fn with<T>(&self, f: impl FnOnce(&mut CoreLocalCreate) -> R<T>) -> R<T> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f(g.as_mut().ok_or_else(|| PassFfiError::msg("wrong_state"))?)
    }
}

#[uniffi::export]
impl LocalCreate {
    /// Generates the master key (12 words).
    #[uniffi::constructor]
    pub fn begin() -> R<Arc<Self>> {
        Ok(Arc::new(Self {
            inner: std::sync::Mutex::new(Some(CoreLocalCreate::begin()?)),
        }))
    }

    /// The 12 recovery words, space separated; shown once.
    pub fn words(&self) -> R<String> {
        self.with(|c| {
            let w: Vec<_> = c.words().iter().map(|w| w.to_string()).collect();
            Ok(zeroize::Zeroizing::new(w.join(" ")).to_string())
        })
    }

    /// The 1-based word positions `confirm_words` asks for.
    pub fn challenge_positions(&self) -> R<Vec<u32>> {
        self.with(|c| {
            Ok(c.challenge_positions()
                .into_iter()
                .map(|p| p as u32)
                .collect())
        })
    }

    /// `answers` are in the order of `challenge_positions()`. Fails `wrong_words`.
    pub fn confirm_words(&self, answers: Vec<String>) -> R<()> {
        self.with(|c| Ok(c.confirm_words(&answers)?))
    }

    /// The "I saved it" tick: replaces `confirm_words` (which stays for older callers).
    pub fn acknowledge_saved(&self) -> R<()> {
        self.with(|c| Ok(c.acknowledge_saved()?))
    }

    /// Seals the root under `password`, saves it and opens the unlocked session with a "Personal"
    /// vault. Fails `phrase_not_confirmed` before the words are confirmed, `already_exists` if the
    /// storage holds a vault. Spent after a successful call.
    pub fn finish(
        &self,
        storage: Arc<dyn LocalStorage>,
        fetch: Arc<dyn HttpFetch>,
        password: String,
        now_ms: i64,
    ) -> R<Arc<PassSession>> {
        let b = StorageBackend(storage.clone());
        if block_on(LocalRootFile::load(&b))?.is_some() {
            return Err(PassFfiError::msg("already_exists"));
        }
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut c = g.take().ok_or_else(|| PassFfiError::msg("wrong_state"))?;
        if !c.can_finish() {
            *g = Some(c);
            return Err(PassError::Auth("phrase_not_confirmed".into()).into());
        }
        drop(g);
        let (root, file) = c.finish(&password, now_ms)?;
        block_on(file.save(&b))?;
        new_local_session(storage, fetch, root)
    }
}

#[uniffi::export]
impl PassSession {
    /// A new local vault set: password, device-independent recovery phrase, and a "Personal" vault.
    /// Unlocked. Fails `already_exists` if the storage holds one.
    #[uniffi::constructor]
    pub fn local_create(
        storage: Arc<dyn LocalStorage>,
        fetch: Arc<dyn HttpFetch>,
        password: String,
        now_ms: i64,
    ) -> R<Arc<Self>> {
        let b = StorageBackend(storage.clone());
        if block_on(LocalRootFile::load(&b))?.is_some() {
            return Err(PassFfiError::msg("already_exists"));
        }
        let (root, file) = LocalRoot::create(&password, now_ms)?;
        block_on(file.save(&b))?;
        new_local_session(storage, fetch, root)
    }

    /// Opens with the password. Fails `wrong_password`.
    #[uniffi::constructor]
    pub fn local_open_password(
        storage: Arc<dyn LocalStorage>,
        fetch: Arc<dyn HttpFetch>,
        password: String,
    ) -> R<Arc<Self>> {
        let file = load_file(&StorageBackend(storage.clone()))?;
        let root = LocalRoot::open_password(&file, &password)?;
        open_session(storage, fetch, root)
    }

    /// Opens with a device secret added by `local_add_secret` (Face ID).
    #[uniffi::constructor]
    pub fn local_open_secret(
        storage: Arc<dyn LocalStorage>,
        fetch: Arc<dyn HttpFetch>,
        credential: String,
        secret: Vec<u8>,
    ) -> R<Arc<Self>> {
        let secret = secret32(secret)?;
        let file = load_file(&StorageBackend(storage.clone()))?;
        let root = LocalRoot::open_secret(&file, &credential, &secret)?;
        open_session(storage, fetch, root)
    }

    /// Opens with the recovery phrase and sets a new password (the old one stops working).
    #[uniffi::constructor]
    pub fn local_recover(
        storage: Arc<dyn LocalStorage>,
        fetch: Arc<dyn HttpFetch>,
        phrase: String,
        new_password: String,
    ) -> R<Arc<Self>> {
        let b = StorageBackend(storage.clone());
        let mut file = load_file(&b)?;
        let root = LocalRoot::open_phrase(&file, &phrase)?;
        root.set_password(&mut file, &new_password)?;
        block_on(file.save(&b))?;
        open_session(storage, fetch, root)
    }

    pub fn is_local(&self) -> bool {
        self.g().is_local()
    }

    pub fn local_add_secret(&self, credential: String, secret: Vec<u8>) -> R<()> {
        if credential == PASSWORD_CREDENTIAL {
            return Err(PassFfiError::msg("reserved credential name"));
        }
        let secret = secret32(secret)?;
        let (b, mut file) = self.local_file()?;
        {
            let g = self.g();
            let root = g.local.as_ref().ok_or(PassError::Locked)?;
            root.add_secret(&mut file, &credential, &secret)?;
        }
        Ok(block_on(file.save(&b))?)
    }

    pub fn local_remove_secret(&self, credential: String) -> R<()> {
        if credential == PASSWORD_CREDENTIAL {
            return Err(PassFfiError::msg("reserved credential name"));
        }
        let (b, mut file) = self.local_file()?;
        self.require_unlocked_local()?;
        file.remove_secret(&credential);
        Ok(block_on(file.save(&b))?)
    }

    /// The recovery phrase as words (unlocked only).
    pub fn local_phrase_words(&self) -> R<Vec<String>> {
        let (_, file) = self.local_file()?;
        let g = self.g();
        let root = g.local.as_ref().ok_or(PassError::Locked)?;
        let phrase = root.phrase(&file)?;
        Ok(phrase.split_whitespace().map(str::to_string).collect())
    }

    pub fn local_mark_phrase_saved(&self) -> R<()> {
        let (b, mut file) = self.local_file()?;
        self.require_unlocked_local()?;
        file.phrase_saved = true;
        Ok(block_on(file.save(&b))?)
    }

    pub fn local_phrase_saved(&self) -> bool {
        self.local_file()
            .map(|(_, f)| f.phrase_saved)
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);

    impl LocalStorage for Mem {
        fn read(&self, name: String) -> Result<Option<Vec<u8>>, PassFfiError> {
            Ok(self.0.lock().unwrap().get(&name).cloned())
        }
        fn write(&self, name: String, bytes: Vec<u8>) -> Result<(), PassFfiError> {
            self.0.lock().unwrap().insert(name, bytes);
            Ok(())
        }
        fn remove(&self, name: String) -> Result<(), PassFfiError> {
            self.0.lock().unwrap().remove(&name);
            Ok(())
        }
        fn list(&self, prefix: String) -> Result<Vec<String>, PassFfiError> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .keys()
                .filter(|k| k.starts_with(&prefix))
                .cloned()
                .collect())
        }
    }

    /// A host that must never be called in local mode.
    struct NoNet;
    impl HttpFetch for NoNet {
        fn request(
            &self,
            _: String,
            p: String,
            _: Option<String>,
            _: Option<String>,
        ) -> Result<HttpReply, FetchError> {
            panic!("network used in local mode: {p}")
        }
        fn request_with_headers(
            &self,
            _: String,
            p: String,
            _: Option<String>,
            _: Option<String>,
            _: std::collections::HashMap<String, String>,
        ) -> Result<HttpReply, FetchError> {
            panic!("network used in local mode: {p}")
        }
        fn request_bytes(
            &self,
            _: String,
            p: String,
            _: Option<Vec<u8>>,
            _: Option<String>,
            _: Option<String>,
        ) -> Result<HttpBytesReply, FetchError> {
            panic!("network used in local mode: {p}")
        }
    }

    const PW: &str = "correct horse battery staple";

    fn item(title: &str) -> String {
        serde_json::json!({"type":"login","title":title,"username":"u","password":"p","urls":[],"notes":"","tags":[],"favorite":false,"created":1,"updated":1}).to_string()
    }

    fn first_vault(s: &PassSession) -> String {
        let v: serde_json::Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
        assert_eq!(v[0]["name"], "Personal");
        v[0]["id"].as_str().unwrap().to_string()
    }

    fn titles(s: &PassSession, vid: &str) -> Vec<String> {
        let v: serde_json::Value =
            serde_json::from_str(&s.pull_items(vid.into(), 0).unwrap()).unwrap();
        let mut t: Vec<String> = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["item"]["title"].as_str().unwrap().to_string())
            .collect();
        t.sort();
        t
    }

    fn fetch() -> Arc<dyn HttpFetch> {
        Arc::new(NoNet)
    }

    fn msg(e: PassFfiError) -> String {
        e.to_string()
    }

    #[test]
    fn create_save_reopen() {
        let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
        assert!(!local_exists(st.clone()));
        let s = PassSession::local_create(st.clone(), fetch(), PW.into(), 1).unwrap();
        assert!(s.is_local() && s.is_unlocked() && local_exists(st.clone()));
        let vid = first_vault(&s);
        s.save_item(vid.clone(), new_id(), item("a"), 0).unwrap();
        s.save_item(vid.clone(), new_id(), item("b"), 0).unwrap();
        drop(s);
        let s = PassSession::local_open_password(st.clone(), fetch(), PW.into()).unwrap();
        let vid = first_vault(&s);
        assert_eq!(titles(&s, &vid), ["a", "b"]);
        assert!(PassSession::local_open_password(st, fetch(), "wrong wrong wrong".into()).is_err());
    }

    #[test]
    fn lock_drops_keys() {
        let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
        let s = PassSession::local_create(st, fetch(), PW.into(), 1).unwrap();
        s.lock();
        assert!(!s.is_unlocked());
        assert!(s.list_vaults().is_err());
    }

    #[test]
    fn device_secret() {
        let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
        let s = PassSession::local_create(st.clone(), fetch(), PW.into(), 1).unwrap();
        s.local_add_secret("face-id".into(), vec![7; 32]).unwrap();
        drop(s);
        assert!(
            PassSession::local_open_secret(st.clone(), fetch(), "face-id".into(), vec![7; 32])
                .is_ok()
        );
        assert!(
            PassSession::local_open_secret(st.clone(), fetch(), "face-id".into(), vec![8; 32])
                .is_err()
        );
        let s = PassSession::local_open_password(st.clone(), fetch(), PW.into()).unwrap();
        s.local_remove_secret("face-id".into()).unwrap();
        assert!(
            PassSession::local_open_secret(st, fetch(), "face-id".into(), vec![7; 32]).is_err()
        );
    }

    #[test]
    fn recover_with_phrase() {
        let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
        let s = PassSession::local_create(st.clone(), fetch(), PW.into(), 1).unwrap();
        let vid = first_vault(&s);
        s.save_item(vid, new_id(), item("a"), 0).unwrap();
        assert!(!s.local_phrase_saved());
        s.local_mark_phrase_saved().unwrap();
        assert!(s.local_phrase_saved());
        let words = s.local_phrase_words().unwrap();
        assert_eq!(words.len(), 12);
        drop(s);
        let new = "another long passphrase 42";
        let s =
            PassSession::local_recover(st.clone(), fetch(), words.join(" "), new.into()).unwrap();
        let vid = first_vault(&s);
        assert_eq!(titles(&s, &vid), ["a"]);
        drop(s);
        assert!(PassSession::local_open_password(st.clone(), fetch(), PW.into()).is_err());
        assert!(PassSession::local_open_password(st, fetch(), new.into()).is_ok());
    }

    struct Quiet;
    impl ImportProgress for Quiet {
        fn on_progress(&self, _: u64, _: u64, _: u64) {}
    }

    fn row(s: &PassSession, vid: &str, id: &str) -> serde_json::Value {
        let v: serde_json::Value =
            serde_json::from_str(&s.pull_items(vid.into(), 0).unwrap()).unwrap();
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .cloned()
            .expect("item")
    }

    #[test]
    fn trash_and_restore_in_local_mode() {
        let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
        let s = PassSession::local_create(st, fetch(), PW.into(), 1).unwrap();
        let vid = first_vault(&s);
        let id = new_id();
        let rev = s.save_item(vid.clone(), id.clone(), item("a"), 0).unwrap();
        let before = row(&s, &vid, &id)["item"].clone();
        let t = s.trash_item(vid.clone(), id.clone(), rev).unwrap();
        assert!(row(&s, &vid, &id)["item"]["trashed"].is_i64());
        // A stale base is a conflict with the current revision.
        assert!(matches!(
            s.restore_item(vid.clone(), id.clone(), rev),
            Err(PassFfiError::Conflict { current_revision }) if current_revision == t
        ));
        let r = s.restore_item(vid.clone(), id.clone(), t).unwrap();
        let after = row(&s, &vid, &id);
        assert_eq!(after["revision"], r);
        assert_eq!(after["item"], before);
    }

    #[test]
    fn erase_items_leaves_the_entry() {
        let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
        let s = PassSession::local_create(st, fetch(), PW.into(), 1).unwrap();
        let vid = first_vault(&s);
        let entry = serde_json::json!({"type":"login","bb_account":true,"title":"Beebeeb Pass","created":1,"updated":1}).to_string();
        let eid = new_id();
        let erev = s.save_item(vid.clone(), eid.clone(), entry, 0).unwrap();
        s.save_item(vid.clone(), new_id(), item("a"), 0).unwrap();
        s.save_item(vid.clone(), new_id(), item("b"), 0).unwrap();
        assert_eq!(s.erase_scan(Some(vid.clone())).unwrap().items, 2);
        let out = s.erase_items(Some(vid.clone()), Arc::new(Quiet)).unwrap();
        assert_eq!((out.deleted, out.failed.len()), (2, 0));
        let v: serde_json::Value =
            serde_json::from_str(&s.pull_items(vid.clone(), 0).unwrap()).unwrap();
        let live: Vec<&str> = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["deleted"] == false)
            .map(|r| r["item"]["title"].as_str().unwrap())
            .collect();
        assert_eq!(live, ["Beebeeb Pass"]);
        assert!(
            msg(s.trash_item(vid.clone(), eid.clone(), erev).unwrap_err())
                .contains("key_entry_protected")
        );
        let c = s.import_cleanup_run(vid.clone(), "all".into()).unwrap();
        assert_eq!(c.trashed, 0);
        assert!(row(&s, &vid, &eid)["item"]["trashed"].is_null());
    }

    #[test]
    fn erase_from_device_needs_no_words_and_leaves_no_file() {
        let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
        let s = PassSession::local_create(st.clone(), fetch(), PW.into(), 1).unwrap();
        let vid = first_vault(&s);
        s.save_item(vid, new_id(), item("a"), 0).unwrap();
        s.local_add_secret("face-id".into(), vec![7; 32]).unwrap();
        drop(s);
        assert!(st.list(String::new()).unwrap().len() > 1);
        local_erase_from_device(st.clone()).unwrap();
        assert!(st.list(String::new()).unwrap().is_empty());
        assert!(!local_exists(st.clone()));
        local_erase_from_device(st).unwrap();
    }

    #[test]
    fn account_calls_need_account() {
        let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
        let s = PassSession::local_create(st, fetch(), PW.into(), 1).unwrap();
        let e = |r: Result<String, PassFfiError>| msg(r.unwrap_err());
        assert_eq!(e(s.invites()), "needs_account");
        assert_eq!(e(s.members(new_id())), "needs_account");
        assert_eq!(e(s.send_list()), "needs_account");
        assert_eq!(e(s.devices()), "needs_account");
        assert_eq!(
            msg(s.sign_in("a@b.c".into(), "x".into()).unwrap_err()),
            "needs_account"
        );
        assert_eq!(
            msg(s.pin_set("123456".into(), "d".into()).unwrap_err()),
            "needs_account"
        );
        assert_eq!(
            msg(s.breach_check("x".into()).unwrap_err()),
            "needs_account"
        );
    }
}
