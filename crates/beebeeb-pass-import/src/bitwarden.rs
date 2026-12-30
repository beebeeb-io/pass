use aes::Aes256;
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use beebeeb_pass::model::{FieldKind, Item, ItemType};
use cbc::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

use crate::time::parse_rfc3339_ms;
use crate::{Builder, Import, ImportError, add_field, add_url};

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// Bitwarden unencrypted `.json` export.
pub fn import_bitwarden_json(data: &[u8], now_ms: i64) -> Result<Import, ImportError> {
    import(data, now_ms, None)
}

type HmacSha256 = Hmac<Sha256>;

fn mac(key: &[u8], parts: &[&[u8]]) -> HmacSha256 {
    let mut m = <HmacSha256 as Mac>::new_from_slice(key).expect("hmac takes any key length");
    for p in parts {
        m.update(p);
    }
    m
}

/// PBKDF2-HMAC-SHA256, one 32-byte block.
fn pbkdf2_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut u: [u8; 32] = mac(password, &[salt, &1u32.to_be_bytes()])
        .finalize()
        .into_bytes()
        .into();
    let mut out = u;
    for _ in 1..iterations.max(1) {
        u = mac(password, &[&u]).finalize().into_bytes().into();
        for (o, b) in out.iter_mut().zip(u) {
            *o ^= b;
        }
    }
    u.zeroize();
    out
}

/// Bitwarden EncString type 2: `2.<iv>|<ciphertext>|<mac>` (base64). Opens it with the stretched key.
fn open_enc_string(s: &str, enc: &[u8; 32], mac_key: &[u8; 32]) -> Result<Vec<u8>, ImportError> {
    let bad = || ImportError::Format("bitwarden json", "bad encrypted string".into());
    let body = s.strip_prefix("2.").ok_or_else(bad)?;
    let mut it = body.split('|').map(|p| B64.decode(p).map_err(|_| bad()));
    let (iv, ct, tag) = match (it.next(), it.next(), it.next(), it.next()) {
        (Some(a), Some(b), Some(c), None) => (a?, b?, c?),
        _ => return Err(bad()),
    };
    mac(mac_key, &[&iv, &ct])
        .verify_slice(&tag)
        .map_err(|_| ImportError::WrongPassword)?;
    let mut buf = ct;
    let dec = cbc::Decryptor::<Aes256>::new_from_slices(enc, &iv).map_err(|_| bad())?;
    let n = dec
        .decrypt_padded_mut::<Pkcs7>(&mut buf)
        .map_err(|_| ImportError::WrongPassword)?
        .len();
    buf.truncate(n);
    Ok(buf)
}

/// Password-protected export: derive the master key (PBKDF2 or Argon2id), stretch it with HKDF-Expand
/// into the AES and MAC keys, check `encKeyValidation_DO_NOT_EDIT`, then decrypt `data`.
fn decrypt_protected(root: &Value, password: Option<&str>) -> Result<Vec<u8>, ImportError> {
    let err = |m: &str| ImportError::Format("bitwarden json", m.into());
    let password = password
        .filter(|p| !p.is_empty())
        .ok_or(ImportError::PasswordRequired)?;
    let salt = root
        .get("salt")
        .and_then(Value::as_str)
        .ok_or_else(|| err("no salt"))?;
    let iterations = root
        .get("kdfIterations")
        .and_then(Value::as_u64)
        .unwrap_or(600_000);
    let kdf_type = root.get("kdfType").and_then(Value::as_u64).unwrap_or(0);
    if kdf_type == 0 {
        crate::limits::check_pbkdf2("bitwarden json", iterations)?;
    } else if kdf_type == 1 {
        let mem = root.get("kdfMemory").and_then(Value::as_u64).unwrap_or(0);
        let par = root
            .get("kdfParallelism")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        crate::limits::check_argon2(
            "bitwarden json",
            mem.saturating_mul(1 << 20),
            iterations,
            par,
        )?;
    }
    let iterations = u32::try_from(iterations).map_err(|_| err("bad kdf iterations"))?;
    let mut master: [u8; 32] = match root.get("kdfType").and_then(Value::as_u64).unwrap_or(0) {
        0 => pbkdf2_sha256(password.as_bytes(), salt.as_bytes(), iterations),
        1 => {
            let mem_mib = root
                .get("kdfMemory")
                .and_then(Value::as_u64)
                .ok_or_else(|| err("no kdfMemory"))?;
            let par = root
                .get("kdfParallelism")
                .and_then(Value::as_u64)
                .ok_or_else(|| err("no kdfParallelism"))?;
            let to_u32 = |n: u64| u32::try_from(n).map_err(|_| err("bad argon2 parameter"));
            let params = argon2::Params::new(
                to_u32(mem_mib)?.saturating_mul(1024),
                iterations,
                to_u32(par)?,
                Some(32),
            )
            .map_err(|_| err("bad argon2 parameters"))?;
            let hashed_salt = Sha256::digest(salt.as_bytes());
            let mut out = [0u8; 32];
            argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
                .hash_password_into(password.as_bytes(), &hashed_salt, &mut out)
                .map_err(|_| err("argon2 failed"))?;
            out
        }
        _ => return Err(err("unsupported kdf")),
    };
    // HKDF-Expand (no extract) with info "enc" / "mac": T(1) = HMAC(prk, info || 0x01).
    let mut enc: [u8; 32] = mac(&master, &[b"enc", &[1]]).finalize().into_bytes().into();
    let mut mk: [u8; 32] = mac(&master, &[b"mac", &[1]]).finalize().into_bytes().into();
    master.zeroize();
    let res = (|| {
        let check = root
            .get("encKeyValidation_DO_NOT_EDIT")
            .and_then(Value::as_str)
            .ok_or_else(|| err("no key validation"))?;
        open_enc_string(check, &enc, &mk)?;
        let data = root
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| err("no data"))?;
        open_enc_string(data, &enc, &mk)
    })();
    enc.zeroize();
    mk.zeroize();
    res
}

/// Bitwarden `.json`: plain, or password-protected (`encrypted` + `passwordProtected`).
pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    password: Option<&str>,
) -> Result<Import, ImportError> {
    let mut root: Value = serde_json::from_slice(data)
        .map_err(|e| ImportError::Format("bitwarden json", e.to_string()))?;
    if root.get("encrypted").and_then(Value::as_bool) == Some(true) {
        if root.get("passwordProtected").and_then(Value::as_bool) != Some(true) {
            // Account-key encrypted export: only Bitwarden itself can open it.
            return Err(ImportError::Encrypted);
        }
        let mut plain = decrypt_protected(&root, password)?;
        let parsed = serde_json::from_slice::<Value>(&plain);
        plain.zeroize();
        root = parsed.map_err(|e| ImportError::Format("bitwarden json", e.to_string()))?;
    }
    let entries = root
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| ImportError::Format("bitwarden json", "no items array".into()))?;
    let now = now_ms;
    let mut b = Builder::default();
    for e in entries {
        let title = s(e, "name");
        let ty = match e.get("type").and_then(Value::as_i64) {
            Some(1) => ItemType::Login,
            Some(2) => ItemType::Note,
            Some(3) => ItemType::Card,
            Some(4) => ItemType::Identity,
            other => {
                b.skip(title, format!("unsupported item type {other:?}"));
                continue;
            }
        };
        let mut item = Item::new(ty, title, now);
        item.notes = s(e, "notes").to_string();
        item.created = parse_rfc3339_ms(s(e, "creationDate")).unwrap_or(now);
        item.updated = parse_rfc3339_ms(s(e, "revisionDate")).unwrap_or(item.created);
        match ty {
            ItemType::Login => {
                let l = e.get("login").cloned().unwrap_or(Value::Null);
                add_field(&mut item, "Username", FieldKind::Text, s(&l, "username"));
                add_field(&mut item, "Password", FieldKind::Hidden, s(&l, "password"));
                let totp = s(&l, "totp");
                if !totp.is_empty() {
                    item.totp = Some(totp.to_string());
                }
                for u in l
                    .get("uris")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    add_url(&mut item, s(u, "uri"));
                }
                if l.get("fido2Credentials")
                    .and_then(Value::as_array)
                    .is_some_and(|p| !p.is_empty())
                {
                    b.part(title, "passkey not in this import");
                }
            }
            ItemType::Card => {
                let c = e.get("card").cloned().unwrap_or(Value::Null);
                add_field(
                    &mut item,
                    "Cardholder",
                    FieldKind::Text,
                    s(&c, "cardholderName"),
                );
                add_field(&mut item, "Brand", FieldKind::Text, s(&c, "brand"));
                add_field(&mut item, "Number", FieldKind::Hidden, s(&c, "number"));
                let (m, y) = (s(&c, "expMonth"), s(&c, "expYear"));
                if !m.is_empty() || !y.is_empty() {
                    add_field(&mut item, "Expiry", FieldKind::Text, &format!("{m}/{y}"));
                }
                add_field(&mut item, "Security code", FieldKind::Hidden, s(&c, "code"));
            }
            ItemType::Identity => {
                let i = e.get("identity").cloned().unwrap_or(Value::Null);
                let name = ["title", "firstName", "middleName", "lastName"]
                    .iter()
                    .map(|k| s(&i, k))
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                add_field(&mut item, "Name", FieldKind::Text, &name);
                add_field(&mut item, "Email", FieldKind::Email, s(&i, "email"));
                add_field(&mut item, "Phone", FieldKind::Phone, s(&i, "phone"));
                add_field(&mut item, "Username", FieldKind::Text, s(&i, "username"));
                add_field(&mut item, "Company", FieldKind::Text, s(&i, "company"));
                let addr = [
                    "address1",
                    "address2",
                    "address3",
                    "postalCode",
                    "city",
                    "state",
                    "country",
                ]
                .iter()
                .map(|k| s(&i, k))
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join(", ");
                add_field(&mut item, "Address", FieldKind::Text, &addr);
                add_field(&mut item, "SSN", FieldKind::Hidden, s(&i, "ssn"));
                add_field(
                    &mut item,
                    "Passport",
                    FieldKind::Hidden,
                    s(&i, "passportNumber"),
                );
                add_field(
                    &mut item,
                    "License",
                    FieldKind::Hidden,
                    s(&i, "licenseNumber"),
                );
            }
            ItemType::Note => {}
            _ => {}
        }
        for f in e
            .get("fields")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let kind = match f.get("type").and_then(Value::as_i64) {
                Some(1) => FieldKind::Hidden,
                _ => FieldKind::Text,
            };
            add_field(&mut item, s(f, "name"), kind, s(f, "value"));
        }
        b.push(item);
    }
    Ok(b.finish())
}
