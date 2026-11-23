//! The local unlock file: the account master key sealed under the platform unlock and under the password.
//!
//! The server keeps no password-wrapped master key, so after the first sign-in (password) and recovery phrase the
//! master key lives only here, sealed twice with core's `seal_master_key`:
//! - under the Hello secret (`hello::secret`): needs the person's face, finger or PIN on this device;
//! - under `derive_master_key(password, local salt)`: the fallback when Hello is missing or declined.
//!
//! The session token is sealed under a key derived from the master key (HKDF, `beebeeb/pass/keybag/v1`), so nothing usable sits in plaintext on disk.
//! Only ciphertext, the account email and the API root are written.

use std::path::{Path, PathBuf};

use beebeeb_core::kdf::{FileKey, MasterKey, derive_file_subkey, derive_master_key};
use beebeeb_core::passkey_seal::{PasskeySealedMasterKey, open_master_key, seal_master_key};
use beebeeb_pass::api::{b64, unb64};
use beebeeb_pass::envelope::{VaultKey, decrypt_vault_meta, encrypt_vault_meta};
use beebeeb_pass::model::VaultMeta;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::hello;

const FILE: &str = "account.json";
const PASSWORD_ID: &[u8] = b"password";
/// Context (AAD) the session token is sealed under.
const TOKEN_CONTEXT: Uuid = Uuid::from_u128(0xbee_beeb_0000_4000_8000_0000_7001);

#[derive(Debug, PartialEq, Eq)]
pub enum KeyError {
    /// The password (or Hello secret) does not open the master key.
    Wrong,
    /// Damaged file or a derivation that failed.
    Failed,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Keybag {
    pub api: String,
    pub email: String,
    password_salt: String,
    password_blob: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hello_blob: Option<String>,
    token_blob: String,
}

/// The data folder: `BEEBEEB_PASS_DIR`, else the OS data folder (`platform::data_dir`).
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("BEEBEEB_PASS_DIR") {
        return PathBuf::from(d);
    }
    crate::platform::data_dir()
}

/// Write `bytes` to `path` through a temp file and a rename, so a crash never leaves half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

fn account_id(email: &str) -> Vec<u8> {
    email.trim().to_lowercase().into_bytes()
}

fn seal(
    master: &MasterKey,
    secret: &[u8],
    email: &str,
    credential: &[u8],
) -> Result<String, KeyError> {
    let sealed = seal_master_key(master, secret, &account_id(email), credential)
        .map_err(|_| KeyError::Failed)?;
    Ok(b64(&sealed.to_bytes()))
}

fn open(blob: &str, secret: &[u8], email: &str, credential: &[u8]) -> Result<MasterKey, KeyError> {
    let bytes = unb64(blob).map_err(|_| KeyError::Failed)?;
    let sealed = PasskeySealedMasterKey::from_bytes(&bytes).map_err(|_| KeyError::Failed)?;
    open_master_key(&sealed, secret, &account_id(email), credential).map_err(|_| KeyError::Wrong)
}

fn password_secret(password: &str, salt: &[u8]) -> Result<MasterKey, KeyError> {
    derive_master_key(password, salt).map_err(|_| KeyError::Failed)
}

/// HKDF label for the key the session token is sealed under.
const TOKEN_KEY_LABEL: &[u8] = b"beebeeb/pass/keybag/v1";

/// The token key is derived from the master key with core's HKDF; the raw master key never seals anything here.
fn token_key(master: &MasterKey) -> VaultKey {
    let ikm = FileKey::from_bytes(*master.to_bytes());
    VaultKey::from_bytes(*derive_file_subkey(&ikm, TOKEN_KEY_LABEL).as_bytes())
}

fn seal_token(master: &MasterKey, token: &str) -> Result<String, KeyError> {
    let meta = VaultMeta {
        name: token.to_string(),
        icon: String::new(),
        color: String::new(),
    };
    let sealed = encrypt_vault_meta(&token_key(master), &TOKEN_CONTEXT, &meta)
        .map_err(|_| KeyError::Failed)?;
    Ok(b64(&sealed))
}

impl Keybag {
    /// Seal `master` under the password, and under `hello` when this device gave a secret.
    pub fn create(
        api: &str,
        email: &str,
        master: &MasterKey,
        token: &str,
        password: &str,
        hello: Option<&[u8; 32]>,
    ) -> Result<Self, KeyError> {
        let mut salt = [0u8; 16];
        salt.copy_from_slice(&Uuid::new_v4().into_bytes());
        let pw = password_secret(password, &salt)?;
        Ok(Self {
            api: api.to_string(),
            email: email.trim().to_string(),
            password_salt: b64(&salt),
            password_blob: seal(master, &*pw.to_bytes(), email, PASSWORD_ID)?,
            hello_blob: hello
                .map(|h| seal(master, h, email, hello::CREDENTIAL_ID))
                .transpose()?,
            token_blob: seal_token(master, token)?,
        })
    }

    pub fn has_hello(&self) -> bool {
        self.hello_blob.is_some()
    }

    /// The master key and session token, from the password. `Wrong` when the password does not open it.
    pub fn open_password(&self, password: &str) -> Result<(MasterKey, String), KeyError> {
        let salt = unb64(&self.password_salt).map_err(|_| KeyError::Failed)?;
        let pw = password_secret(password, &salt)?;
        let master = open(
            &self.password_blob,
            &*pw.to_bytes(),
            &self.email,
            PASSWORD_ID,
        )?;
        let token = self.open_token(&master)?;
        Ok((master, token))
    }

    /// The master key and session token, from the Hello secret.
    pub fn open_hello(&self, secret: &[u8; 32]) -> Result<(MasterKey, String), KeyError> {
        let blob = self.hello_blob.as_deref().ok_or(KeyError::Failed)?;
        let master = open(blob, secret, &self.email, hello::CREDENTIAL_ID)?;
        let token = self.open_token(&master)?;
        Ok((master, token))
    }

    pub fn open_token(&self, master: &MasterKey) -> Result<String, KeyError> {
        let bytes = unb64(&self.token_blob).map_err(|_| KeyError::Failed)?;
        decrypt_vault_meta(&token_key(master), &TOKEN_CONTEXT, &bytes)
            .map(|m| m.name)
            .map_err(|_| KeyError::Failed)
    }

    /// A fresh session token after a re-sign-in.
    pub fn replace_token(&mut self, master: &MasterKey, token: &str) -> Result<(), KeyError> {
        self.token_blob = seal_token(master, token)?;
        Ok(())
    }

    pub fn load(dir: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let json = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        write_atomic(&dir.join(FILE), &json)
    }

    /// Forget this account on this device (sign-out).
    pub fn erase(dir: &Path) {
        let _ = std::fs::remove_file(dir.join(FILE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn master() -> MasterKey {
        MasterKey::from_bytes([42u8; 32])
    }

    #[test]
    fn password_and_hello_both_open_it_and_a_wrong_secret_does_not() {
        let hello = [7u8; 32];
        let bag = Keybag::create(
            "https://x/api",
            "Guus@Beebeeb.io",
            &master(),
            "tok-1",
            "pw-one",
            Some(&hello),
        )
        .unwrap();
        let (m, t) = bag.open_password("pw-one").unwrap();
        assert_eq!((*m.to_bytes(), t.as_str()), ([42u8; 32], "tok-1"));
        let (m, t) = bag.open_hello(&hello).unwrap();
        assert_eq!((*m.to_bytes(), t.as_str()), ([42u8; 32], "tok-1"));
        assert_eq!(bag.open_password("pw-two").err(), Some(KeyError::Wrong));
        assert_eq!(bag.open_hello(&[8u8; 32]).err(), Some(KeyError::Wrong));
    }

    #[test]
    fn no_hello_blob_means_no_hello_unlock() {
        let bag = Keybag::create("a", "a@b.c", &master(), "t", "pw", None).unwrap();
        assert!(!bag.has_hello());
        assert_eq!(bag.open_hello(&[7u8; 32]).err(), Some(KeyError::Failed));
    }

    #[test]
    fn the_file_holds_no_key_and_no_token_in_the_clear() {
        let dir = std::env::temp_dir().join(format!("bbpass-kb-{}", Uuid::new_v4()));
        let bag = Keybag::create(
            "https://x/api",
            "a@b.c",
            &master(),
            "SECRET-SESSION-TOKEN",
            "pw",
            Some(&[7u8; 32]),
        )
        .unwrap();
        bag.save(&dir).unwrap();
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(!text.contains("SECRET-SESSION-TOKEN") && !text.contains("pw\""));
        let back = Keybag::load(&dir).unwrap();
        assert!(back.open_password("pw").is_ok());
        Keybag::erase(&dir);
        assert!(Keybag::load(&dir).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_new_token_replaces_the_old_one() {
        let mut bag = Keybag::create("a", "a@b.c", &master(), "old", "pw", None).unwrap();
        bag.replace_token(&master(), "new").unwrap();
        assert_eq!(bag.open_password("pw").unwrap().1, "new");
    }
}
