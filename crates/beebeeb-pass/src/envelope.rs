//! Versioned envelope: `0x01 || nonce(12) || AES-256-GCM(key, nonce, plaintext, aad)`.
//!
//! This is the same construction as beebeeb-core's `encrypt::seal_raw_with_aad` (AES-256-GCM, random
//! 96-bit nonce, `nonce || ct || tag`), plus the one-byte version prefix. Core keeps that function
//! `pub(crate)`, so this module calls the same `aes-gcm` crate directly. TODO(core): export it and switch.

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use rand::RngCore;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::PassError;
use crate::model::{Item, VaultMeta};

pub const VERSION_V1: u8 = 1;
pub const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
/// Server limit on one item ciphertext (bytes of the envelope).
pub const MAX_CIPHERTEXT: usize = 64 * 1024;

pub const AAD_ITEM_V1: &[u8] = b"beebeeb/pass/item/v1";
pub const AAD_VAULT_META_V1: &[u8] = b"beebeeb/pass/vault-meta/v1";
pub const AAD_VAULT_KEY_V1: &[u8] = b"beebeeb/pass/vault-key/v1";

/// Random 32-byte per-vault key. Wiped on drop, not `Clone`.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct VaultKey([u8; 32]);

impl VaultKey {
    pub fn generate() -> Self {
        let mut k = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut k);
        Self(k)
    }
    pub fn from_bytes(b: [u8; 32]) -> Self {
        Self(b)
    }
    pub(crate) fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for VaultKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VaultKey([REDACTED])")
    }
}

pub(crate) fn seal(
    key: &[u8; 32],
    nonce: &[u8; NONCE_LEN],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, PassError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| PassError::Encrypt(e.to_string()))?;
    let ct = cipher
        .encrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|e| PassError::Encrypt(e.to_string()))?;
    let mut out = Vec::with_capacity(1 + NONCE_LEN + ct.len());
    out.push(VERSION_V1);
    out.extend_from_slice(nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

pub(crate) fn seal_random(
    key: &[u8; 32],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, PassError> {
    let mut nonce = [0u8; NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    seal(key, &nonce, plaintext, aad)
}

pub(crate) fn open(key: &[u8; 32], envelope: &[u8], aad: &[u8]) -> Result<Vec<u8>, PassError> {
    if envelope.len() < 1 + NONCE_LEN + TAG_LEN {
        return Err(PassError::Format("envelope too short".into()));
    }
    if envelope[0] != VERSION_V1 {
        return Err(PassError::Format(format!(
            "unknown envelope version {}",
            envelope[0]
        )));
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| PassError::Encrypt(e.to_string()))?;
    cipher
        .decrypt(
            Nonce::from_slice(&envelope[1..1 + NONCE_LEN]),
            Payload {
                msg: &envelope[1 + NONCE_LEN..],
                aad,
            },
        )
        .map_err(|_| PassError::Decrypt)
}

fn aad(label: &[u8], ids: &[&uuid::Uuid]) -> Vec<u8> {
    let mut a = label.to_vec();
    for id in ids {
        a.extend_from_slice(id.as_bytes());
    }
    a
}

pub fn item_aad(vault_id: &uuid::Uuid, item_id: &uuid::Uuid) -> Vec<u8> {
    aad(AAD_ITEM_V1, &[vault_id, item_id])
}
pub fn vault_meta_aad(vault_id: &uuid::Uuid) -> Vec<u8> {
    aad(AAD_VAULT_META_V1, &[vault_id])
}

pub fn encrypt_item(
    key: &VaultKey,
    vault_id: &uuid::Uuid,
    item_id: &uuid::Uuid,
    item: &Item,
) -> Result<Vec<u8>, PassError> {
    let json = serde_json::to_vec(item).map_err(|e| PassError::Format(e.to_string()))?;
    let env = seal_random(key.as_bytes(), &json, &item_aad(vault_id, item_id))?;
    if env.len() > MAX_CIPHERTEXT {
        return Err(PassError::Limit(format!(
            "item is {} bytes sealed, max {MAX_CIPHERTEXT}",
            env.len()
        )));
    }
    Ok(env)
}

pub fn decrypt_item(
    key: &VaultKey,
    vault_id: &uuid::Uuid,
    item_id: &uuid::Uuid,
    envelope: &[u8],
) -> Result<Item, PassError> {
    let json = open(key.as_bytes(), envelope, &item_aad(vault_id, item_id))?;
    serde_json::from_slice(&json).map_err(|e| PassError::Format(e.to_string()))
}

pub fn encrypt_vault_meta(
    key: &VaultKey,
    vault_id: &uuid::Uuid,
    meta: &VaultMeta,
) -> Result<Vec<u8>, PassError> {
    let json = serde_json::to_vec(meta).map_err(|e| PassError::Format(e.to_string()))?;
    seal_random(key.as_bytes(), &json, &vault_meta_aad(vault_id))
}

pub fn decrypt_vault_meta(
    key: &VaultKey,
    vault_id: &uuid::Uuid,
    envelope: &[u8],
) -> Result<VaultMeta, PassError> {
    let json = open(key.as_bytes(), envelope, &vault_meta_aad(vault_id))?;
    serde_json::from_slice(&json).map_err(|e| PassError::Format(e.to_string()))
}

/// Wrap a vault key for the personal vault: sealed under `pass_root` with the vault-key AAD.
/// `pass_root` is `derive_product_key(master, Product::Pass)`.
pub fn wrap_vault_key(
    pass_root: &beebeeb_core::product_keys::ProductKey,
    vault_id: &uuid::Uuid,
    key: &VaultKey,
) -> Result<Vec<u8>, PassError> {
    seal_random(
        pass_root.as_bytes(),
        key.as_bytes(),
        &aad(AAD_VAULT_KEY_V1, &[vault_id]),
    )
}

pub fn unwrap_vault_key(
    pass_root: &beebeeb_core::product_keys::ProductKey,
    vault_id: &uuid::Uuid,
    wrapped: &[u8],
) -> Result<VaultKey, PassError> {
    let mut raw = open(
        pass_root.as_bytes(),
        wrapped,
        &aad(AAD_VAULT_KEY_V1, &[vault_id]),
    )?;
    let arr: Result<[u8; 32], _> = raw.as_slice().try_into();
    raw.zeroize();
    arr.map(VaultKey::from_bytes)
        .map_err(|_| PassError::Format("wrapped vault key is not 32 bytes".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Field, FieldKind, ItemType};
    use beebeeb_core::kdf::MasterKey;
    use beebeeb_core::product_keys::{Product, derive_product_key};
    use uuid::Uuid;

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    /// Known answers computed with Node's OpenSSL AES-256-GCM (independent of the aes-gcm crate):
    /// key = 32 x 0x07, nonce = 00 01 .. 0b, plaintext `{"hello":"pass"}`, vault id = UUID 1, item id = UUID 2.
    #[test]
    fn envelope_matches_known_answers() {
        let key = [7u8; 32];
        let nonce: [u8; 12] = core::array::from_fn(|i| i as u8);
        let pt = br#"{"hello":"pass"}"#;
        let item = seal(&key, &nonce, pt, &item_aad(&id(1), &id(2))).unwrap();
        assert_eq!(
            hex(&item),
            "01000102030405060708090a0b63a381157165b66b4d9095fd912b4e87e6a93c9f7d0b99c97cc99b32573be78f"
        );
        let meta = seal(&key, &nonce, pt, &vault_meta_aad(&id(1))).unwrap();
        assert_eq!(
            hex(&meta),
            "01000102030405060708090a0b63a381157165b66b4d9095fd912b4e878eea3e223dcbe36a200ac8fc255f35e7"
        );
        assert_eq!(open(&key, &item, &item_aad(&id(1), &id(2))).unwrap(), pt);
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    fn sample() -> Item {
        let mut it = Item::new(ItemType::Login, "Example", 1_700_000_000_000);
        it.fields.push(Field {
            id: "f1".into(),
            name: "Username".into(),
            kind: FieldKind::Text,
            value: "guus".into(),
        });
        it.urls.push("https://example.com".into());
        it
    }

    #[test]
    fn item_json_shape() {
        let v: serde_json::Value = serde_json::to_value(sample()).unwrap();
        assert_eq!(v["type"], "login");
        assert_eq!(v["fields"][0]["kind"], "text");
        assert!(v.get("totp").is_none());
    }

    #[test]
    fn roundtrip_and_aad_binding() {
        let key = VaultKey::generate();
        let (v, i) = (Uuid::new_v4(), Uuid::new_v4());
        let env = encrypt_item(&key, &v, &i, &sample()).unwrap();
        assert_eq!(env[0], VERSION_V1);
        assert_eq!(decrypt_item(&key, &v, &i, &env).unwrap(), sample());
        // Moved to another item id or vault: refused.
        assert!(matches!(
            decrypt_item(&key, &v, &Uuid::new_v4(), &env),
            Err(PassError::Decrypt)
        ));
        assert!(matches!(
            decrypt_item(&key, &Uuid::new_v4(), &i, &env),
            Err(PassError::Decrypt)
        ));
        // Wrong key, tamper, truncation, unknown version.
        assert!(decrypt_item(&VaultKey::generate(), &v, &i, &env).is_err());
        let mut t = env.clone();
        *t.last_mut().unwrap() ^= 1;
        assert!(decrypt_item(&key, &v, &i, &t).is_err());
        assert!(decrypt_item(&key, &v, &i, &env[..20]).is_err());
        let mut bad = env.clone();
        bad[0] = 2;
        assert!(matches!(
            decrypt_item(&key, &v, &i, &bad),
            Err(PassError::Format(_))
        ));
        // An item envelope never opens as vault meta.
        assert!(decrypt_vault_meta(&key, &v, &env).is_err());
    }

    #[test]
    fn nonces_are_fresh() {
        let key = VaultKey::generate();
        let (v, i) = (Uuid::new_v4(), Uuid::new_v4());
        let a = encrypt_item(&key, &v, &i, &sample()).unwrap();
        let b = encrypt_item(&key, &v, &i, &sample()).unwrap();
        assert_ne!(a[1..13], b[1..13]);
    }

    #[test]
    fn oversize_item_is_refused() {
        let key = VaultKey::generate();
        let mut it = sample();
        it.notes = "x".repeat(MAX_CIPHERTEXT);
        assert!(matches!(
            encrypt_item(&key, &Uuid::new_v4(), &Uuid::new_v4(), &it),
            Err(PassError::Limit(_))
        ));
    }

    #[test]
    fn vault_key_wrap_roundtrip_and_binding() {
        let root = derive_product_key(&MasterKey::from_bytes([7u8; 32]), Product::Pass).unwrap();
        let other = derive_product_key(&MasterKey::from_bytes([8u8; 32]), Product::Pass).unwrap();
        let chat = derive_product_key(&MasterKey::from_bytes([7u8; 32]), Product::Chat).unwrap();
        let vault = Uuid::new_v4();
        let key = VaultKey::from_bytes([42u8; 32]);
        let wrapped = wrap_vault_key(&root, &vault, &key).unwrap();
        assert_eq!(
            unwrap_vault_key(&root, &vault, &wrapped)
                .unwrap()
                .as_bytes(),
            key.as_bytes()
        );
        assert!(unwrap_vault_key(&root, &Uuid::new_v4(), &wrapped).is_err());
        assert!(unwrap_vault_key(&other, &vault, &wrapped).is_err());
        assert!(unwrap_vault_key(&chat, &vault, &wrapped).is_err());
        assert_eq!(format!("{key:?}"), "VaultKey([REDACTED])");
    }

    #[test]
    fn vault_meta_roundtrip() {
        let key = VaultKey::generate();
        let v = Uuid::new_v4();
        let m = VaultMeta {
            name: "Personal".into(),
            icon: "key".into(),
        };
        let env = encrypt_vault_meta(&key, &v, &m).unwrap();
        assert_eq!(decrypt_vault_meta(&key, &v, &env).unwrap(), m);
    }
}
