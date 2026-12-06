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
    let bytes = Zeroizing::new(
        <[u8; 32]>::try_from(plain.as_slice())
            .map_err(|_| PassError::Auth("wrong_password".into()))?,
    );
    Ok(MasterKey::from_bytes(*bytes))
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

/// Header of a secret-sealed blob (v2): magic plus version byte. A password blob (`seal_master`, v1, no
/// header, 76 bytes) is never read as v2: the length and the magic both differ.
const SECRET_MAGIC: &[u8; 4] = b"bbs\x02";
const SECRET_SALT_LEN: usize = 32;
const SECRET_LEN: usize = 32;
const SECRET_INFO: &[u8] = b"beebeeb-pass/secret-seal/v2";

fn secret_kek(secret: &[u8], salt: &[u8]) -> Result<Zeroizing<[u8; 32]>, PassError> {
    if secret.len() != SECRET_LEN {
        return Err(PassError::Auth("bad_secret_length".into()));
    }
    let mut okm = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(salt), secret)
        .expand(SECRET_INFO, &mut okm[..])
        .map_err(|_| PassError::Encrypt("hkdf".into()))?;
    Ok(okm)
}

/// Seals `master` under a random 32-byte device secret (HKDF-SHA256, no Argon2id):
/// `magic+version(4) || salt(32) || nonce(12) || ciphertext`; the header (magic, version, salt) is the AEAD's
/// associated data, so a flipped header byte fails to open. The blob is open-verified before it is
/// returned, so a host that renames it over an older blob never loses the older one to a bad write.
pub fn seal_master_secret(secret: &[u8], master: &MasterKey) -> Result<Vec<u8>, PassError> {
    let mut salt = [0u8; SECRET_SALT_LEN];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut salt);
    let kek = secret_kek(secret, &salt)?;
    let mut out = SECRET_MAGIC.to_vec();
    out.extend_from_slice(&salt);
    let master_bytes = Zeroizing::new(master.to_bytes());
    let blob = seal_raw_with_aad(&FileKey::from_bytes(*kek), &master_bytes[..], &out)
        .map_err(|e| PassError::Encrypt(e.to_string()))?;
    out.extend_from_slice(&blob);
    if *Zeroizing::new(open_master_secret(&out, secret)?.to_bytes()) != *master_bytes {
        return Err(PassError::Encrypt("seal_verify".into()));
    }
    Ok(out)
}

/// Opens a [`seal_master_secret`] blob. Errors (`PassError::Auth`): `bad_secret_length`, `wrong_format`
/// (not a v2 blob, e.g. a password blob), `wrong_secret`.
pub fn open_master_secret(sealed: &[u8], secret: &[u8]) -> Result<MasterKey, PassError> {
    if secret.len() != SECRET_LEN {
        return Err(PassError::Auth("bad_secret_length".into()));
    }
    let head = SECRET_MAGIC.len() + SECRET_SALT_LEN;
    // nonce(12) + 32 + tag(16) = 60 bytes after the header.
    if sealed.len() != head + 60 || !sealed.starts_with(SECRET_MAGIC) {
        return Err(PassError::Auth("wrong_format".into()));
    }
    let (header, blob) = sealed.split_at(head);
    let salt = &header[SECRET_MAGIC.len()..];
    let kek = secret_kek(secret, salt)?;
    let plain = Zeroizing::new(
        open_raw_with_aad(&FileKey::from_bytes(*kek), blob, header)
            .map_err(|_| PassError::Auth("wrong_secret".into()))?,
    );
    let bytes = Zeroizing::new(
        <[u8; 32]>::try_from(plain.as_slice())
            .map_err(|_| PassError::Auth("wrong_secret".into()))?,
    );
    Ok(MasterKey::from_bytes(*bytes))
}
