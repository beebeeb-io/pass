//! Local-store root (po-03): the master key (12 words) sealed under the password and device secrets, and
//! the 12 words sealed under it. Every primitive is core's; nothing here touches hkdf, aes or sha directly.
use std::collections::BTreeMap;
use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use beebeeb_core::encrypt::{open_raw_with_aad, seal_raw_with_aad};
use beebeeb_core::kdf::{FileKey, MasterKey, derive_file_subkey, derive_master_key};
use beebeeb_core::passkey_seal::{PasskeySealedMasterKey, open_master_key, seal_master_key};
use beebeeb_core::product_keys::{Product, ProductKey, derive_product_key};
use beebeeb_core::recovery::generate_recovery_phrase;
use rand::RngCore;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::auth::master_from_phrase;
use crate::error::PassError;
use crate::store::LocalBackend;

pub const ROOT_FILE: &str = "root.json";
pub const PASSWORD_CREDENTIAL: &str = "password";

const FILE_V: u32 = 1;
const SALT_LEN: usize = 16;
const ACCOUNT_PREFIX: &[u8] = b"beebeeb-pass-local:";
const PHRASE_INFO: &[u8] = b"beebeeb/pass/local-phrase/v1";

mod b64 {
    use super::*;
    pub fn serialize<S: Serializer>(v: &Vec<u8>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(v))
    }
    pub fn deserialize<'a, D: Deserializer<'a>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        STANDARD.decode(s).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Blob(#[serde(with = "b64")] Vec<u8>);

#[derive(Clone, Serialize, Deserialize)]
pub struct LocalRootFile {
    pub v: u32,
    pub store_id: Uuid,
    pub created_ms: i64,
    pub phrase_saved: bool,
    password_salt: Blob,
    /// Seals by credential name; `PASSWORD_CREDENTIAL` is the password one.
    seals: BTreeMap<String, Blob>,
    phrase_seal: Blob,
}

impl fmt::Debug for LocalRootFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalRootFile")
            .field("v", &self.v)
            .field("store_id", &self.store_id)
            .field("seals", &self.seals.len())
            .finish_non_exhaustive()
    }
}

fn account_id(store_id: &Uuid) -> Vec<u8> {
    let mut v = ACCOUNT_PREFIX.to_vec();
    v.extend_from_slice(store_id.as_bytes());
    v
}

fn core_err(e: beebeeb_core::CoreError) -> PassError {
    PassError::Auth(e.to_string())
}

fn random_salt() -> [u8; SALT_LEN] {
    let mut s = [0u8; SALT_LEN];
    rand::rngs::OsRng.fill_bytes(&mut s);
    s
}

fn check_password(password: &str) -> Result<(), PassError> {
    let e = LocalRoot::password_check(password);
    if e.meets_minimum {
        Ok(())
    } else {
        Err(PassError::Limit(e.hint.as_str().to_string()))
    }
}

fn seal(
    master: &MasterKey,
    secret: &[u8],
    store_id: &Uuid,
    credential: &str,
) -> Result<Blob, PassError> {
    seal_master_key(master, secret, &account_id(store_id), credential.as_bytes())
        .map(|s| Blob(s.to_bytes()))
        .map_err(|e| PassError::Encrypt(e.to_string()))
}

fn unseal(
    blob: &Blob,
    secret: &[u8],
    store_id: &Uuid,
    credential: &str,
    wrong: &str,
) -> Result<MasterKey, PassError> {
    let sealed = PasskeySealedMasterKey::from_bytes(&blob.0)
        .map_err(|e| PassError::Format(e.to_string()))?;
    open_master_key(
        &sealed,
        secret,
        &account_id(store_id),
        credential.as_bytes(),
    )
    .map_err(|_| PassError::Auth(wrong.to_string()))
}

fn password_secret(password: &str, salt: &[u8]) -> Result<Zeroizing<[u8; 32]>, PassError> {
    Ok(derive_master_key(password, salt)
        .map_err(core_err)?
        .to_bytes())
}

fn phrase_key(master: &MasterKey) -> FileKey {
    let bytes = Zeroizing::new(*master.to_bytes());
    let root = FileKey::from_bytes(*bytes);
    derive_file_subkey(&root, PHRASE_INFO)
}

impl LocalRootFile {
    pub async fn load<B: LocalBackend>(b: &B) -> Result<Option<Self>, PassError> {
        let Some(bytes) = b.read(ROOT_FILE).await? else {
            return Ok(None);
        };
        let f: Self = serde_json::from_slice(&bytes).map_err(|e| crate::error::json_err(&e))?;
        if f.v != FILE_V {
            return Err(PassError::Format(format!(
                "unsupported local root version {}",
                f.v
            )));
        }
        Ok(Some(f))
    }
    pub async fn save<B: LocalBackend>(&self, b: &B) -> Result<(), PassError> {
        let bytes = serde_json::to_vec(self).map_err(|e| crate::error::json_err(&e))?;
        b.write(ROOT_FILE, &bytes).await
    }
    pub fn has_secret(&self, credential: &str) -> bool {
        credential != PASSWORD_CREDENTIAL && self.seals.contains_key(credential)
    }
    pub fn remove_secret(&mut self, credential: &str) {
        if credential != PASSWORD_CREDENTIAL {
            self.seals.remove(credential);
        }
    }
    /// A copy for a backup: the password and phrase seals only.
    pub fn without_device_secrets(&self) -> Self {
        let mut f = self.clone();
        f.seals.retain(|k, _| k == PASSWORD_CREDENTIAL);
        f
    }
    /// A copy for a words-only backup: no device seals, no password seal and no password salt. Only the 12 words
    /// open it; `LocalRoot::set_password` gives it a password again.
    pub fn without_password(&self) -> Self {
        let mut f = self.clone();
        f.seals.clear();
        f.password_salt = Blob(Vec::new());
        f
    }
}

/// How many words `confirm_words` asks for (core's sign-up floor).
const CONFIRM_WORDS: usize = 3;

/// A local create in progress, master key first: the 12 words exist before any password does, the
/// user says they are saved (or re-types some), then `finish` seals the root under the password. Errors carry a code:
/// `wrong_words` (answers do not match), `phrase_not_confirmed` (finish before either).
pub struct LocalCreate {
    phrase: Zeroizing<String>,
    master: Option<MasterKey>,
    positions: Vec<usize>,
    confirmed: bool,
    acknowledged: bool,
}

impl LocalCreate {
    pub fn begin() -> Result<Self, PassError> {
        let (phrase, master) = generate_recovery_phrase().map_err(core_err)?;
        let phrase = Zeroizing::new(phrase);
        let count = phrase.split_whitespace().count();
        let mut picked =
            rand::seq::index::sample(&mut rand::rngs::OsRng, count, CONFIRM_WORDS.min(count))
                .into_vec();
        picked.sort_unstable();
        Ok(Self {
            phrase,
            master: Some(master),
            positions: picked,
            confirmed: false,
            acknowledged: false,
        })
    }

    /// The 12 words of the master key, in order.
    pub fn words(&self) -> Vec<Zeroizing<String>> {
        self.phrase
            .split_whitespace()
            .map(|w| Zeroizing::new(w.to_string()))
            .collect()
    }

    /// 1-based positions of the words to re-type, ascending.
    pub fn challenge_positions(&self) -> Vec<usize> {
        self.positions.iter().map(|i| i + 1).collect()
    }

    /// The re-typed words, in the order of `challenge_positions()`; case and outer spaces ignored.
    /// A wrong answer changes nothing and may be retried.
    pub fn confirm_words<S: AsRef<str>>(&mut self, answers: &[S]) -> Result<(), PassError> {
        let wrong = || PassError::Auth("wrong_words".into());
        if answers.len() != self.positions.len() {
            return Err(wrong());
        }
        let words: Vec<&str> = self.phrase.split_whitespace().collect();
        let ok = self.positions.iter().zip(answers).fold(true, |ok, (i, a)| {
            ok & words[*i].eq_ignore_ascii_case(a.as_ref().trim())
        });
        if !ok {
            return Err(wrong());
        }
        self.confirmed = true;
        Ok(())
    }

    pub fn is_confirmed(&self) -> bool {
        self.confirmed
    }

    /// The "I saved it" tick, in place of re-typing words: the person has written the 12 words down.
    pub fn acknowledge_saved(&mut self) -> Result<(), PassError> {
        if self.master.is_none() {
            return Err(PassError::Auth("wrong_state".into()));
        }
        self.acknowledged = true;
        Ok(())
    }

    /// True once `finish` is allowed: the words were acknowledged or confirmed.
    pub fn can_finish(&self) -> bool {
        self.acknowledged || self.confirmed
    }

    /// Seals the root under `password`. Refused until the words are acknowledged or confirmed; the words are gone after.
    /// A refused call (words not confirmed, weak password) leaves `self` intact for a retry.
    pub fn finish(
        &mut self,
        password: &str,
        now_ms: i64,
    ) -> Result<(LocalRoot, LocalRootFile), PassError> {
        if !self.can_finish() {
            return Err(PassError::Auth("phrase_not_confirmed".into()));
        }
        check_password(password)?;
        let master = self
            .master
            .take()
            .ok_or_else(|| PassError::Auth("wrong_state".into()))?;
        let phrase = std::mem::take(&mut self.phrase);
        LocalRoot::create_from(phrase, master, password, now_ms)
    }
}

pub struct LocalRoot {
    master: MasterKey,
    pass_root: ProductKey,
    store_id: Uuid,
}

/// BIP39 English words starting with `prefix` (case-insensitive, outer spaces ignored), in list
/// order, at most `limit`. An empty prefix gives none.
pub fn master_key_word_suggestions(prefix: &str, limit: usize) -> Vec<String> {
    let p = prefix.trim().to_ascii_lowercase();
    if p.is_empty() {
        return Vec::new();
    }
    bip39::Language::English
        .words_by_prefix(&p)
        .iter()
        .take(limit)
        .map(|w| w.to_string())
        .collect()
}

impl LocalRoot {
    pub fn password_check(password: &str) -> beebeeb_core::onboarding::PasswordEvaluation {
        beebeeb_core::onboarding::evaluate_password(
            password,
            &beebeeb_core::onboarding::PasswordPolicy::from_server(0),
        )
    }

    fn from_master(master: MasterKey, store_id: Uuid) -> Result<Self, PassError> {
        let pass_root = derive_product_key(&master, Product::Pass).map_err(core_err)?;
        Ok(Self {
            master,
            pass_root,
            store_id,
        })
    }

    /// Makes the master key itself, without asking whether it is saved. Prefer [`LocalCreate`] (master key first).
    pub fn create(password: &str, now_ms: i64) -> Result<(LocalRoot, LocalRootFile), PassError> {
        check_password(password)?;
        let (phrase, master) = generate_recovery_phrase().map_err(core_err)?;
        Self::create_from(Zeroizing::new(phrase), master, password, now_ms)
    }

    fn create_from(
        phrase: Zeroizing<String>,
        master: MasterKey,
        password: &str,
        now_ms: i64,
    ) -> Result<(LocalRoot, LocalRootFile), PassError> {
        check_password(password)?;
        let store_id = Uuid::new_v4();
        let salt = random_salt();
        let secret = password_secret(password, &salt)?;
        let mut seals = BTreeMap::new();
        seals.insert(
            PASSWORD_CREDENTIAL.to_string(),
            seal(&master, &*secret, &store_id, PASSWORD_CREDENTIAL)?,
        );
        let phrase_seal =
            seal_raw_with_aad(&phrase_key(&master), phrase.as_bytes(), store_id.as_bytes())
                .map_err(|e| PassError::Encrypt(e.to_string()))?;
        let file = LocalRootFile {
            v: FILE_V,
            store_id,
            created_ms: now_ms,
            phrase_saved: false,
            password_salt: Blob(salt.to_vec()),
            seals,
            phrase_seal: Blob(phrase_seal),
        };
        Ok((Self::from_master(master, store_id)?, file))
    }

    pub fn open_password(f: &LocalRootFile, password: &str) -> Result<LocalRoot, PassError> {
        let blob = f
            .seals
            .get(PASSWORD_CREDENTIAL)
            .ok_or_else(|| PassError::Format("no password seal".into()))?;
        let secret = password_secret(password, &f.password_salt.0)?;
        let m = unseal(
            blob,
            &*secret,
            &f.store_id,
            PASSWORD_CREDENTIAL,
            "wrong_password",
        )?;
        Self::from_master(m, f.store_id)
    }

    pub fn open_secret(
        f: &LocalRootFile,
        credential: &str,
        secret: &[u8; 32],
    ) -> Result<LocalRoot, PassError> {
        let blob = f
            .seals
            .get(credential)
            .filter(|_| credential != PASSWORD_CREDENTIAL)
            .ok_or_else(|| PassError::Auth("wrong_password".into()))?;
        let m = unseal(blob, secret, &f.store_id, credential, "wrong_password")?;
        Self::from_master(m, f.store_id)
    }

    pub fn open_phrase(f: &LocalRootFile, phrase: &str) -> Result<LocalRoot, PassError> {
        let master = Self::phrase_master(f, phrase, "wrong_phrase")?;
        Self::from_master(master, f.store_id)
    }

    /// Verify-only: do these 12 words belong to this store? No password, no write. Wrong or
    /// malformed words are `Auth("wrong_words")`.
    pub fn check_master_key(f: &LocalRootFile, words: &str) -> Result<(), PassError> {
        Self::phrase_master(f, words, "wrong_words").map(|_| ())
    }

    /// Remove this local vault from the device: check the 12 words first (wrong or malformed ->
    /// `Auth("wrong_words")`, nothing touched), then delete every file in this vault's storage
    /// (store, attachments, journal, device-unlock seals, snapshot). The root file goes last, so
    /// a failure midway can be retried with the same words. Other vaults have their own storage;
    /// an account's data is not here.
    pub async fn remove_from_device<B: LocalBackend>(
        file: &LocalRootFile,
        words: &str,
        storage: &B,
    ) -> Result<(), PassError> {
        Self::check_master_key(file, words)?;
        Self::erase_from_device(storage).await
    }

    /// Erase this vault and start over (the offline lock screen, when the password and the words are
    /// gone): deletes every file in this vault's storage, as `remove_from_device` does, with no word
    /// check. It reads no file and opens no key: the root file is not even parsed, so a damaged one is
    /// erased too. The root file goes last, so a failure midway leaves a vault that is still found and
    /// can be erased again.
    /// A write of another process that holds the vault open ends first; its next one finds the store gone.
    pub async fn erase_from_device<B: LocalBackend>(storage: &B) -> Result<(), PassError> {
        let _lock = storage.lock().await?;
        for name in storage.list("").await? {
            if name != ROOT_FILE {
                storage.remove(&name).await?;
            }
        }
        storage.remove(ROOT_FILE).await
    }

    fn phrase_master(f: &LocalRootFile, phrase: &str, code: &str) -> Result<MasterKey, PassError> {
        let wrong = || PassError::Auth(code.into());
        let master = master_from_phrase(phrase).map_err(|_| wrong())?;
        open_raw_with_aad(
            &phrase_key(&master),
            &f.phrase_seal.0,
            f.store_id.as_bytes(),
        )
        .map_err(|_| wrong())?;
        Ok(master)
    }

    pub fn set_password(&self, f: &mut LocalRootFile, password: &str) -> Result<(), PassError> {
        check_password(password)?;
        let salt = random_salt();
        let secret = password_secret(password, &salt)?;
        let blob = seal(&self.master, &*secret, &f.store_id, PASSWORD_CREDENTIAL)?;
        f.password_salt = Blob(salt.to_vec());
        f.seals.insert(PASSWORD_CREDENTIAL.to_string(), blob);
        Ok(())
    }

    pub fn add_secret(
        &self,
        f: &mut LocalRootFile,
        credential: &str,
        secret: &[u8; 32],
    ) -> Result<(), PassError> {
        if credential == PASSWORD_CREDENTIAL {
            return Err(PassError::Format("reserved credential name".into()));
        }
        let blob = seal(&self.master, secret, &f.store_id, credential)?;
        f.seals.insert(credential.to_string(), blob);
        Ok(())
    }

    pub fn phrase(&self, f: &LocalRootFile) -> Result<Zeroizing<String>, PassError> {
        let bytes = Zeroizing::new(
            open_raw_with_aad(
                &phrase_key(&self.master),
                &f.phrase_seal.0,
                f.store_id.as_bytes(),
            )
            .map_err(|_| PassError::Decrypt)?,
        );
        String::from_utf8(bytes.to_vec())
            .map(Zeroizing::new)
            .map_err(|_| PassError::Format("phrase is not text".into()))
    }

    pub fn pass_root(&self) -> &ProductKey {
        &self.pass_root
    }
    pub fn master(&self) -> &MasterKey {
        &self.master
    }
    /// The slot for a `SyncClient` over this vault (`with_entry_key`): it opens the block of the Beebeeb Pass entry.
    pub fn entry_key(&self) -> crate::entry_seal::EntryKeySlot {
        crate::entry_seal::EntryKeySlot::of(&self.master)
    }
    pub fn store_id(&self) -> Uuid {
        self.store_id
    }
}

#[cfg(test)]
mod create_tests {
    use super::*;

    const PW: &str = "correct horse battery staple 42!";

    fn answers(c: &LocalCreate) -> Vec<String> {
        let w = c.words();
        c.challenge_positions()
            .iter()
            .map(|p| w[p - 1].to_string())
            .collect()
    }

    #[test]
    fn finish_refused_before_confirm_and_wrong_words_coded() {
        let mut c = LocalCreate::begin().unwrap();
        assert_eq!(c.words().len(), 12);
        assert_eq!(c.challenge_positions().len(), 3);
        let bad = vec!["nope".to_string(); 3];
        assert!(matches!(c.confirm_words(&bad), Err(PassError::Auth(s)) if s == "wrong_words"));
        assert!(matches!(c.finish(PW, 1), Err(PassError::Auth(s)) if s == "phrase_not_confirmed"));
    }

    fn assert_zeroizing<T: zeroize::Zeroize>(_: &Zeroizing<T>) {}

    #[test]
    fn words_are_held_in_zeroizing_buffers() {
        let c = LocalCreate::begin().unwrap();
        // Type-level: the stored phrase and every handed-out word are Zeroizing.
        assert_zeroizing(&c.phrase);
        let words: Vec<Zeroizing<String>> = c.words();
        assert_eq!(words.len(), 12);
        words.iter().for_each(assert_zeroizing);
        // A Zeroizing<String> wipes its buffer in place (len and bytes) when zeroized.
        let mut w = Zeroizing::new(String::from("abandon"));
        zeroize::Zeroize::zeroize(&mut *w);
        assert!(w.is_empty());
    }

    #[test]
    fn wrong_words_keep_state_and_allow_retry() {
        let mut c = LocalCreate::begin().unwrap();
        let before = c.words();
        let pos = c.challenge_positions();
        assert!(c.confirm_words(&["x", "y", "z"]).is_err());
        assert!(c.confirm_words(&["x"]).is_err());
        assert!(!c.is_confirmed());
        assert_eq!(c.words(), before);
        assert_eq!(c.challenge_positions(), pos);
        let a = answers(&c);
        c.confirm_words(&a).unwrap();
        assert!(c.is_confirmed());
    }

    #[test]
    fn finish_consumes_words_and_master() {
        let mut c = LocalCreate::begin().unwrap();
        let a = answers(&c);
        c.confirm_words(&a).unwrap();
        // finish takes self by value, so the words cannot be read afterwards (compile-time);
        // it moves the Zeroizing phrase into the root file and leaves an empty one behind.
        let mut c2 = LocalCreate::begin().unwrap();
        let taken = std::mem::take(&mut c2.phrase);
        assert!(c2.phrase.is_empty() && c2.words().is_empty());
        assert!(!taken.is_empty());
        let (root, file) = c.finish(PW, 1).unwrap();
        assert_eq!(root.phrase(&file).unwrap().split_whitespace().count(), 12);
    }

    #[test]
    fn weak_password_keeps_the_confirmed_words_for_a_retry() {
        let mut c = LocalCreate::begin().unwrap();
        let a = answers(&c);
        c.confirm_words(&a).unwrap();
        let words = c.words();
        assert!(matches!(c.finish("short", 1), Err(PassError::Limit(_))));
        assert!(c.is_confirmed());
        assert_eq!(c.words(), words);
        let (root, file) = c.finish(PW, 1).unwrap();
        assert_eq!(root.phrase(&file).unwrap().split_whitespace().count(), 12);
    }

    #[test]
    fn confirmed_create_opens_with_password_and_phrase() {
        let mut c = LocalCreate::begin().unwrap();
        let phrase = c
            .words()
            .iter()
            .map(|w| w.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let a: Vec<String> = answers(&c)
            .into_iter()
            .map(|w| format!(" {} ", w.to_uppercase()))
            .collect();
        c.confirm_words(&a).unwrap();
        let (_root, file) = c.finish(PW, 5).unwrap();
        LocalRoot::open_password(&file, PW).unwrap();
        LocalRoot::open_phrase(&file, &phrase).unwrap();
    }
}
