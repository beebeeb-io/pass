//! Stored session: the sealed master key and the sealed session token kept in the browser KV.
//!
//! `sealed` = `salt(16) || nonce(12) || AES-256-GCM(kek, master_key)`, `kek = derive_master_key(password, salt)`.
//! `session` = `nonce || AES-256-GCM(HKDF-SHA256(master_key, "beebeeb/pass/web-session/v1"), token, aad = device_id)`.
use beebeeb_core::encrypt::{open_raw_with_aad, seal_raw_with_aad};
use beebeeb_core::kdf::{FileKey, MasterKey};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::error::PassError;

const SALT_LEN: usize = 16;
const SESSION_INFO: &[u8] = b"beebeeb/pass/web-session/v1";

fn session_key(master: &MasterKey) -> Result<FileKey, PassError> {
    let mut okm = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(None, &master.to_bytes()[..])
        .expand(SESSION_INFO, &mut okm[..])
        .map_err(|_| PassError::Encrypt("hkdf".into()))?;
    Ok(FileKey::from_bytes(*okm))
}

/// Seals `master` under the password: `salt(16) || nonce(12) || ciphertext`.
pub fn seal_master(password: &str, master: &MasterKey) -> Result<Vec<u8>, PassError> {
    let mut salt = [0u8; SALT_LEN];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut salt);
    let kek = beebeeb_core::kdf::derive_master_key(password, &salt)
        .map_err(|e| PassError::Auth(e.to_string()))?;
    let blob = beebeeb_core::blob::encrypt_blob(&kek.to_bytes(), &master.to_bytes()[..])
        .map_err(|e| PassError::Encrypt(e.to_string()))?;
    let mut out = salt.to_vec();
    out.extend_from_slice(&blob);
    Ok(out)
}

/// Opens a `sealed` blob with the password (Argon2id, 256 MiB). Wrong password: `PassError::Auth`.
pub fn open_master(sealed: &[u8], password: &str) -> Result<MasterKey, PassError> {
    if sealed.len() <= SALT_LEN {
        return Err(PassError::Auth("wrong_password".into()));
    }
    let (salt, blob) = sealed.split_at(SALT_LEN);
    let kek = beebeeb_core::kdf::derive_master_key(password, salt)
        .map_err(|e| PassError::Auth(e.to_string()))?;
    let plain = Zeroizing::new(
        beebeeb_core::blob::decrypt_blob(&kek.to_bytes(), blob)
            .map_err(|_| PassError::Auth("wrong_password".into()))?,
    );
    let bytes: [u8; 32] = plain
        .as_slice()
        .try_into()
        .map_err(|_| PassError::Auth("wrong_password".into()))?;
    Ok(MasterKey::from_bytes(bytes))
}

/// Seals the session token under a key derived from the master key, bound to `device_id`.
pub fn seal_session(
    master: &MasterKey,
    device_id: &str,
    token: &str,
) -> Result<Vec<u8>, PassError> {
    seal_raw_with_aad(
        &session_key(master)?,
        token.as_bytes(),
        device_id.as_bytes(),
    )
    .map_err(|e| PassError::Encrypt(e.to_string()))
}

/// Opens a sealed session; returns the token. Fails when `device_id` or the master key differ.
pub fn open_session(
    master: &MasterKey,
    device_id: &str,
    sealed: &[u8],
) -> Result<String, PassError> {
    let plain = Zeroizing::new(
        open_raw_with_aad(&session_key(master)?, sealed, device_id.as_bytes())
            .map_err(|_| PassError::Decrypt)?,
    );
    String::from_utf8(plain.to_vec()).map_err(|_| PassError::Decrypt)
}
