//! FIDO Credential Exchange Format (CXF) import: the JSON that iOS 26's ASCredentialExportManager hands over.
//!
//! Every CXF item becomes one Pass item. Its credentials decide the type: a credit card is a card, a wifi
//! network is a wifi item, an api key an api credential, basic-auth (or a bare totp) a login, a lone passkey
//! a passkey item, a lone note a note and lone custom fields a custom item. A passkey keeps its private key
//! (PKCS#8, re-sealed in the form the provider reads), rp id, user handle and credential id; CXF carries no
//! signature counter (an exporter must leave out passkeys with a non-zero one, and an importer starts at 0), and
//! Pass passkeys count from 0. A passkey's fido2Extensions are listed as skipped, not carried.
//!
//! Every CXF credential type is mapped, none is skipped for being a type: card, passport, drivers-license,
//! ssh-key, wifi, api-key, basic-auth, generated-password and identity (person-name, address, identity-document
//! merge into one Identity item) are the item's main fields; a credential that cannot be the main one (a second
//! basic-auth, a passport inside a login) becomes a labelled section of the item; a second totp becomes an extra
//! `TOTP 2` field; file and item-reference become labelled fields; an unknown type becomes a section of its
//! scalar members. Collections (nested too) become tags: `Work` and `Work/Clients` for an item in the
//! sub-collection Clients of Work (Proton vaults arrive as top-level collections, the Pass import of Proton's own
//! export does the same with the vault name). Only data CXF keeps outside the json is reported as skipped.
//!
//! Checked against CXF 1.0 PS (2025-08-14), section 3 and Appendix A; see tests/cxf_spec.rs. A generated-password
//! credential alone becomes a Password item. Credential types this importer does not know are
//! listed in [Preview::skipped] with their type, never dropped silently. Timestamps in CXF are unix seconds.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use beebeeb_core::webauthn_cred::CredentialKey;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, Passkey, Section};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

use crate::{Builder, Import, ImportError, add_field, add_url};

fn bad(m: impl Into<String>) -> ImportError {
    ImportError::Format("cxf", m.into())
}

/// A string, or the value of an EditableField ({"fieldType","value"}); numbers and booleans as text.
fn fv(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(o)) => fv(o.get("value")),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// The fieldType of an EditableField ("" for a plain string).
fn ft(v: Option<&Value>) -> &str {
    v.and_then(|v| v.get("fieldType"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn arr<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn secs_ms(v: &Value, k: &str) -> Option<i64> {
    v.get(k)
        .and_then(Value::as_i64)
        .filter(|s| *s > 0)
        .map(|s| s.saturating_mul(1000))
}

/// base64url (padded or not, or standard) to bytes.
fn unb64(s: &str) -> Option<Vec<u8>> {
    let t = s
        .trim()
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_");
    URL_SAFE_NO_PAD.decode(t).ok()
}

/// Same bytes, in the base64url form the provider uses for credential ids and user handles.
fn norm_b64u(s: &str) -> String {
    unb64(s).map_or_else(|| s.to_string(), |b| URL_SAFE_NO_PAD.encode(b))
}

fn pct(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn field_kind(ftype: &str) -> FieldKind {
    match ftype {
        "concealed-string" => FieldKind::Hidden,
        "email" => FieldKind::Email,
        "date" => FieldKind::Date,
        "year-month" => FieldKind::Month,
        _ => FieldKind::Text,
    }
}

/// Primary kind of an item, by priority (the first credential of the highest-ranked kind decides).
fn rank(kind: &str) -> u8 {
    match kind {
        "credit-card" => 1,
        "passport" => 2,
        "drivers-license" => 3,
        "ssh-key" => 4,
        "wifi" => 5,
        "api-key" => 6,
        "basic-auth" => 7,
        "generated-password" => 8,
        "identity-document" | "person-name" | "address" => 9,
        _ => 99,
    }
}

fn label_of(kind: &str) -> String {
    match kind {
        "credit-card" => "Credit card",
        "passport" => "Passport",
        "drivers-license" => "Driver licence",
        "ssh-key" => "SSH key",
        "wifi" => "Wi-Fi",
        "api-key" => "API key",
        "basic-auth" => "Login",
        "generated-password" => "Generated password",
        "identity-document" => "Identity document",
        "person-name" => "Person name",
        "address" => "Address",
        other => other,
    }
    .to_string()
}

/// First present key (CXF name first, the Swift name second).
fn any<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|k| v.get(*k))
}

fn secs_any(v: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter().find_map(|k| secs_ms(v, k))
}

fn base32(b: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let (mut out, mut buf, mut bits) = (String::new(), 0u32, 0u32);
    for &x in b {
        buf = (buf << 8) | u32::from(x);
        bits += 8;
        while bits >= 5 {
            out.push(A[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
        buf &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(A[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// CXF wants Base32 text; the system's typed export carries raw bytes (base64url once encoded). Text that is
/// plainly Base32 (one case, A-Z and 2-7) stays; anything else is read as base64url and re-encoded.
fn secret_b32(raw: &str) -> String {
    let t: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '=')
        .collect();
    let b32 = |c: char, up: bool| {
        (if up {
            c.is_ascii_uppercase()
        } else {
            c.is_ascii_lowercase()
        }) || ('2'..='7').contains(&c)
    };
    if t.chars().all(|c| b32(c, true)) || t.chars().all(|c| b32(c, false)) {
        return t.to_ascii_uppercase();
    }
    match unb64(&t) {
        Some(b) if !b.is_empty() => base32(&b),
        _ => t.to_ascii_uppercase(),
    }
}

fn totp_uri(c: &Value, title: &str) -> Option<String> {
    // Base32 per CXF 3.3.16; the alphabet is upper case, so a lower-case export still reads.
    let secret = secret_b32(text(c, "secret"));
    if secret.is_empty() {
        return None;
    }
    let issuer = text(c, "issuer");
    let user = any(c, &["username", "userName"])
        .and_then(Value::as_str)
        .unwrap_or("");
    let label = match (issuer.is_empty(), user.is_empty()) {
        (false, false) => format!("{}:{}", pct(issuer), pct(user)),
        (false, true) => pct(issuer),
        (true, false) => pct(user),
        (true, true) => pct(title),
    };
    let alg = match text(c, "algorithm").to_ascii_lowercase().as_str() {
        "sha256" => "SHA256",
        "sha512" => "SHA512",
        _ => "SHA1",
    };
    let digits = c.get("digits").and_then(Value::as_u64).unwrap_or(6);
    let period = c.get("period").and_then(Value::as_u64).unwrap_or(30);
    let mut uri = format!(
        "otpauth://totp/{label}?secret={secret}&algorithm={alg}&digits={digits}&period={period}"
    );
    if !issuer.is_empty() {
        uri.push_str(&format!("&issuer={}", pct(issuer)));
    }
    Some(uri)
}

/// P-256 key from PKCS#8 DER. Core reads the 67-byte form; other exporters also write the ECPrivateKey with its
/// public key (138 bytes), so for a longer DER that names P-256 the 32-byte scalar is taken from the
/// ECPrivateKey (`02 01 01 04 20 <scalar>`) and the key rebuilt from it.
fn p256_key(der: &[u8]) -> Option<CredentialKey> {
    if let Ok(k) = CredentialKey::from_pkcs8_der(der) {
        return Some(k);
    }
    const P256_OID: [u8; 10] = [0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07];
    const HEAD: [u8; 5] = [0x02, 0x01, 0x01, 0x04, 0x20];
    if !der.starts_with(&[0x30]) || !der.windows(P256_OID.len()).any(|w| w == P256_OID) {
        return None;
    }
    let at = der.windows(HEAD.len()).position(|w| w == HEAD)? + HEAD.len();
    let scalar: [u8; 32] = der.get(at..at + 32)?.try_into().ok()?;
    CredentialKey::from_secret_bytes(&scalar).ok()
}

fn passkey(c: &Value, now_ms: i64) -> Result<Passkey, &'static str> {
    let rp_id = any(c, &["rpId", "relyingPartyIdentifier"])
        .and_then(Value::as_str)
        .unwrap_or("");
    let cred = any(c, &["credentialId", "credentialID"])
        .and_then(Value::as_str)
        .unwrap_or("");
    if rp_id.is_empty() || cred.is_empty() {
        return Err("passkey without rp id or credential id");
    }
    let der = unb64(text(c, "key")).ok_or("passkey without key material")?;
    let key = p256_key(&der).ok_or("passkey key is not an ES256 (P-256) private key")?;
    let uname = any(c, &["username", "userName"])
        .and_then(Value::as_str)
        .unwrap_or("");
    let user_name = if uname.is_empty() {
        text(c, "userDisplayName")
    } else {
        uname
    };
    Ok(Passkey {
        id: uuid::Uuid::new_v4().to_string(),
        rp_id: rp_id.to_string(),
        user_name: user_name.to_string(),
        user_handle: norm_b64u(text(c, "userHandle")),
        credential_id: norm_b64u(cred),
        key: key.to_pkcs8_base64().as_str().to_owned(),
        alg: -7,
        created: now_ms,
    })
}

type Pairs = Vec<(&'static str, FieldKind, String)>;

fn ef(c: &Value, key: &str) -> String {
    fv(c.get(key))
}

fn join(parts: &[String], sep: &str) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(sep)
}

/// PKCS#8 DER (base64url) as a PEM block, for an ssh-key's private key.
fn pem(b64u: &str) -> String {
    let Some(der) = unb64(b64u) else {
        return b64u.to_string();
    };
    let body = base64::engine::general_purpose::STANDARD.encode(der);
    let lines: Vec<&str> = body
        .as_bytes()
        .chunks(64)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect();
    format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----",
        lines.join("\n")
    )
}

/// The members of one credential as (field name, kind, value); empty values are left out. Names that exist in a
/// Pass item template (Login, Card, Passport, ...) fill that field when the credential is the item's main one.
fn pairs(kind: &str, c: &Value) -> Pairs {
    use FieldKind::*;
    let e = |k: &str| ef(c, k);
    let mut p: Pairs = match kind {
        "basic-auth" => vec![
            ("Username", Text, fv(any(c, &["username", "userName"]))),
            ("Password", Hidden, e("password")),
        ],
        "generated-password" => vec![("Password", Hidden, fv(c.get("password")))],
        "credit-card" => vec![
            ("Cardholder", Text, e("fullName")),
            ("Number", Hidden, e("number")),
            ("Expiry", Text, e("expiryDate")),
            ("CVC", Hidden, e("verificationNumber")),
            ("PIN", Hidden, e("pin")),
            ("Card type", Text, e("cardType")),
            ("Valid from", Text, e("validFrom")),
        ],
        "wifi" => vec![
            ("SSID", Text, e("ssid")),
            ("Password", Hidden, e("passphrase")),
            ("Security", Text, e("networkSecurityType")),
            (
                "Hidden network",
                Text,
                if e("hidden") == "true" {
                    "true".into()
                } else {
                    String::new()
                },
            ),
        ],
        "api-key" => vec![
            ("Key ID", Text, fv(any(c, &["username", "userName"]))),
            ("Secret", Hidden, e("key")),
            ("Endpoint", Url, e("url")),
            ("Key type", Text, e("keyType")),
            ("Valid from", Text, e("validFrom")),
            ("Expires", Text, e("expiryDate")),
        ],
        "passport" => vec![
            ("Full name", Text, e("fullName")),
            ("Number", Hidden, e("passportNumber")),
            ("Country", Text, e("issuingCountry")),
            ("Issued", Date, e("issueDate")),
            ("Expires", Date, e("expiryDate")),
            ("Passport type", Text, e("passportType")),
            (
                "National ID number",
                Hidden,
                e("nationalIdentificationNumber"),
            ),
            ("Nationality", Text, e("nationality")),
            ("Birth date", Date, e("birthDate")),
            ("Birth place", Text, e("birthPlace")),
            ("Sex", Text, e("sex")),
            ("Issuing authority", Text, e("issuingAuthority")),
        ],
        "drivers-license" => vec![
            ("Full name", Text, e("fullName")),
            ("Number", Hidden, e("licenseNumber")),
            ("Country", Text, e("country")),
            ("Issued", Date, e("issueDate")),
            ("Expires", Date, e("expiryDate")),
            ("Birth date", Date, e("birthDate")),
            ("Region", Text, e("territory")),
            ("Licence class", Text, e("licenseClass")),
            ("Issuing authority", Text, e("issuingAuthority")),
        ],
        "identity-document" => vec![
            ("Full name", Text, e("fullName")),
            ("Document number", Hidden, e("documentNumber")),
            ("ID number", Hidden, e("identificationNumber")),
            ("Issuing country", Text, e("issuingCountry")),
            ("Nationality", Text, e("nationality")),
            ("Birth date", Date, e("birthDate")),
            ("Birth place", Text, e("birthPlace")),
            ("Sex", Text, e("sex")),
            ("Issued", Date, e("issueDate")),
            ("Expires", Date, e("expiryDate")),
            ("Issuing authority", Text, e("issuingAuthority")),
        ],
        "person-name" => {
            let part = |k: &str| e(k);
            let full = join(
                &[
                    part("title"),
                    part("given"),
                    part("given2"),
                    part("surnamePrefix"),
                    part("surname"),
                    part("surname2"),
                    part("generation"),
                    part("credentials"),
                ],
                " ",
            );
            vec![
                ("Full name", Text, full),
                ("Title", Text, part("title")),
                ("Given name", Text, part("given")),
                ("Informal name", Text, part("givenInformal")),
                ("Middle name", Text, part("given2")),
                ("Surname prefix", Text, part("surnamePrefix")),
                ("Surname", Text, part("surname")),
                ("Second surname", Text, part("surname2")),
                ("Credentials", Text, part("credentials")),
                ("Generation", Text, part("generation")),
            ]
        }
        "address" => {
            let city = join(&[e("postalCode"), e("city")], " ");
            vec![
                (
                    "Address",
                    Multiline,
                    join(
                        &[e("streetAddress"), city, e("territory"), e("country")],
                        "\n",
                    ),
                ),
                ("Phone", Phone, e("telephone")),
            ]
        }
        "ssh-key" => vec![
            ("Key type", Text, e("keyType")),
            ("Private key", SshPrivate, pem(&e("privateKey"))),
            ("Comment", Text, e("keyComment")),
            ("Created", Text, e("creationDate")),
            ("Expires", Text, e("expiryDate")),
            ("Key source", Text, e("keyGenerationSource")),
        ],
        _ => vec![],
    };
    p.retain(|(_, _, v)| !v.is_empty());
    p
}

/// A field in the item's main fields: fills the template field of that name when it is empty, else is added
/// (with the credential's label when the name is already taken by a different value).
fn put(out: &mut Item, name: &str, kind: FieldKind, value: String, label: &str) {
    match out.fields.iter_mut().find(|f| f.name == name) {
        Some(f) if f.value.is_empty() => f.value = value,
        Some(f) if f.value == value => {}
        Some(_) => out
            .fields
            .push(Field::new(format!("{name} ({label})"), kind, value)),
        None => out.fields.push(Field::new(name, kind, value)),
    }
}

/// Collections as tags: item id -> tag list, and the collection paths that hold items.
#[derive(Default)]
struct Collections {
    tags: HashMap<String, Vec<String>>,
    /// Path and the number of items directly in it.
    paths: Vec<(String, usize)>,
}

fn collections(account: &Value) -> Collections {
    let all = arr(account, "collections");
    // Index every collection (inline children too) by id, to resolve references to a child collection.
    fn index<'a>(c: &'a Value, m: &mut HashMap<String, &'a Value>, depth: u8) {
        if depth > 16 {
            return;
        }
        if let Some(id) = c.get("id").and_then(Value::as_str) {
            m.insert(id.to_string(), c);
        }
        for k in children(c) {
            if k.get("title").is_some() {
                index(k, m, depth + 1);
            }
        }
    }
    fn children(c: &Value) -> &[Value] {
        let a = arr(c, "subCollections");
        if a.is_empty() {
            arr(c, "subcollections")
        } else {
            a
        }
    }
    let mut by_id = HashMap::new();
    for c in all {
        index(c, &mut by_id, 0);
    }
    let mut child_ids = HashSet::new();
    for c in by_id.values() {
        for k in children(c) {
            let id = k
                .get("id")
                .or_else(|| k.get("collection"))
                .and_then(Value::as_str);
            child_ids.extend(id.map(str::to_string));
        }
    }
    let mut out = Collections::default();
    fn walk(
        c: &Value,
        path: &mut Vec<String>,
        by_id: &HashMap<String, &Value>,
        out: &mut Collections,
        seen: &mut HashSet<String>,
    ) {
        if path.len() >= 16 {
            return;
        }
        let t = text(c, "title").trim().replace('/', "-");
        path.push(if t.is_empty() {
            "Collection".to_string()
        } else {
            t
        });
        let full = path.join("/");
        let mut held = 0usize;
        for l in arr(c, "items") {
            let id = any(l, &["item", "itemId"])
                .and_then(Value::as_str)
                .or(l.as_str());
            let Some(id) = id else { continue };
            held += 1;
            let tags = out.tags.entry(id.to_string()).or_default();
            for n in 1..=path.len() {
                let tag = path[..n].join("/");
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
            }
        }
        if held > 0 {
            out.paths.push((full, held));
        }
        for k in {
            let a = arr(c, "subCollections");
            if a.is_empty() {
                arr(c, "subcollections")
            } else {
                a
            }
        } {
            let target = if k.get("title").is_some() {
                Some(k)
            } else {
                k.get("id")
                    .or_else(|| k.get("collection"))
                    .and_then(Value::as_str)
                    .and_then(|id| by_id.get(id).copied())
            };
            if let Some(t) = target {
                let key = format!("{}>{}", path.join("/"), text(t, "id"));
                if seen.insert(key) {
                    walk(t, path, by_id, out, seen);
                }
            }
        }
        path.pop();
    }
    let mut seen = HashSet::new();
    for c in all {
        let id = text(c, "id");
        if !child_ids.contains(id) || id.is_empty() {
            walk(c, &mut Vec::new(), &by_id, &mut out, &mut seen);
        }
    }
    out
}

fn item(
    it: &Value,
    now_ms: i64,
    cols: &Collections,
    titles: &HashMap<String, String>,
    ns: &str,
    b: &mut Builder,
) {
    let creds = arr(it, "credentials");
    let mut title = text(it, "title").to_string();
    let label = |t: &str| t.to_string();
    // The primary kind: lowest rank among the known credentials.
    let primary = creds
        .iter()
        .map(|c| text(c, "type"))
        .min_by_key(|k| rank(k))
        .filter(|k| rank(k) < 99);
    let has = |k: &str| creds.iter().any(|c| text(c, "type") == k);
    let item_type = match primary {
        Some("credit-card") => ItemType::Card,
        Some("passport") => ItemType::Passport,
        Some("drivers-license") => ItemType::DriverLicence,
        Some("ssh-key") => ItemType::Ssh,
        Some("wifi") => ItemType::Wifi,
        Some("api-key") => ItemType::ApiCredential,
        Some("basic-auth") => ItemType::Login,
        Some("generated-password") => ItemType::Password,
        Some(_) => ItemType::Identity,
        None if has("totp") => ItemType::Login,
        None if has("passkey") => ItemType::Passkey,
        None if has("note") => ItemType::Note,
        None if has("custom-fields") => ItemType::Custom,
        None if creds.is_empty() => {
            b.skip(label(&title), "item without credentials");
            return;
        }
        // file, item-reference or a type this importer does not know: kept as labelled fields of a note.
        None => ItemType::Note,
    };
    let created = secs_any(it, &["creationAt", "created"]).unwrap_or(now_ms);
    let mut out = Item::from_template(item_type, "", created);
    out.updated = secs_any(it, &["modifiedAt", "lastModified"]).unwrap_or(created);
    let src = text(it, "id");
    if !src.is_empty() {
        out.extra.insert(
            crate::SOURCE_ID.to_string(),
            Value::String(format!("cxf:{ns}:{src}")),
        );
    }
    out.favorite = it.get("favorite").and_then(Value::as_bool).unwrap_or(false);
    out.tags = arr(it, "tags")
        .iter()
        .filter_map(|t| t.as_str().map(str::to_string))
        .collect();
    if let Some(ts) = it
        .get("id")
        .and_then(Value::as_str)
        .and_then(|id| cols.tags.get(id))
    {
        for t in ts {
            if !out.tags.contains(t) {
                out.tags.push(t.clone());
            }
        }
    }
    let subtitle = text(it, "subtitle");
    if !subtitle.is_empty() {
        out.fields
            .push(Field::new("Subtitle", FieldKind::Text, subtitle));
    }
    for u in arr(it.get("scope").unwrap_or(&Value::Null), "urls") {
        add_url(&mut out, u.as_str().unwrap_or(""));
    }
    for a in arr(it.get("scope").unwrap_or(&Value::Null), "androidApps") {
        let id = any(a, &["bundleId", "bundleID"])
            .and_then(Value::as_str)
            .unwrap_or("");
        add_field(&mut out, "Android app", FieldKind::Text, id);
    }
    // Identity credentials all fill the main fields (once per kind); other primary kinds, one credential.
    let main_rank = primary.map_or(99, rank);
    let mut used: HashSet<&str> = HashSet::new();
    let mut totps = 0;
    let mut section_names: HashMap<String, usize> = HashMap::new();
    let lines = b.lines();
    for c in creds {
        let kind = text(c, "type");
        match kind {
            "basic-auth" | "credit-card" | "wifi" | "api-key" | "generated-password"
            | "passport" | "drivers-license" | "ssh-key" | "identity-document" | "person-name"
            | "address" => {
                let lab = label_of(kind);
                let main = rank(kind) == main_rank
                    && (main_rank == 9 || used.is_empty())
                    && used.insert(kind);
                if main {
                    for (n, k, v) in pairs(kind, c) {
                        put(&mut out, n, k, v, &lab);
                    }
                } else {
                    let ps = pairs(kind, c);
                    if ps.is_empty() {
                        continue;
                    }
                    let n = section_names.entry(lab.clone()).or_insert(0);
                    *n += 1;
                    let name = if *n == 1 { lab } else { format!("{lab} {n}") };
                    out.sections.push(Section {
                        id: uuid::Uuid::new_v4().to_string(),
                        name,
                        fields: ps
                            .into_iter()
                            .map(|(n, k, v)| Field::new(n, k, v))
                            .collect(),
                    });
                }
            }
            "totp" => match totp_uri(c, &title) {
                Some(u) if out.totp.is_none() => out.totp = Some(u),
                Some(u) => {
                    totps += 1;
                    let issuer = text(c, "issuer");
                    let name = if issuer.is_empty() {
                        format!("TOTP {}", totps + 1)
                    } else {
                        format!("TOTP {} ({issuer})", totps + 1)
                    };
                    out.fields.push(Field::new(name, FieldKind::Otp, u));
                }
                None => b.part(label(&title), "totp without secret"),
            },
            "passkey" => match passkey(c, created) {
                Ok(p) => {
                    out.passkeys.push(p);
                    if let Some(ext) = c.get("fido2Extensions").and_then(Value::as_object) {
                        let names: Vec<&str> = ext.keys().map(String::as_str).collect();
                        if !names.is_empty() {
                            b.part(
                                label(&title),
                                format!("passkey extensions not imported: {}", names.join(", ")),
                            );
                        }
                    }
                }
                Err(why) => b.part(label(&title), why),
            },
            "note" => {
                let n = fv(c.get("content"));
                if !n.is_empty() {
                    if !out.notes.is_empty() {
                        out.notes.push_str("\n\n");
                    }
                    out.notes.push_str(&n);
                }
            }
            "custom-fields" => {
                for f in arr(c, "fields") {
                    let v = fv(Some(f));
                    if v.is_empty() {
                        continue;
                    }
                    let name = text(f, "label");
                    out.fields.push(Field::new(
                        if name.is_empty() { "Field" } else { name },
                        field_kind(ft(Some(f))),
                        v,
                    ));
                }
            }
            "file" => {
                let name = text(c, "name");
                let size = c.get("decryptedSize").and_then(Value::as_u64);
                let v = match size {
                    Some(n) => format!("{name} ({n} bytes)"),
                    None => name.to_string(),
                };
                out.fields
                    .push(Field::new("Attached file", FieldKind::Text, v));
                // A CXF file's bytes travel next to the json, not in it.
                b.part(
                    label(&title),
                    "attached file contents are not part of this export",
                );
            }
            "item-reference" => {
                let id = c
                    .pointer("/reference/item")
                    .or_else(|| c.get("reference").and_then(|r| r.get("itemId")))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let v = titles.get(id).map_or(id, String::as_str);
                add_field(&mut out, "Linked item", FieldKind::Text, v);
            }
            other => {
                // A type this importer does not know: its scalar members, as a labelled section.
                let fields: Vec<Field> = c
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(k, _)| k.as_str() != "type")
                    .map(|(k, v)| Field::new(k.as_str(), FieldKind::Text, fv(Some(v))))
                    .filter(|f| !f.value.is_empty())
                    .collect();
                out.sections.push(Section {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: if other.is_empty() {
                        "Other".into()
                    } else {
                        other.to_string()
                    },
                    fields,
                });
            }
        }
    }
    if title.is_empty() {
        title = out
            .urls
            .first()
            .cloned()
            .or_else(|| out.passkeys.first().map(|p| p.rp_id.clone()))
            .or_else(|| {
                out.fields
                    .iter()
                    .find(|f| f.name == "Full name" && !f.value.is_empty())
                    .map(|f| f.value.clone())
            })
            .unwrap_or_else(|| "Untitled".to_string());
    }
    if item_type == ItemType::Passkey && out.passkeys.is_empty() {
        // Its passkey was refused and listed above: the item stays out.
        b.left_out(lines);
        return;
    }
    out.title = title;
    // Template fields nobody filled stay (the editor shows them); an item of only passkeys has none.
    if matches!(
        item_type,
        ItemType::Passkey | ItemType::Note | ItemType::Custom
    ) {
        out.fields.retain(|f| !f.value.is_empty());
    }
    b.push(out);
}

pub(crate) fn import(bytes: &[u8], now_ms: i64) -> Result<Import, ImportError> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| bad(e.to_string()))?;
    let major = v.pointer("/version/major").and_then(Value::as_u64);
    if major.is_some_and(|m| m != 1) {
        return Err(bad(format!(
            "version {} is not supported",
            major.unwrap_or(0)
        )));
    }
    let accounts = v
        .get("accounts")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("no accounts"))?;
    let mut b = Builder::default();
    // The sending app namespaces its item ids, so two exporters that reuse an id never collide.
    let ns = v
        .get("exporterDisplayName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    for a in accounts {
        let cols = collections(a);
        let titles: HashMap<String, String> = arr(a, "items")
            .iter()
            .map(|i| (text(i, "id").to_string(), text(i, "title").to_string()))
            .filter(|(id, t)| !id.is_empty() && !t.is_empty())
            .collect();
        for it in arr(a, "items") {
            item(it, now_ms, &cols, &titles, &ns, &mut b);
        }
        b.collections(cols.paths);
    }
    Ok(b.finish())
}
