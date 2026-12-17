//! Proton Pass unencrypted export (`Proton Pass/Data.json`, bare or inside the export zip).
//!
//! Layout: `{"version","userId","encrypted":false,"vaults":{"<shareId>":{"name","items":[{"data":
//! {"metadata":{"name","note"},"extraFields":[…],"type","content":{…}},"state","aliasEmail","pinned",
//! "createTime","modifyTime","files"}]}}}`; times are unix seconds, `state` 2 is trash. The vault name
//! becomes a tag and the item's source vault (`Import::item_vaults`). Aliases: the alias address is kept in
//! the notes, the alias itself cannot be created.

use std::io::Read;

use aes::cipher::{
    BlockEncrypt, BlockSizeUser, KeyInit,
    generic_array::{GenericArray, typenum::U16},
};
use aes::{Aes128, Aes192, Aes256};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use sha2::{Digest, Sha256, Sha384, Sha512};
use zeroize::Zeroize;

use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, Passkey, Section};
use serde_json::Value;

use crate::{Builder, Import, ImportError, add_field, add_url};

const NAME: &str = "proton json";

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn arr<'a>(v: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
    v.get(k).and_then(Value::as_array).into_iter().flatten()
}

fn secs_ms(v: &Value, k: &str) -> Option<i64> {
    v.get(k)
        .and_then(Value::as_i64)
        .filter(|n| *n > 0)
        .map(|n| n.saturating_mul(1000))
}

/// One extra field / section field: `{"fieldName","type":"text|hidden|totp|timestamp","data":{…}}`.
fn extra(f: &Value) -> Option<Field> {
    let data = f.get("data").unwrap_or(&Value::Null);
    let (kind, value) = match s(f, "type") {
        "hidden" => (FieldKind::Hidden, s(data, "content")),
        "totp" => (
            FieldKind::Otp,
            if s(data, "totpUri").is_empty() {
                s(data, "content")
            } else {
                s(data, "totpUri")
            },
        ),
        "timestamp" => (FieldKind::Date, s(data, "timestamp")),
        _ => (FieldKind::Text, s(data, "content")),
    };
    if value.is_empty() {
        return None;
    }
    let name = s(f, "fieldName");
    Some(Field::new(
        if name.is_empty() { "Field" } else { name },
        kind,
        value,
    ))
}

fn sections(item: &mut Item, list: &Value) {
    for sec in list.as_array().into_iter().flatten() {
        let fields: Vec<Field> = arr(sec, "sectionFields").filter_map(extra).collect();
        if !fields.is_empty() {
            item.sections.push(Section {
                id: uuid::Uuid::new_v4().to_string(),
                name: s(sec, "sectionName").to_string(),
                fields,
            });
        }
    }
}

fn join(parts: &[&str], sep: &str) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(sep)
}

/// Armored (`-----BEGIN PGP MESSAGE-----`) or binary OpenPGP data, as Proton's encrypted export is.
fn is_pgp(data: &[u8]) -> bool {
    let t = data.trim_ascii_start();
    t.starts_with(b"-----BEGIN PGP MESSAGE-----") || data.first().is_some_and(|b| b & 0x80 != 0)
}

fn dearmor(data: &[u8]) -> Result<Vec<u8>, ImportError> {
    let bad = || ImportError::Format(NAME, "bad PGP armor".into());
    let text = std::str::from_utf8(data).map_err(|_| bad())?;
    let mut b64 = String::new();
    let mut in_body = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with("-----BEGIN") {
            in_body = false;
            b64.clear();
            // Armor headers (`Version: …`) run until the first blank line.
            continue;
        }
        if line.starts_with("-----END") {
            return B64.decode(b64).map_err(|_| bad());
        }
        if !in_body {
            if line.is_empty() {
                in_body = true;
            }
            continue;
        }
        if !line.starts_with('=') {
            b64.push_str(line); // a line starting with '=' is the CRC24
        }
    }
    Err(bad())
}

/// One OpenPGP packet: (tag, body). Handles old and new headers and partial body lengths.
fn packets(mut d: &[u8]) -> Result<Vec<(u8, Vec<u8>)>, ImportError> {
    let bad = || ImportError::Format(NAME, "damaged PGP data".into());
    let mut out = Vec::new();
    while let Some((&h, rest)) = d.split_first() {
        if h & 0x80 == 0 {
            return Err(bad());
        }
        d = rest;
        let mut body = Vec::new();
        let tag;
        if h & 0x40 != 0 {
            tag = h & 0x3f;
            loop {
                let (&l, r) = d.split_first().ok_or_else(bad)?;
                d = r;
                let (len, partial) = match l {
                    0..=191 => (l as usize, false),
                    192..=223 => {
                        let (&l2, r) = d.split_first().ok_or_else(bad)?;
                        d = r;
                        (((l as usize - 192) << 8) + l2 as usize + 192, false)
                    }
                    255 => {
                        let b = d.get(..4).ok_or_else(bad)?;
                        d = &d[4..];
                        (u32::from_be_bytes(b.try_into().unwrap()) as usize, false)
                    }
                    _ => (1usize << (l & 0x1f), true),
                };
                body.extend_from_slice(d.get(..len).ok_or_else(bad)?);
                d = &d[len..];
                if !partial {
                    break;
                }
            }
        } else {
            tag = (h >> 2) & 0x0f;
            let n = match h & 3 {
                0 => 1,
                1 => 2,
                2 => 4,
                _ => 0,
            };
            let len = if n == 0 {
                d.len()
            } else {
                let b = d.get(..n).ok_or_else(bad)?;
                d = &d[n..];
                b.iter().fold(0usize, |a, x| (a << 8) | *x as usize)
            };
            body.extend_from_slice(d.get(..len).ok_or_else(bad)?);
            d = &d[len..];
        }
        out.push((tag, body));
    }
    Ok(out)
}

fn hash_s2k(hash: u8, input: &[u8]) -> Option<Vec<u8>> {
    // Digest of `input` fed as a stream is the same as one update, so callers build the repeated input.
    Some(match hash {
        8 => Sha256::digest(input).to_vec(),
        9 => Sha384::digest(input).to_vec(),
        10 => Sha512::digest(input).to_vec(),
        _ => return None,
    })
}

/// OpenPGP string-to-key (simple, salted, iterated-and-salted) -> `len` key bytes.
fn s2k(spec: &[u8], password: &[u8], len: usize) -> Result<(Vec<u8>, usize), ImportError> {
    let bad = || ImportError::Format(NAME, "unsupported PGP key derivation".into());
    let kind = *spec.first().ok_or_else(bad)?;
    let hash = *spec.get(1).ok_or_else(bad)?;
    let (salt, count, used): (&[u8], usize, usize) = match kind {
        0 => (&[], 0, 2),
        1 => (spec.get(2..10).ok_or_else(bad)?, 0, 10),
        3 => {
            let c = *spec.get(10).ok_or_else(bad)? as usize;
            (
                spec.get(2..10).ok_or_else(bad)?,
                (16 + (c & 15)) << ((c >> 4) + 6),
                11,
            )
        }
        _ => return Err(bad()),
    };
    let mut unit = salt.to_vec();
    unit.extend_from_slice(password);
    let total = count.max(unit.len());
    let mut key = Vec::new();
    let mut preload = 0usize;
    while key.len() < len {
        let mut input = vec![0u8; preload];
        while input.len() < preload + total {
            input.extend_from_slice(&unit);
        }
        input.truncate(preload + total);
        key.extend(hash_s2k(hash, &input).ok_or_else(bad)?);
        input.zeroize();
        preload += 1;
    }
    key.truncate(len);
    Ok((key, used))
}

/// OpenPGP CFB (zero IV, no resync) decrypt in place.
fn cfb_decrypt<C: BlockEncrypt + BlockSizeUser<BlockSize = U16>>(c: &C, buf: &mut [u8]) {
    let mut prev = [0u8; 16];
    for chunk in buf.chunks_mut(16) {
        let mut ks = GenericArray::<u8, U16>::from(prev);
        c.encrypt_block(&mut ks);
        let mut next = [0u8; 16];
        next[..chunk.len()].copy_from_slice(chunk);
        for (b, k) in chunk.iter_mut().zip(ks) {
            *b ^= k;
        }
        prev = next;
    }
}

fn cfb_decrypt_with(algo: u8, key: &[u8], buf: &mut [u8]) -> Option<()> {
    match algo {
        7 => cfb_decrypt(&Aes128::new_from_slice(key).ok()?, buf),
        8 => cfb_decrypt(&Aes192::new_from_slice(key).ok()?, buf),
        9 => cfb_decrypt(&Aes256::new_from_slice(key).ok()?, buf),
        _ => return None,
    }
    Some(())
}

fn key_len(algo: u8) -> Option<usize> {
    match algo {
        7 => Some(16),
        8 => Some(24),
        9 => Some(32),
        _ => None,
    }
}

/// Literal data out of a decrypted packet stream (looking through compressed packets).
fn literal(stream: &[u8], depth: u8) -> Result<Vec<u8>, ImportError> {
    let bad = |m: &str| ImportError::Format(NAME, m.into());
    for (tag, body) in packets(stream)? {
        match tag {
            11 => {
                let name_len = *body.get(1).ok_or_else(|| bad("damaged PGP data"))? as usize;
                return body
                    .get(2 + name_len + 4..)
                    .map(<[u8]>::to_vec)
                    .ok_or_else(|| bad("damaged PGP data"));
            }
            8 if depth < 4 => {
                let (algo, data) = body.split_first().ok_or_else(|| bad("damaged PGP data"))?;
                let cap = crate::limits::MAX_INFLATED_BYTES;
                let out = match algo {
                    0 => data.to_vec(),
                    1 => capped(flate2::read::DeflateDecoder::new(data), cap)?,
                    2 => capped(flate2::read::ZlibDecoder::new(data), cap)?,
                    _ => return Err(bad("unsupported PGP compression")),
                };
                return literal(&out, depth + 1);
            }
            _ => {}
        }
    }
    Err(bad("no data in the PGP message"))
}

/// Password-encrypted OpenPGP message (SKESK v4 + SEIPD v1), as Proton Pass writes its encrypted export.
fn pgp_decrypt(data: &[u8], password: Option<&str>) -> Result<Vec<u8>, ImportError> {
    let unsupported = || ImportError::Format(NAME, "unsupported PGP encryption".into());
    let password = password
        .filter(|p| !p.is_empty())
        .ok_or(ImportError::PasswordRequired)?;
    let armored;
    let raw = if data.trim_ascii_start().starts_with(b"-----BEGIN") {
        armored = dearmor(data)?;
        &armored[..]
    } else {
        data
    };
    let pkts = packets(raw)?;
    let (_, enc) = pkts
        .iter()
        .find(|(t, b)| *t == 18 && b.first() == Some(&1))
        .ok_or_else(unsupported)?;
    for (_, sk) in pkts.iter().filter(|(t, _)| *t == 3) {
        if sk.first() != Some(&4) {
            continue;
        }
        let Some(algo) = sk.get(1).copied() else {
            continue;
        };
        let Some(klen) = key_len(algo) else { continue };
        let (mut key, used) = s2k(&sk[2..], password.as_bytes(), klen)?;
        let esk = &sk[2 + used..];
        let (algo, mut key) = if esk.is_empty() {
            (algo, key)
        } else {
            // Encrypted session key: algo byte followed by the key, under the S2K key.
            let mut e = esk.to_vec();
            cfb_decrypt_with(algo, &key, &mut e).ok_or_else(unsupported)?;
            key.zeroize();
            let a = e[0];
            if key_len(a) != Some(e.len() - 1) {
                e.zeroize();
                continue;
            }
            let k = e[1..].to_vec();
            e.zeroize();
            (a, k)
        };
        let mut buf = enc[1..].to_vec();
        let ok = cfb_decrypt_with(algo, &key, &mut buf).is_some()
            && buf.len() > 18 + 22
            && buf[14] == buf[16]
            && buf[15] == buf[17];
        key.zeroize();
        if !ok {
            buf.zeroize();
            continue;
        }
        // Strip the 16-byte random prefix + 2 check bytes and the 22-byte MDC trailer.
        let end = buf.len() - 22;
        let res = literal(&buf[18..end], 0);
        buf.zeroize();
        return match res {
            Err(ImportError::Format(..)) => Err(ImportError::WrongPassword),
            r => r,
        };
    }
    Err(ImportError::WrongPassword)
}

/// Proton Pass `.json` export, or the `.zip` holding it, or either one PGP-encrypted with the export
/// password (the `.pgp` file Proton writes for an encrypted export).
pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    password: Option<&str>,
) -> Result<Import, ImportError> {
    if is_pgp(data) {
        let mut decrypted = pgp_decrypt(data, password)?;
        let r = import_plain(&decrypted, now_ms);
        decrypted.zeroize();
        r
    } else {
        import_plain(data, now_ms)
    }
}

fn import_plain(data: &[u8], now_ms: i64) -> Result<Import, ImportError> {
    let err = |m: String| ImportError::Format(NAME, m);
    let json: Vec<u8> = if data.starts_with(b"PK") {
        let mut zip =
            zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|e| err(e.to_string()))?;
        let name = (0..zip.len())
            .filter_map(|i| {
                zip.name_for_index(i)
                    .and_then(|r| r.ok())
                    .map(|c| c.into_owned())
            })
            .find(|n| n.to_lowercase().ends_with("data.json"))
            .ok_or_else(|| err("no Data.json in the zip".into()))?;
        let mut f = zip.by_name(&name).map_err(|e| err(e.to_string()))?;
        capped(&mut f, crate::limits::MAX_INFLATED_BYTES)?
    } else {
        data.to_vec()
    };
    let root: Value = serde_json::from_slice(&json).map_err(|e| err(e.to_string()))?;
    if root.get("encrypted").and_then(Value::as_bool) == Some(true) {
        return Err(ImportError::Encrypted);
    }
    let vaults = root
        .get("vaults")
        .and_then(Value::as_object)
        .ok_or_else(|| err("no vaults object".into()))?;
    let mut b = Builder::default();
    for vault in vaults.values() {
        let vault_name = s(vault, "name").trim();
        for e in arr(vault, "items") {
            let d = e.get("data").unwrap_or(&Value::Null);
            let meta = d.get("metadata").unwrap_or(&Value::Null);
            let title = s(meta, "name");
            let content = d.get("content").unwrap_or(&Value::Null);
            let kind = s(d, "type");
            let ty = match kind {
                "login" => ItemType::Login,
                "alias" | "note" => ItemType::Note,
                "creditCard" => ItemType::Card,
                "identity" => ItemType::Identity,
                "custom" => ItemType::Custom,
                other => {
                    b.skip(title, format!("unsupported item type {other}"));
                    continue;
                }
            };
            let mut item = Item::new(ty, title, now_ms);
            item.notes = s(meta, "note").to_string();
            item.created = secs_ms(e, "createTime").unwrap_or(now_ms);
            item.updated = secs_ms(e, "modifyTime").unwrap_or(item.created);
            item.pinned = e.get("pinned").and_then(Value::as_bool).unwrap_or(false);
            if e.get("state").and_then(Value::as_i64) == Some(2) {
                item.trashed = Some(item.updated);
            }
            if !vault_name.is_empty() {
                item.tags.push(vault_name.to_string());
            }
            match kind {
                "login" => {
                    let (user, mail) = (s(content, "itemUsername"), s(content, "itemEmail"));
                    add_field(
                        &mut item,
                        "Username",
                        FieldKind::Text,
                        if user.is_empty() { mail } else { user },
                    );
                    if !user.is_empty() && mail != user {
                        add_field(&mut item, "Email", FieldKind::Email, mail);
                    }
                    add_field(
                        &mut item,
                        "Password",
                        FieldKind::Hidden,
                        s(content, "password"),
                    );
                    let totp = s(content, "totpUri");
                    if !totp.is_empty() {
                        item.totp = Some(totp.to_string());
                    }
                    for u in arr(content, "urls") {
                        add_url(&mut item, u.as_str().unwrap_or(""));
                    }
                    for p in arr(content, "passkeys") {
                        let key = s(p, "content");
                        if key.is_empty() {
                            b.skip(title, "passkey without key material");
                            continue;
                        }
                        let first = |a: &str, c: &str| {
                            if s(p, a).is_empty() {
                                s(p, c).to_string()
                            } else {
                                s(p, a).to_string()
                            }
                        };
                        item.passkeys.push(Passkey {
                            id: uuid::Uuid::new_v4().to_string(),
                            rp_id: first("rpId", "domain"),
                            user_name: s(p, "userName").to_string(),
                            user_handle: first("userHandle", "userId"),
                            credential_id: first("credentialId", "keyId"),
                            key: key.to_string(),
                            alg: -7,
                            created: secs_ms(p, "createTime").unwrap_or(item.created),
                        });
                    }
                }
                "alias" => {
                    // The address is kept; the alias itself needs mail infrastructure we do not have.
                    let alias = s(e, "aliasEmail");
                    if !alias.is_empty() {
                        let line = format!("Proton alias: {alias}");
                        item.notes = if item.notes.is_empty() {
                            line
                        } else {
                            format!("{line}\n{}", item.notes)
                        };
                    }
                    b.skip(
                        title,
                        "email alias itself not imported (address kept in the note)",
                    );
                }
                "creditCard" => {
                    add_field(
                        &mut item,
                        "Cardholder",
                        FieldKind::Text,
                        s(content, "cardholderName"),
                    );
                    add_field(&mut item, "Number", FieldKind::Hidden, s(content, "number"));
                    let exp = s(content, "expirationDate");
                    add_field(&mut item, "Expiry", FieldKind::Month, exp);
                    if !exp.is_empty() {
                        item.expires = Some(exp.to_string());
                    }
                    add_field(
                        &mut item,
                        "CVC",
                        FieldKind::Hidden,
                        s(content, "verificationNumber"),
                    );
                    add_field(&mut item, "PIN", FieldKind::Pin, s(content, "pin"));
                }
                "identity" => {
                    let name = if s(content, "fullName").is_empty() {
                        join(
                            &[
                                s(content, "firstName"),
                                s(content, "middleName"),
                                s(content, "lastName"),
                            ],
                            " ",
                        )
                    } else {
                        s(content, "fullName").to_string()
                    };
                    add_field(&mut item, "Full name", FieldKind::Text, &name);
                    add_field(&mut item, "Email", FieldKind::Email, s(content, "email"));
                    add_field(
                        &mut item,
                        "Phone",
                        FieldKind::Phone,
                        s(content, "phoneNumber"),
                    );
                    add_field(
                        &mut item,
                        "Birth date",
                        FieldKind::Date,
                        s(content, "birthdate"),
                    );
                    let addr = join(
                        &[
                            s(content, "streetAddress"),
                            s(content, "floor"),
                            s(content, "zipOrPostalCode"),
                            s(content, "city"),
                            s(content, "county"),
                            s(content, "stateOrProvince"),
                            s(content, "countryOrRegion"),
                        ],
                        ", ",
                    );
                    add_field(&mut item, "Address", FieldKind::Multiline, &addr);
                    add_field(
                        &mut item,
                        "Company",
                        FieldKind::Text,
                        s(content, "organization"),
                    );
                    add_field(&mut item, "Gender", FieldKind::Text, s(content, "gender"));
                    add_field(
                        &mut item,
                        "SSN",
                        FieldKind::Hidden,
                        s(content, "socialSecurityNumber"),
                    );
                    add_field(
                        &mut item,
                        "Passport",
                        FieldKind::Hidden,
                        s(content, "passportNumber"),
                    );
                    add_field(
                        &mut item,
                        "License",
                        FieldKind::Hidden,
                        s(content, "licenseNumber"),
                    );
                    add_field(&mut item, "Website", FieldKind::Url, s(content, "website"));
                    sections(
                        &mut item,
                        content.get("extraSections").unwrap_or(&Value::Null),
                    );
                }
                "custom" => sections(&mut item, content.get("sections").unwrap_or(&Value::Null)),
                _ => {}
            }
            item.fields.extend(arr(d, "extraFields").filter_map(extra));
            if e.get("files")
                .and_then(Value::as_array)
                .is_some_and(|f| !f.is_empty())
            {
                b.skip(
                    title,
                    "attachments not imported (add them again after the import)",
                );
            }
            if kind == "login" {
                let alias = s(e, "aliasEmail");
                if !alias.is_empty() {
                    let line = format!("Proton alias: {alias}");
                    item.notes = if item.notes.is_empty() {
                        line
                    } else {
                        format!("{}\n{line}", item.notes)
                    };
                }
            }
            b.push_in_vault(item, vault_name);
        }
    }
    Ok(b.finish())
}

/// Inflates at most `cap` bytes; more is a decompression bomb and an error.
fn capped(r: impl Read, cap: u64) -> Result<Vec<u8>, ImportError> {
    crate::limits::read_capped(r, cap).map_err(|e| match e {
        Ok(()) => ImportError::Format(
            NAME,
            "the file inflates beyond what an import accepts".into(),
        ),
        Err(_) => ImportError::Format(NAME, "damaged PGP data".into()),
    })
}

#[cfg(test)]
mod vault_tests {
    use super::*;

    #[test]
    fn every_item_records_its_source_vault_in_order() {
        let data = include_bytes!("../tests/fixtures/proton-3-vaults.json");
        let r = import(data, 1, None).unwrap();
        assert_eq!(r.item_vaults.len(), r.items.len());
        for (i, it) in r.items.iter().enumerate() {
            let v = r.vault_of(i).unwrap();
            assert!(
                it.tags.iter().any(|t| t == v),
                "the vault tag stays at parse time"
            );
        }
        let mut names: Vec<(&str, usize)> = r
            .preview
            .vaults
            .iter()
            .map(|(n, c)| (n.as_str(), *c))
            .collect();
        names.sort();
        assert_eq!(names, vec![("Family", 2), ("Personal", 4), ("Work", 3)]);
    }
}
