//! Stateless exports: TOTP, password generator and import preview. No keys, no network.

use beebeeb_pass::generator::{self, GeneratorOptions, PassphraseOptions};
use beebeeb_pass::totp::Totp;
use beebeeb_pass_import::{Format, Import, SOURCES};
use wasm_bindgen::prelude::*;

use crate::session::{err, to_js};

/// `otpauth://` URI or bare base32 secret -> the 6-8 digit code at `unix_secs`.
#[wasm_bindgen(js_name = totpCode)]
pub fn totp_code(secret_or_uri: &str, unix_secs: f64) -> Result<String, JsError> {
    Ok(Totp::parse(secret_or_uri)
        .map_err(err)?
        .code_at(unix_secs as u64))
}

/// `{code, remaining, period, digits, issuer, account}` for the ring and the code display.
#[wasm_bindgen(js_name = totpState)]
pub fn totp_state(secret_or_uri: &str, unix_secs: f64) -> Result<JsValue, JsError> {
    let t = Totp::parse(secret_or_uri).map_err(err)?;
    let now = unix_secs as u64;
    to_js(&serde_json::json!({
        "code": t.code_at(now), "remaining": t.remaining(now), "period": t.period,
        "digits": t.digits, "issuer": t.issuer, "account": t.account,
    }))
}

fn options(
    length: u32,
    lower: bool,
    upper: bool,
    digits: bool,
    symbols: bool,
    avoid_ambiguous: bool,
) -> GeneratorOptions {
    GeneratorOptions {
        length: length as usize,
        lowercase: lower,
        uppercase: upper,
        digits,
        symbols,
        avoid_ambiguous,
    }
}

/// Random password (8-40 chars, at least one of each enabled class).
#[wasm_bindgen(js_name = generatePassword)]
pub fn generate_password(
    length: u32,
    lower: bool,
    upper: bool,
    digits: bool,
    symbols: bool,
    avoid_ambiguous: bool,
) -> Result<String, JsError> {
    options(length, lower, upper, digits, symbols, avoid_ambiguous)
        .generate()
        .map_err(err)
}

/// Nominal entropy in bits for the same options.
#[wasm_bindgen(js_name = passwordEntropy)]
pub fn password_entropy(
    length: u32,
    lower: bool,
    upper: bool,
    digits: bool,
    symbols: bool,
    avoid_ambiguous: bool,
) -> Result<f64, JsError> {
    options(length, lower, upper, digits, symbols, avoid_ambiguous)
        .entropy_bits()
        .map_err(err)
}

/// Passphrase of 3-12 EFF words, joined by `separator`, optionally capitalised and ending in a digit.
#[wasm_bindgen(js_name = generatePassphrase)]
pub fn generate_passphrase(
    words: u32,
    separator: &str,
    capitalize: bool,
    number: bool,
) -> Result<String, JsError> {
    PassphraseOptions {
        words: words as usize,
        separator: separator.to_string(),
        capitalize,
        number,
    }
    .generate()
    .map_err(err)
}

/// Entropy in bits for the same passphrase options.
#[wasm_bindgen(js_name = passphraseEntropy)]
pub fn passphrase_entropy(words: u32, number: bool) -> Result<f64, JsError> {
    PassphraseOptions {
        words: words as usize,
        number,
        ..Default::default()
    }
    .entropy_bits()
    .map_err(err)
}

/// PIN of 4-12 decimal digits.
#[wasm_bindgen(js_name = generatePin)]
pub fn generate_pin(len: u32) -> Result<String, JsError> {
    generator::generate_pin(len as usize).map_err(err)
}

/// Entropy in bits of a PIN of `len` digits.
#[wasm_bindgen(js_name = pinEntropy)]
pub fn pin_entropy(len: u32) -> Result<f64, JsError> {
    generator::pin_entropy_bits(len as usize).map_err(err)
}

/// New ed25519 keypair: `{private, public, fingerprint}` (OpenSSH formats, SHA256 fingerprint).
#[wasm_bindgen(js_name = sshKeygen)]
pub fn ssh_keygen(comment: &str) -> Result<JsValue, JsError> {
    to_js(&beebeeb_pass::ssh::ssh_keygen(comment).map_err(err)?)
}

/// Describe a pasted key: `{algorithm, fingerprint, public}`. `public` may be blank when `private` is an
/// unencrypted OpenSSH private key (the public key is derived). Throws on anything invalid.
#[wasm_bindgen(js_name = sshInspect)]
pub fn ssh_inspect(public: &str, private: &str) -> Result<JsValue, JsError> {
    to_js(&beebeeb_pass::ssh::ssh_inspect(public, private).map_err(err)?)
}

/// Parse an export through the registry. `format` is a `Format::id()` (see `importFormats`). `password`
/// opens the encrypted containers (`needsPassword`); it is passed on as typed.
pub(crate) fn parse_import(
    format: &str,
    data: &[u8],
    now_ms: i64,
    password: Option<&str>,
) -> Result<Import, JsError> {
    let f =
        Format::from_id(format).ok_or_else(|| err(format!("unknown import format: {format}")))?;
    beebeeb_pass_import::import(f, data, now_ms, password).map_err(err)
}

/// `[{id, label, extensions, needsPassword}]` for the import source picker.
#[wasm_bindgen(js_name = importFormats)]
pub fn import_formats() -> Result<JsValue, JsError> {
    to_js(
        &Format::ALL
            .iter()
            .map(|f| {
                serde_json::json!({
                    "id": f.id(), "label": f.label(), "extensions": f.extensions(),
                    "needsPassword": f.needs_password(),
                })
            })
            .collect::<Vec<_>>(),
    )
}

/// `[{id, name, formats, steps, computer, plainFile}]`: where an export file comes from, one list for all apps.
#[wasm_bindgen(js_name = importSources)]
pub fn import_sources() -> Result<JsValue, JsError> {
    to_js(
        &SOURCES
            .iter()
            .map(|s| {
                serde_json::json!({
                    "id": s.id, "name": s.name, "formats": s.format_ids(),
                    "steps": s.steps, "computer": s.computer, "plainFile": s.plain_file,
                })
            })
            .collect::<Vec<_>>(),
    )
}

/// Format id guessed from the file name and its first bytes, or `undefined`.
#[wasm_bindgen(js_name = guessImportFormat)]
pub fn guess_import_format(file_name: &str, first_bytes: &[u8]) -> Option<String> {
    beebeeb_pass_import::guess(file_name, first_bytes).map(|f| f.id().to_string())
}

pub(crate) fn preview_json(import: &Import) -> serde_json::Value {
    let p = &import.preview;
    serde_json::json!({
        "total": p.total(),
        "counts": p.counts(),
        "skipped": p.skipped.iter()
            .map(|s| serde_json::json!({"label": s.label, "reason": s.reason, "kept": s.kept}))
            .collect::<Vec<_>>(),
    })
}

/// What an import would add: `{total, counts: {login, note, card, identity}, skipped: [{label, reason, kept}]}`.
/// `kept`: the item itself does come in, only a part of it stays out.
/// Nothing is stored; call `PassSession.importCommit` to write it. `password` (optional) is the file
/// password of a format with `needsPassword`.
#[wasm_bindgen(js_name = importPreview)]
pub fn import_preview(
    format: &str,
    data: &[u8],
    password: Option<String>,
) -> Result<JsValue, JsError> {
    to_js(&preview_json(&parse_import(
        format,
        data,
        js_sys::Date::now() as i64,
        password.as_deref(),
    )?))
}
