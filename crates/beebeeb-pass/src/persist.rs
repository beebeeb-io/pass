#![allow(unused_variables, clippy::too_many_arguments)]
//! Stored session: the sealed master key and the sealed session token kept in the browser KV.
//!
//! `sealed` = `salt(16) || nonce(12) || AES-256-GCM(kek, master_key)`, `kek = derive_master_key(password, salt)`.
//! `session` = `nonce || AES-256-GCM(HKDF-SHA256(master_key, "beebeeb/pass/web-session/v1"), token, aad = device_id)`.
//! Bodies are filled by pass-web-31 (wave 4).
use beebeeb_core::kdf::MasterKey;

use crate::error::PassError;

/// Seals `master` under the password: `salt(16) || nonce(12) || ciphertext`.
pub fn seal_master(password: &str, master: &MasterKey) -> Result<Vec<u8>, PassError> {
    todo!("pass-web-31")
}

/// Opens a `sealed` blob with the password (Argon2id, 256 MiB). Wrong password: `PassError::Auth`.
pub fn open_master(sealed: &[u8], password: &str) -> Result<MasterKey, PassError> {
    todo!("pass-web-31")
}

/// Seals the session token under a key derived from the master key, bound to `device_id`.
pub fn seal_session(master: &MasterKey, device_id: &str, token: &str) -> Result<Vec<u8>, PassError> {
    todo!("pass-web-31")
}

/// Opens a sealed session; returns the token. Fails when `device_id` or the master key differ.
pub fn open_session(master: &MasterKey, device_id: &str, sealed: &[u8]) -> Result<String, PassError> {
    todo!("pass-web-31")
}
