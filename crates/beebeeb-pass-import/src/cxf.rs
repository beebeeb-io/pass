//! FIDO Credential Exchange Format (CXF) import: the JSON that iOS 26's ASCredentialExportManager hands over.
//!
//! Every CXF item becomes one Pass item. Its credentials decide the type: a credit card is a card, a wifi
//! network is a wifi item, an api key an api credential, basic-auth (or a bare totp) a login, a lone passkey
//! a passkey item, a lone note a note and lone custom fields a custom item. A passkey keeps its private key
//! (PKCS#8, re-sealed in the form the provider reads), rp id, user handle and credential id; CXF carries no
//! signature counter (an exporter must leave out passkeys with a non-zero one, and an importer starts at 0), and
//! Pass passkeys count from 0. A passkey's fido2Extensions are listed as skipped, not carried.
//!
//! Checked against CXF 1.0 PS (2025-08-14), section 3 and Appendix A; see tests/cxf_spec.rs. A generated-password
//! credential alone becomes a Password item. Credential types this importer does not know are
//! listed in [Preview::skipped] with their type, never dropped silently. Timestamps in CXF are unix seconds.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use beebeeb_core::webauthn_cred::CredentialKey;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, Passkey};
use serde_json::Value;

use crate::{add_field, add_url, Builder, Import, ImportError};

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
        "wifi" => 2,
        "api-key" => 3,
        "basic-auth" => 4,
        "generated-password" => 5,
        _ => 9,
    }
}

fn set_field(item: &mut Item, name: &str, value: &str) {
    if let Some(f) = item.fields.iter_mut().find(|f| f.name == name) {
        f.value = value.to_string();
    } else {
        add_field(item, name, FieldKind::Text, value);
    }
}

fn totp_uri(c: &Value, title: &str) -> Option<String> {
    // Base32 per CXF 3.3.16; the alphabet is upper case, so a lower-case export still reads.
    let secret: String = text(c, "secret")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase();
    if secret.is_empty() {
        return None;
    }
    let issuer = text(c, "issuer");
    let user = text(c, "username");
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
    let rp_id = text(c, "rpId");
    let cred = text(c, "credentialId");
    if rp_id.is_empty() || cred.is_empty() {
        return Err("passkey without rp id or credential id");
    }
    let der = unb64(text(c, "key")).ok_or("passkey without key material")?;
    let key = p256_key(&der).ok_or("passkey key is not an ES256 (P-256) private key")?;
    let user_name = if text(c, "username").is_empty() {
        text(c, "userDisplayName")
    } else {
        text(c, "username")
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

fn item(it: &Value, now_ms: i64, b: &mut Builder) {
    let creds = arr(it, "credentials");
    let mut title = text(it, "title").to_string();
    let label = |t: &str| t.to_string();
    // The primary kind: lowest rank among the known credentials.
    let primary = creds
        .iter()
        .map(|c| text(c, "type"))
        .min_by_key(|k| rank(k));
    let has = |k: &str| creds.iter().any(|c| text(c, "type") == k);
    let item_type = match primary {
        Some("credit-card") => ItemType::Card,
        Some("wifi") => ItemType::Wifi,
        Some("api-key") => ItemType::ApiCredential,
        Some("basic-auth") => ItemType::Login,
        Some("generated-password") => ItemType::Password,
        _ if has("totp") => ItemType::Login,
        _ if has("passkey") => ItemType::Passkey,
        _ if has("note") => ItemType::Note,
        _ if has("custom-fields") => ItemType::Custom,
        _ => {
            let kinds: Vec<&str> = creds.iter().map(|c| text(c, "type")).collect();
            let why = if kinds.is_empty() {
                "item without credentials".to_string()
            } else {
                format!("unsupported credential type: {}", kinds.join(", "))
            };
            b.skip(label(&title), why);
            return;
        }
    };
    let created = secs_ms(it, "creationAt").unwrap_or(now_ms);
    let mut out = Item::from_template(item_type, "", created);
    out.updated = secs_ms(it, "modifiedAt").unwrap_or(created);
    out.favorite = it.get("favorite").and_then(Value::as_bool).unwrap_or(false);
    out.tags = arr(it, "tags")
        .iter()
        .filter_map(|t| t.as_str().map(str::to_string))
        .collect();
    for u in arr(it.get("scope").unwrap_or(&Value::Null), "urls") {
        add_url(&mut out, u.as_str().unwrap_or(""));
    }
    let mut seen_primary = false;
    for c in creds {
        let kind = text(c, "type");
        match kind {
            "basic-auth" | "credit-card" | "wifi" | "api-key" | "generated-password" => {
                if rank(kind) != rank(primary.unwrap_or("")) || seen_primary {
                    b.skip(
                        label(&title),
                        format!("second {kind} credential in one item not imported"),
                    );
                    continue;
                }
                seen_primary = true;
                match kind {
                    "generated-password" => {
                        // A plain tstr, not an EditableField.
                        set_field(&mut out, "Password", &fv(c.get("password")));
                    }
                    "basic-auth" => {
                        set_field(&mut out, "Username", &fv(c.get("username")));
                        set_field(&mut out, "Password", &fv(c.get("password")));
                    }
                    "credit-card" => {
                        set_field(&mut out, "Cardholder", &fv(c.get("fullName")));
                        set_field(&mut out, "Number", &fv(c.get("number")));
                        set_field(&mut out, "Expiry", &fv(c.get("expiryDate")));
                        set_field(&mut out, "CVC", &fv(c.get("verificationNumber")));
                        set_field(&mut out, "PIN", &fv(c.get("pin")));
                        for (k, name) in [("cardType", "Card type"), ("validFrom", "Valid from")] {
                            add_field(&mut out, name, FieldKind::Text, &fv(c.get(k)));
                        }
                    }
                    "wifi" => {
                        set_field(&mut out, "SSID", &fv(c.get("ssid")));
                        set_field(&mut out, "Password", &fv(c.get("passphrase")));
                        set_field(&mut out, "Security", &fv(c.get("networkSecurityType")));
                        if fv(c.get("hidden")) == "true" {
                            add_field(&mut out, "Hidden network", FieldKind::Text, "true");
                        }
                    }
                    _ => {
                        set_field(&mut out, "Key ID", &fv(c.get("username")));
                        set_field(&mut out, "Secret", &fv(c.get("key")));
                        set_field(&mut out, "Endpoint", &fv(c.get("url")));
                        for (k, name) in [
                            ("keyType", "Key type"),
                            ("validFrom", "Valid from"),
                            ("expiryDate", "Expires"),
                        ] {
                            add_field(&mut out, name, FieldKind::Text, &fv(c.get(k)));
                        }
                    }
                }
            }
            "totp" => match totp_uri(c, &title) {
                Some(u) if out.totp.is_none() => out.totp = Some(u),
                Some(_) => b.skip(label(&title), "second totp credential not imported"),
                None => b.skip(label(&title), "totp without secret"),
            },
            "passkey" => match passkey(c, created) {
                Ok(p) => {
                    out.passkeys.push(p);
                    if let Some(ext) = c.get("fido2Extensions").and_then(Value::as_object) {
                        let names: Vec<&str> = ext.keys().map(String::as_str).collect();
                        if !names.is_empty() {
                            b.skip(
                                label(&title),
                                format!("passkey extensions not imported: {}", names.join(", ")),
                            );
                        }
                    }
                }
                Err(why) => b.skip(label(&title), why),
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
            other => b.skip(
                label(&title),
                format!(
                    "unsupported credential type: {}",
                    if other.is_empty() { "(none)" } else { other }
                ),
            ),
        }
    }
    if title.is_empty() {
        title = out
            .urls
            .first()
            .cloned()
            .or_else(|| out.passkeys.first().map(|p| p.rp_id.clone()))
            .unwrap_or_else(|| "Untitled".to_string());
    }
    if item_type == ItemType::Passkey && out.passkeys.is_empty() {
        return; // its passkey was refused and listed above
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
    for a in accounts {
        for it in arr(a, "items") {
            item(it, now_ms, &mut b);
        }
    }
    Ok(b.finish())
}
