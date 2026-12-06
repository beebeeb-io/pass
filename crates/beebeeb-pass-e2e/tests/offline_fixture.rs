//! The 300-item fixture of the offline epic's real check. Ignored: run with
//! `BB_OFFLINE_OUT=<dir> cargo test -p beebeeb-pass-e2e --locked --test offline_fixture -- --ignored`.
//!
//! Writes to `$BB_OFFLINE_OUT`: `offline-300.bbpass` (encrypted Beebeeb export, file password
//! [`FILE_PASSWORD`], a test value), `manifest.json`, and `att-1k.bin`, `att-300k.bin`, `att-9m.bin`
//! (deterministic bytes; the 9 MiB one is 3 chunks). The manifest is deterministic: item hashes leave out what
//! is random or changes on import/edit (ids, created, updated, tags, passkeys, attachments, field ids).
//! `offline_verify.rs` holds the same `canon` function: keep the two in step.

use std::collections::BTreeMap;

use beebeeb_pass::export::{ArchiveWriter, document};
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType};
use beebeeb_pass::passkey_provider;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const FILE_PASSWORD: &str = "fixture-file-pass-1";
const NOW: i64 = 1_700_000_000_000;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn sha(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

fn b64u(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut o = String::new();
    for c in b.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |a, (i, x)| a | (*x as u32) << (16 - 8 * i));
        for i in 0..=c.len() {
            o.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    o
}

/// Key-sorted compact JSON.
fn canon(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let sorted: BTreeMap<_, _> = m.iter().collect();
            let parts: Vec<String> = sorted
                .into_iter()
                .map(|(k, v)| format!("{}:{}", Value::String(k.clone()), canon(v)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(a) => format!("[{}]", a.iter().map(canon).collect::<Vec<_>>().join(",")),
        other => other.to_string(),
    }
}

fn strip_field_ids(v: &mut Value) {
    if let Some(fs) = v.as_array_mut() {
        for f in fs {
            if let Some(o) = f.as_object_mut() {
                o.remove("id");
            }
        }
    }
}

/// sha256 of the canonical item JSON without id, created, modified/updated, tags, and without the parts that
/// are random per run or per import (passkeys, attachments, field and section ids).
fn item_hash(item: &Item) -> String {
    let mut v = serde_json::to_value(item).unwrap();
    let o = v.as_object_mut().unwrap();
    for k in [
        "id",
        "created",
        "modified",
        "updated",
        "tags",
        "passkeys",
        "attachments",
    ] {
        o.remove(k);
    }
    if let Some(f) = o.get_mut("fields") {
        strip_field_ids(f);
    }
    if let Some(secs) = o.get_mut("sections").and_then(|s| s.as_array_mut()) {
        for s in secs {
            let so = s.as_object_mut().unwrap();
            so.remove("id");
            if let Some(f) = so.get_mut("fields") {
                strip_field_ids(f);
            }
        }
    }
    sha(canon(&v).as_bytes())
}

/// Deterministic bytes: SHA-256 in counter mode.
fn det_bytes(seed: &str, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 32);
    let mut i = 0u64;
    while out.len() < len {
        let mut h = Sha256::new();
        h.update(seed.as_bytes());
        h.update(i.to_be_bytes());
        out.extend_from_slice(&h.finalize());
        i += 1;
    }
    out.truncate(len);
    out
}

fn passkey_for(n: usize) -> beebeeb_pass::model::Passkey {
    let rp = format!("pk{n}.example.com");
    let req = json!({
        "challenge": b64u(&det_bytes(&format!("ch{n}"), 32)),
        "rp": {"id": rp, "name": "Fixture"},
        "user": {"id": b64u(format!("user-{n}").as_bytes()), "name": format!("pk{n}@example.com")},
        "pubKeyCredParams": [{"type": "public-key", "alg": -7}],
    });
    passkey_provider::create(&req.to_string(), &format!("https://{rp}"), NOW, true, true)
        .expect("passkey create")
        .record
}

fn fill(it: &mut Item, tag: &str) {
    for f in it.fields.iter_mut() {
        f.value = format!("{tag}:{}", f.name);
    }
}

fn items() -> Vec<(Uuid, Item)> {
    let mut list: Vec<Item> = Vec::new();
    let custom = |it: &mut Item, i: usize| {
        it.fields.push(Field {
            id: String::new(),
            name: format!("Custom {i}"),
            kind: [
                FieldKind::Text,
                FieldKind::Hidden,
                FieldKind::Url,
                FieldKind::Email,
                FieldKind::Pin,
            ][i % 5],
            value: format!("custom-value-{i}"),
            requestable: i.is_multiple_of(3),
        });
        it.notes = format!("Notes for {}\nline two {i}", it.title);
        it.favorite = i.is_multiple_of(11);
    };
    // 200 logins: 001-040 with TOTP, 041-043 with a passkey, every 7th with custom fields and notes.
    for i in 1..=200usize {
        let title = format!("login-{i:03}");
        let mut it = Item::from_template(ItemType::Login, &title, NOW);
        fill(&mut it, &title);
        it.urls = vec![format!("https://site{i}.example/login")];
        if i <= 40 {
            it.totp = Some(format!(
                "otpauth://totp/{title}?secret=JBSWY3DPEHPK3PXP&issuer=Fixture&digits=6&period=30"
            ));
        }
        if (41..=43).contains(&i) {
            it.passkeys = vec![passkey_for(i - 40)];
        }
        if i % 7 == 0 {
            custom(&mut it, i);
        }
        list.push(it);
    }
    for (title, url) in [
        ("dup-a", "https://dup.example/a"),
        ("dup-b", "https://dup.example/b"),
    ] {
        let mut it = Item::from_template(ItemType::Login, title, NOW);
        it.fields[0].value = "dup@example.com".into();
        it.fields[1].value = "dup-password-1".into();
        it.urls = vec![url.into()];
        list.push(it);
    }
    // 8 of each of the other 12 types, then 2 more notes: 200 + 2 + 96 + 2 = 300.
    for t in ItemType::ALL.into_iter().filter(|t| *t != ItemType::Login) {
        for i in 1..=8usize {
            let title = format!("{}-{i:03}", t.name());
            let mut it = Item::from_template(t, &title, NOW);
            fill(&mut it, &title);
            if t == ItemType::Ssh {
                it.fields
                    .retain(|f| !matches!(f.kind, FieldKind::SshPrivate));
            }
            if matches!(t, ItemType::Passport | ItemType::DriverLicence) {
                it.expires = Some("2031-05".into());
            }
            if i % 2 == 0 {
                custom(&mut it, i);
            }
            list.push(it);
        }
    }
    for i in 1..=2usize {
        let mut it = Item::new(ItemType::Note, format!("note-extra-{i}"), NOW);
        it.notes = format!("extra note {i}");
        list.push(it);
    }
    list.into_iter()
        .enumerate()
        .map(|(n, mut it)| {
            it.created = NOW + n as i64;
            it.updated = it.created;
            // Stable ids for fields so the export is reproducible too (the importer makes fresh ones).
            for (k, f) in it.fields.iter_mut().enumerate() {
                f.id = format!("f-{n}-{k}");
            }
            (Uuid::from_u128(0xBEEB_0000 + n as u128 + 1), it)
        })
        .collect()
}

fn manifest(list: &[(Uuid, Item)], atts: &[(&str, Vec<u8>)]) -> Value {
    let mut m: BTreeMap<String, Value> = BTreeMap::new();
    for (_, it) in list {
        let prev = m.insert(
            it.title.clone(),
            json!({
                "sha256": item_hash(it),
                "has_totp": it.totp.is_some(),
                "passkeys": it.passkeys.len(),
                "attachments": it.attachments.len(), // none in the file: the probe attaches att-9m.bin to login-001
            }),
        );
        assert!(prev.is_none(), "duplicate title {}", it.title);
    }
    let files: BTreeMap<&str, Value> = atts
        .iter()
        .map(|(n, b)| (*n, json!({"sha256": sha(b), "size": b.len()})))
        .collect();
    json!({"version": 1, "items": m, "attachment_files": files})
}

#[test]
#[ignore]
fn write_offline_fixture() {
    let out = std::path::PathBuf::from(std::env::var("BB_OFFLINE_OUT").expect("BB_OFFLINE_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let atts = vec![
        ("att-1k.bin", det_bytes("att-1k", 1024)),
        ("att-300k.bin", det_bytes("att-300k", 300 * 1024)),
        ("att-9m.bin", det_bytes("att-9m", 9 * 1024 * 1024)),
    ];
    let list = items();
    assert_eq!(list.len(), 300);
    assert_eq!(list.iter().filter(|(_, i)| i.totp.is_some()).count(), 40);
    assert_eq!(list.iter().map(|(_, i)| i.passkeys.len()).sum::<usize>(), 3);
    for t in ItemType::ALL {
        assert!(
            list.iter().any(|(_, i)| i.item_type == t),
            "type {t:?} missing"
        );
    }
    let m1 = manifest(&list, &atts);
    let m2 = manifest(&items(), &atts); // a second build: same manifest although the passkeys are new
    assert_eq!(m1, m2, "manifest must be deterministic");

    let vault = Uuid::from_u128(0xBEEB_FFFF);
    let doc = document(&[(vault, "Offline fixture", "", &list)]).unwrap();
    let file = ArchiveWriter::new(FILE_PASSWORD, &doc)
        .unwrap()
        .finish()
        .unwrap();
    std::fs::write(out.join("offline-300.bbpass"), file).unwrap();
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_string_pretty(&m1).unwrap() + "\n",
    )
    .unwrap();
    for (n, b) in &atts {
        std::fs::write(out.join(n), b).unwrap();
    }
}
