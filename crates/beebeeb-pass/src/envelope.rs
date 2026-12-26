//! Versioned envelope: `0x01 || nonce(12) || AES-256-GCM(key, nonce, plaintext, aad)`.
//!
//! The frame after the version byte is core's `encrypt::seal_raw_with_aad` (AES-256-GCM, random 96-bit
//! nonce, `nonce || ct || tag`); this module only adds the one-byte version prefix.

use beebeeb_core::encrypt::{open_raw_with_aad, seal_raw_with_aad};
use beebeeb_core::kdf::FileKey;
use rand::RngCore;
use serde_json::{Map, Value};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::PassError;
use crate::model::{Item, VaultMeta};

pub const VERSION_V1: u8 = 1;
pub const VERSION_V2: u8 = 2;
pub const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
/// Server limit on one item ciphertext (bytes of the envelope).
pub const MAX_CIPHERTEXT: usize = 64 * 1024;

pub const AAD_ITEM_V1: &[u8] = b"beebeeb/pass/item/v1";
pub const AAD_ITEM_V2: &[u8] = b"beebeeb/pass/item/v2";
pub const AAD_ITEM_KEY_V1: &[u8] = b"beebeeb/pass/item-key/v1";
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
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for VaultKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VaultKey([REDACTED])")
    }
}

/// Random 32-byte per-item key (envelope v2). Wiped on drop, not `Clone`. Kept across edits; a
/// single-item share and the item's attachments use it.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct ItemKey([u8; 32]);

impl ItemKey {
    pub fn generate() -> Self {
        let mut k = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut k);
        Self(k)
    }
    pub fn from_bytes(b: [u8; 32]) -> Self {
        Self(b)
    }
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for ItemKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ItemKey([REDACTED])")
    }
}

pub(crate) fn seal_random(
    key: &[u8; 32],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, PassError> {
    let frame = seal_raw_with_aad(&FileKey::from_bytes(*key), plaintext, aad)
        .map_err(|e| PassError::Encrypt(e.to_string()))?;
    let mut out = Vec::with_capacity(1 + frame.len());
    out.push(VERSION_V1);
    out.extend_from_slice(&frame);
    Ok(out)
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
    open_raw_with_aad(&FileKey::from_bytes(*key), &envelope[1..], aad)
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

pub fn item_aad_v2(vault_id: &uuid::Uuid, item_id: &uuid::Uuid) -> Vec<u8> {
    aad(AAD_ITEM_V2, &[vault_id, item_id])
}
pub fn item_key_aad(vault_id: &uuid::Uuid, item_id: &uuid::Uuid) -> Vec<u8> {
    aad(AAD_ITEM_KEY_V1, &[vault_id, item_id])
}

fn raw_seal(key: &[u8; 32], plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>, PassError> {
    seal_raw_with_aad(&FileKey::from_bytes(*key), plaintext, aad)
        .map_err(|e| PassError::Encrypt(e.to_string()))
}

/// Seal an item as a v2 envelope under a fresh item key; returns the envelope. Use
/// [`encrypt_item_with_key`] to keep the key of an existing item.
pub fn encrypt_item(
    key: &VaultKey,
    vault_id: &uuid::Uuid,
    item_id: &uuid::Uuid,
    item: &Item,
) -> Result<Vec<u8>, PassError> {
    encrypt_item_with_key(key, &ItemKey::generate(), vault_id, item_id, item)
}

/// v2: `0x02 || len(u16 BE) || wrapped_item_key || item frame`, each frame core's `nonce || ct || tag`.
pub fn encrypt_item_with_key(
    key: &VaultKey,
    item_key: &ItemKey,
    vault_id: &uuid::Uuid,
    item_id: &uuid::Uuid,
    item: &Item,
) -> Result<Vec<u8>, PassError> {
    let json = serde_json::to_vec(item).map_err(|e| crate::error::json_err(&e))?;
    let wrapped = raw_seal(
        key.as_bytes(),
        item_key.as_bytes(),
        &item_key_aad(vault_id, item_id),
    )?;
    let body = raw_seal(item_key.as_bytes(), &json, &item_aad_v2(vault_id, item_id))?;
    let len = u16::try_from(wrapped.len())
        .map_err(|_| PassError::Format("wrapped key too long".into()))?;
    let mut env = Vec::with_capacity(3 + wrapped.len() + body.len());
    env.push(VERSION_V2);
    env.extend_from_slice(&len.to_be_bytes());
    env.extend_from_slice(&wrapped);
    env.extend_from_slice(&body);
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
    decrypt_item_keyed(key, vault_id, item_id, envelope).map(|(i, _)| i)
}

/// Open a v1 or v2 envelope. The item key is `Some` for v2 (keep it for the next save), `None` for v1.
pub fn decrypt_item_keyed(
    key: &VaultKey,
    vault_id: &uuid::Uuid,
    item_id: &uuid::Uuid,
    envelope: &[u8],
) -> Result<(Item, Option<ItemKey>), PassError> {
    match envelope.first() {
        Some(&VERSION_V2) => {
            let short = || PassError::Format("envelope too short".into());
            let len = u16::from_be_bytes(envelope.get(1..3).ok_or_else(short)?.try_into().unwrap())
                as usize;
            let wrapped = envelope.get(3..3 + len).ok_or_else(short)?;
            let body = &envelope[3 + len..];
            let mut raw = open_raw_with_aad(
                &FileKey::from_bytes(*key.as_bytes()),
                wrapped,
                &item_key_aad(vault_id, item_id),
            )
            .map_err(|_| PassError::Decrypt)?;
            let arr: Result<[u8; 32], _> = raw.as_slice().try_into();
            raw.zeroize();
            let ik = ItemKey::from_bytes(
                arr.map_err(|_| PassError::Format("wrapped item key is not 32 bytes".into()))?,
            );
            let json = open_raw_with_aad(
                &FileKey::from_bytes(*ik.as_bytes()),
                body,
                &item_aad_v2(vault_id, item_id),
            )
            .map_err(|_| PassError::Decrypt)?;
            let item = serde_json::from_slice(&json).map_err(|e| crate::error::json_err(&e))?;
            Ok((item, Some(ik)))
        }
        _ => {
            let json = open(key.as_bytes(), envelope, &item_aad(vault_id, item_id))?;
            let item = serde_json::from_slice(&json).map_err(|e| crate::error::json_err(&e))?;
            Ok((item, None))
        }
    }
}

/// Seal an item as a legacy v1 envelope (tests and migration tooling only).
pub fn encrypt_item_v1(
    key: &VaultKey,
    vault_id: &uuid::Uuid,
    item_id: &uuid::Uuid,
    item: &Item,
) -> Result<Vec<u8>, PassError> {
    let json = serde_json::to_vec(item).map_err(|e| crate::error::json_err(&e))?;
    seal_random(key.as_bytes(), &json, &item_aad(vault_id, item_id))
}

pub fn encrypt_vault_meta(
    key: &VaultKey,
    vault_id: &uuid::Uuid,
    meta: &VaultMeta,
) -> Result<Vec<u8>, PassError> {
    let json = serde_json::to_vec(meta).map_err(|e| crate::error::json_err(&e))?;
    seal_random(key.as_bytes(), &json, &vault_meta_aad(vault_id))
}

pub fn decrypt_vault_meta(
    key: &VaultKey,
    vault_id: &uuid::Uuid,
    envelope: &[u8],
) -> Result<VaultMeta, PassError> {
    let json = open(key.as_bytes(), envelope, &vault_meta_aad(vault_id))?;
    serde_json::from_slice(&json).map_err(|e| crate::error::json_err(&e))
}

/// The vault metadata as it stands, with the keys [`VaultMeta`] does not know.
pub fn open_vault_meta_raw(
    key: &VaultKey,
    vault_id: &uuid::Uuid,
    envelope: &[u8],
) -> Result<Map<String, Value>, PassError> {
    let json = open(key.as_bytes(), envelope, &vault_meta_aad(vault_id))?;
    serde_json::from_slice(&json).map_err(|e| crate::error::json_err(&e))
}

/// [`encrypt_vault_meta`] for metadata from [`open_vault_meta_raw`].
pub fn seal_vault_meta_raw(
    key: &VaultKey,
    vault_id: &uuid::Uuid,
    meta: &Map<String, Value>,
) -> Result<Vec<u8>, PassError> {
    let json = serde_json::to_vec(meta).map_err(|e| crate::error::json_err(&e))?;
    seal_random(key.as_bytes(), &json, &vault_meta_aad(vault_id))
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
    /// key = 32 x 0x07, nonce = 00 01 .. 0b (opened here: the nonce is random on seal), plaintext `{"hello":"pass"}`, vault id = UUID 1, item id = UUID 2.
    #[test]
    fn envelope_matches_known_answers() {
        let key = [7u8; 32];
        let pt = br#"{"hello":"pass"}"#;
        let item = unhex(
            "01000102030405060708090a0b63a381157165b66b4d9095fd912b4e87e6a93c9f7d0b99c97cc99b32573be78f",
        );
        let meta = unhex(
            "01000102030405060708090a0b63a381157165b66b4d9095fd912b4e878eea3e223dcbe36a200ac8fc255f35e7",
        );
        assert_eq!(open(&key, &item, &item_aad(&id(1), &id(2))).unwrap(), pt);
        assert_eq!(open(&key, &meta, &vault_meta_aad(&id(1))).unwrap(), pt);
        assert!(open(&key, &item, &vault_meta_aad(&id(1))).is_err());
    }

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn sample() -> Item {
        let mut it = Item::new(ItemType::Login, "Example", 1_700_000_000_000);
        it.fields.push(Field {
            id: "f1".into(),
            name: "Username".into(),
            kind: FieldKind::Text,
            value: "guus".into(),
            requestable: false,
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
        assert_eq!(env[0], VERSION_V2);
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
        bad[0] = 9;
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
        assert_ne!(a[3..15], b[3..15]);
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
            color: "teal".into(),
        };
        let env = encrypt_vault_meta(&key, &v, &m).unwrap();
        assert_eq!(decrypt_vault_meta(&key, &v, &env).unwrap(), m);
        // The raw pair keeps a key the struct does not know, in the same envelope.
        let mut raw = open_vault_meta_raw(&key, &v, &env).unwrap();
        raw.insert("later".into(), serde_json::json!(["x"]));
        let env = seal_vault_meta_raw(&key, &v, &raw).unwrap();
        assert_eq!(open_vault_meta_raw(&key, &v, &env).unwrap(), raw);
        assert_eq!(decrypt_vault_meta(&key, &v, &env).unwrap(), m);
        assert!(open_vault_meta_raw(&key, &Uuid::new_v4(), &env).is_err());
    }
}
