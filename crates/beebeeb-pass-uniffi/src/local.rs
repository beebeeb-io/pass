//! Local-store session constructors and calls: a `PassSession` with no account, on host storage.

use std::path::Path;
use std::sync::Arc;

use beebeeb_pass::PassError;
use beebeeb_pass::local::{
    LocalCreate as CoreLocalCreate, LocalRoot, LocalRootFile, PASSWORD_CREDENTIAL, ROOT_FILE,
    master_key_word_suggestions,
};
use beebeeb_pass::model::VaultMeta;
use beebeeb_pass::store::{LocalBackend, LocalTransport, StoreLock, file_stamp, lock_folder};
use zeroize::Zeroizing;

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
    /// The folder on disk that holds the files, when other processes may open the same store (the AutoFill
    /// extension). Writers then take turns through a lock file beside it. `None`: only this process opens it.
    fn folder(&self) -> Option<String>;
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
    async fn lock(&self) -> Result<StoreLock, PassError> {
        match self.0.folder() {
            Some(f) => lock_folder(Path::new(&f)),
            None => Ok(StoreLock::default()),
        }
    }
    async fn stamp(&self, name: &str) -> Option<String> {
        file_stamp(&Path::new(&self.0.folder()?).join(name))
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

/// A vault file that is there but cannot be read now (the iPhone was not unlocked since it started) counts as a vault.
#[uniffi::export]
pub fn local_exists(storage: Arc<dyn LocalStorage>) -> bool {
    matches!(
        block_on(LocalRootFile::load(&StorageBackend(storage))),
        Ok(Some(_)) | Err(PassError::Cache(_))
    )
}

/// Whether the vault file has a device secret under `credential` (Face ID). No vault: false. Fails when the file
/// cannot be read, so the host keeps its secret then.
#[uniffi::export]
pub fn local_has_secret(storage: Arc<dyn LocalStorage>, credential: String) -> R<bool> {
    let file = block_on(LocalRootFile::load(&StorageBackend(storage)))?;
    Ok(file.is_some_and(|f| f.has_secret(&credential)))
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

/// Makes the storage empty for a new vault: files without a root file are a copy that was cut off, and no key opens
/// them. Fails `already_exists` on a root file, and touches nothing when that cannot be read. `_held`: the store lock.
fn clear_unfinished(b: &StorageBackend, _held: &StoreLock) -> R<()> {
    if block_on(b.read(ROOT_FILE))?.is_some() {
        return Err(PassFfiError::msg("already_exists"));
    }
    for name in block_on(b.list(""))? {
        block_on(b.remove(&name))?;
    }
    Ok(())
}

/// Opens the empty store a new vault is copied into, before its root file exists. Fails `already_exists`.
pub(crate) fn open_new_store(b: &StorageBackend) -> R<LocalTransport<StorageBackend>> {
    let lock = block_on(b.lock())?;
    clear_unfinished(b, &lock)?;
    Ok(block_on(LocalTransport::open(b.clone()))?)
}

/// Saves the root of a new vault, unless another process made one meanwhile.
fn save_new_root(b: &StorageBackend, file: &LocalRootFile) -> R<()> {
    let lock = block_on(b.lock())?;
    clear_unfinished(b, &lock)?;
    Ok(block_on(file.save(b))?)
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
    inner.client = new_local_client(store, root.entry_key());
    inner.local = Some(root);
    inner.storage = Some(storage);
    Ok(PassSession::from_inner(inner))
}

impl PassSession {
    /// Changes the root file as it is on disk now, under the store lock.
    fn edit_root(&self, f: impl FnOnce(&LocalRoot, &mut LocalRootFile) -> R<()>) -> R<()> {
        // The session first, then the store lock: the order of every other call.
        let g = self.g();
        let Some(st) = g.storage.clone() else {
            return Err(PassFfiError::msg("not_local"));
        };
        let b = StorageBackend(st);
        let _lock = block_on(b.lock())?;
        let mut file = load_file(&b)?;
        f(g.local.as_ref().ok_or(PassError::Locked)?, &mut file)?;
        Ok(block_on(file.save(&b))?)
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

/// Writes a new vault: the root file, then the "Personal" vault. When either fails, nothing stays behind, so the
/// create can be tried again.
fn save_new_vault(
    storage: Arc<dyn LocalStorage>,
    fetch: Arc<dyn HttpFetch>,
    root: LocalRoot,
    file: &LocalRootFile,
) -> R<Arc<PassSession>> {
    let b = StorageBackend(storage.clone());
    save_new_root(&b, file)
        .and_then(|()| new_local_session(storage, fetch, root))
        .inspect_err(|_| {
            let _ = remove_half_made(&b, file);
        })
}

/// Removes what a failed create of `file` left on the disk. A vault with another root is never touched.
fn remove_half_made(b: &StorageBackend, file: &LocalRootFile) -> R<()> {
    match block_on(LocalRootFile::load(b))? {
        Some(f) if f.store_id == file.store_id => Ok(block_on(LocalRoot::erase_from_device(b))?),
        _ => Ok(()),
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
/// password. A `finish` that could not save may be called again: the words stay the same.
/// Errors: `wrong_words`, `phrase_not_confirmed`, `wrong_state` (spent).
#[derive(uniffi::Object)]
pub struct LocalCreate {
    inner: std::sync::Mutex<Option<Draft>>,
}

struct Draft {
    core: CoreLocalCreate,
    /// Set by the first `finish`, which takes the words out of `core`: the words and the root file made from them.
    sealed: Option<(Zeroizing<String>, LocalRootFile)>,
}

impl Draft {
    fn words(&self) -> Zeroizing<String> {
        match &self.sealed {
            Some((words, _)) => words.clone(),
            None => {
                let w = self.core.words();
                let w: Vec<&str> = w.iter().map(|w| w.as_str()).collect();
                Zeroizing::new(w.join(" "))
            }
        }
    }

    /// The root and its file under `password`; a later call keeps the words and changes only the password.
    fn seal(&mut self, password: &str, now_ms: i64) -> R<(LocalRoot, LocalRootFile)> {
        if let Some((words, file)) = &mut self.sealed {
            let root = LocalRoot::open_phrase(file, words)?;
            root.set_password(file, password)?;
            return Ok((root, file.clone()));
        }
        let words = self.words();
        let (root, file) = self.core.finish(password, now_ms)?;
        self.sealed = Some((words, file.clone()));
        Ok((root, file))
    }
}

impl LocalCreate {
    fn with<T>(&self, f: impl FnOnce(&mut Draft) -> R<T>) -> R<T> {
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
            inner: std::sync::Mutex::new(Some(Draft {
                core: CoreLocalCreate::begin()?,
                sealed: None,
            })),
        }))
    }

    /// The 12 recovery words, space separated; shown once.
    pub fn words(&self) -> R<String> {
        self.with(|d| Ok(d.words().to_string()))
    }

    /// The 1-based word positions `confirm_words` asks for.
    pub fn challenge_positions(&self) -> R<Vec<u32>> {
        self.with(|d| {
            Ok(d.core
                .challenge_positions()
                .into_iter()
                .map(|p| p as u32)
                .collect())
        })
    }

    /// `answers` are in the order of `challenge_positions()`. Fails `wrong_words`.
    pub fn confirm_words(&self, answers: Vec<String>) -> R<()> {
        self.with(|d| {
            let Some((words, _)) = &d.sealed else {
                return Ok(d.core.confirm_words(&answers)?);
            };
            // Already confirmed; the answers are still checked, against the words kept here.
            let words: Vec<&str> = words.split(' ').collect();
            let asked = d.core.challenge_positions();
            let right = answers.len() == asked.len()
                && asked
                    .iter()
                    .zip(&answers)
                    .all(|(p, a)| words[p - 1].eq_ignore_ascii_case(a.trim()));
            if right {
                Ok(())
            } else {
                Err(PassError::Auth("wrong_words".into()).into())
            }
        })
    }

    /// The "I saved it" tick: replaces `confirm_words` (which stays for older callers).
    pub fn acknowledge_saved(&self) -> R<()> {
        self.with(|d| match d.sealed {
            Some(_) => Ok(()),
            None => Ok(d.core.acknowledge_saved()?),
        })
    }

    /// Seals the root under `password`, saves it and opens the unlocked session with a "Personal"
    /// vault. Fails `phrase_not_confirmed` before the words are confirmed, `already_exists` if the
    /// storage holds a vault. Spent after a successful call; after a failed one nothing is stored, and the next call may
    /// bring another password.
    pub fn finish(
        &self,
        storage: Arc<dyn LocalStorage>,
        fetch: Arc<dyn HttpFetch>,
        password: String,
        now_ms: i64,
    ) -> R<Arc<PassSession>> {
        let b = StorageBackend(storage.clone());
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let d = g.as_mut().ok_or_else(|| PassFfiError::msg("wrong_state"))?;
        if let Some((_, file)) = &d.sealed {
            remove_half_made(&b, file)?;
        }
        if block_on(LocalRootFile::load(&b))?.is_some() {
            return Err(PassFfiError::msg("already_exists"));
        }
        if !d.core.can_finish() {
            return Err(PassError::Auth("phrase_not_confirmed".into()).into());
        }
        let (root, file) = d.seal(&password, now_ms)?;
        let s = save_new_vault(storage, fetch, root, &file)?;
        *g = None;
        Ok(s)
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
        save_new_vault(storage, fetch, root, &file)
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
        let root = {
            let _lock = block_on(b.lock())?;
            let mut file = load_file(&b)?;
            let root = LocalRoot::open_phrase(&file, &phrase)?;
            root.set_password(&mut file, &new_password)?;
            block_on(file.save(&b))?;
            root
        };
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
        self.edit_root(|root, file| Ok(root.add_secret(file, &credential, &secret)?))
    }

    pub fn local_remove_secret(&self, credential: String) -> R<()> {
        if credential == PASSWORD_CREDENTIAL {
            return Err(PassFfiError::msg("reserved credential name"));
        }
        self.edit_root(|_, file| {
            file.remove_secret(&credential);
            Ok(())
        })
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
        self.edit_root(|_, file| {
            file.phrase_saved = true;
            Ok(())
        })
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
        fn folder(&self) -> Option<String> {
            None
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

    /// Storage whose writes to one file fail, as on a full disk.
    #[derive(Default)]
    struct Full {
        mem: Mem,
        fail_write: Mutex<Option<String>>,
        fail_remove: Mutex<bool>,
        fail_read: Mutex<bool>,
    }

    impl Full {
        fn fail(&self, name: Option<&str>) {
            *self.fail_write.lock().unwrap() = name.map(str::to_string);
        }
        fn full() -> PassFfiError {
            // What uniffi does with a Swift error that is not a PassFfiError.
            let e = uniffi::UnexpectedUniFFICallbackError::new(
                "Error Domain=NSCocoaErrorDomain Code=640 \"no space\"",
            );
            <PassFfiError as uniffi::ConvertError<crate::UniFfiTag>>::try_convert_unexpected_callback_error(e)
                .unwrap_or_else(|e| panic!("{e}"))
        }
    }

    impl LocalStorage for Full {
        fn read(&self, name: String) -> Result<Option<Vec<u8>>, PassFfiError> {
            if *self.fail_read.lock().unwrap() {
                return Err(Self::full());
            }
            self.mem.read(name)
        }
        fn write(&self, name: String, bytes: Vec<u8>) -> Result<(), PassFfiError> {
            if self.fail_write.lock().unwrap().as_deref() == Some(name.as_str()) {
                return Err(Self::full());
            }
            self.mem.write(name, bytes)
        }
        fn remove(&self, name: String) -> Result<(), PassFfiError> {
            if *self.fail_remove.lock().unwrap() {
                return Err(Self::full());
            }
            self.mem.remove(name)
        }
        fn list(&self, prefix: String) -> Result<Vec<String>, PassFfiError> {
            self.mem.list(prefix)
        }
        fn folder(&self) -> Option<String> {
            None
        }
    }

    #[test]
    fn a_failed_write_leaves_the_session_as_the_disk() {
        let full = Arc::new(Full::default());
        let st: Arc<dyn LocalStorage> = full.clone();
        let s = PassSession::local_create(st.clone(), fetch(), PW.into(), 1).unwrap();
        let vid = first_vault(&s);
        let id = new_id();
        let rev = s
            .save_item(vid.clone(), id.clone(), item("old"), 0)
            .unwrap();
        full.fail(Some("store.json"));
        for _ in 0..2 {
            let e = msg(s
                .save_item(vid.clone(), id.clone(), item("new"), rev)
                .unwrap_err());
            assert!(e.contains("no space"), "a normal error, no panic: {e}");
            assert_eq!(titles(&s, &vid), ["old"]);
        }
        full.fail(None);
        s.save_item(vid.clone(), id, item("new"), rev).unwrap();
        drop(s);
        let s = PassSession::local_open_password(st, fetch(), PW.into()).unwrap();
        let vid = first_vault(&s);
        assert_eq!(titles(&s, &vid), ["new"]);
    }

    /// Fails at each file of a new vault; the same words then make it, with another password.
    #[test]
    fn a_failed_create_is_retried_with_the_same_words() {
        for file in ["root.json", "store.json"] {
            let full = Arc::new(Full::default());
            let st: Arc<dyn LocalStorage> = full.clone();
            let c = LocalCreate::begin().unwrap();
            let words = c.words().unwrap();
            c.acknowledge_saved().unwrap();
            full.fail(Some(file));
            for _ in 0..2 {
                let e = msg(c
                    .finish(st.clone(), fetch(), PW.into(), 1)
                    .err()
                    .expect("no space"));
                assert!(e.contains("no space"), "{file}: {e}");
                assert!(!local_exists(st.clone()), "{file}: nothing stays behind");
                assert!(st.list(String::new()).unwrap().is_empty());
            }
            // Back on the words step: the same words, and the tick still counts.
            assert!(c.words().unwrap() == words, "{file}: the words changed");
            c.acknowledge_saved().unwrap();
            let list: Vec<&str> = words.split(' ').collect();
            let right = c.challenge_positions().unwrap();
            let right = right.iter().map(|p| list[*p as usize - 1].to_string());
            c.confirm_words(right.collect()).unwrap();
            assert_eq!(
                msg(c.confirm_words(vec!["x".into(); 3]).unwrap_err()),
                "auth: wrong_words"
            );
            full.fail(None);
            let new = "another long passphrase 42";
            assert!(c.finish(st.clone(), fetch(), "short".into(), 1).is_err());
            let s = c.finish(st.clone(), fetch(), new.into(), 1).unwrap();
            first_vault(&s);
            assert!(s.local_phrase_words().unwrap().join(" ") == words);
            drop(s);
            local_check_master_key(st.clone(), words).unwrap();
            assert!(PassSession::local_open_password(st.clone(), fetch(), PW.into()).is_err());
            assert!(PassSession::local_open_password(st.clone(), fetch(), new.into()).is_ok());
            assert_eq!(
                msg(c.finish(st, fetch(), new.into(), 1).err().unwrap()),
                "wrong_state",
                "spent after success"
            );
        }
    }

    /// The half-made vault could not be removed either: the retry replaces it, and only its own.
    #[test]
    fn a_half_made_vault_is_replaced_by_its_own_retry_only() {
        let full = Arc::new(Full::default());
        let st: Arc<dyn LocalStorage> = full.clone();
        let c = LocalCreate::begin().unwrap();
        c.acknowledge_saved().unwrap();
        full.fail(Some("store.json"));
        *full.fail_remove.lock().unwrap() = true;
        assert!(c.finish(st.clone(), fetch(), PW.into(), 1).is_err());
        assert!(local_exists(st.clone()));
        full.fail(None);
        *full.fail_remove.lock().unwrap() = false;
        let other = LocalCreate::begin().unwrap();
        other.acknowledge_saved().unwrap();
        let e = other.finish(st.clone(), fetch(), PW.into(), 1).err();
        assert_eq!(msg(e.unwrap()), "already_exists");
        first_vault(&c.finish(st, fetch(), PW.into(), 1).unwrap());
    }

    #[test]
    fn a_vault_file_that_cannot_be_read_still_exists() {
        let full = Arc::new(Full::default());
        let st: Arc<dyn LocalStorage> = full.clone();
        assert!(!local_exists(st.clone()));
        PassSession::local_create(st.clone(), fetch(), PW.into(), 1).unwrap();
        *full.fail_read.lock().unwrap() = true;
        assert!(local_exists(st.clone()));
        assert!(local_has_secret(st, "face-id".into()).is_err());
    }

    #[test]
    fn has_secret_reads_the_vault_file() {
        let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
        let has = || local_has_secret(st.clone(), "face-id".into()).unwrap();
        assert!(!has());
        let s = PassSession::local_create(st.clone(), fetch(), PW.into(), 1).unwrap();
        assert!(!has());
        s.local_add_secret("face-id".into(), vec![7; 32]).unwrap();
        assert!(has());
        s.local_remove_secret("face-id".into()).unwrap();
        assert!(!has());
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
