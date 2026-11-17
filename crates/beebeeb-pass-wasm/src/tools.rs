//! Stateless exports: TOTP, password generator and import preview. No keys, no network.

use beebeeb_pass::generator::GeneratorOptions;
use beebeeb_pass::totp::Totp;
use beebeeb_pass_import::{Import, ImportError};
use wasm_bindgen::prelude::*;

use crate::session::{err, to_js};

/// `otpauth://` URI or bare base32 secret -> the 6-8 digit code at `unix_secs`.
#[wasm_bindgen(js_name = totpCode)]
pub fn totp_code(secret_or_uri: &str, unix_secs: f64) -> Result<String, JsError> {
    Ok(Totp::parse(secret_or_uri).map_err(err)?.code_at(unix_secs as u64))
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

fn options(length: u32, lower: bool, upper: bool, digits: bool, symbols: bool) -> GeneratorOptions {
    GeneratorOptions {
        length: length as usize,
        lowercase: lower,
        uppercase: upper,
        digits,
        symbols,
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
) -> Result<String, JsError> {
    options(length, lower, upper, digits, symbols).generate().map_err(err)
}

/// Nominal entropy in bits for the same options.
#[wasm_bindgen(js_name = passwordEntropy)]
pub fn password_entropy(
    length: u32,
    lower: bool,
    upper: bool,
    digits: bool,
    symbols: bool,
) -> Result<f64, JsError> {
    options(length, lower, upper, digits, symbols).entropy_bits().map_err(err)
}

/// Parse an export. `format`: `1pux` | `1password-csv` | `bitwarden-json` | `chrome-csv`.
pub(crate) fn parse_import(format: &str, data: &[u8], now_ms: i64) -> Result<Import, JsError> {
    let r: Result<Import, ImportError> = match format {
        "1pux" => beebeeb_pass_import::import_1pux(data, now_ms),
        "1password-csv" => beebeeb_pass_import::import_1password_csv(data, now_ms),
        "bitwarden-json" => beebeeb_pass_import::import_bitwarden_json(data, now_ms),
        "chrome-csv" => beebeeb_pass_import::import_chrome_csv(data, now_ms),
        other => return Err(err(format!("unknown import format: {other}"))),
    };
    r.map_err(err)
}

pub(crate) fn preview_json(import: &Import) -> serde_json::Value {
    let p = &import.preview;
    serde_json::json!({
        "total": p.total(),
        "counts": p.counts(),
        "skipped": p.skipped.iter()
            .map(|s| serde_json::json!({"label": s.label, "reason": s.reason}))
            .collect::<Vec<_>>(),
    })
}

/// What an import would add: `{total, counts: {login, note, card, identity}, skipped: [{label, reason}]}`.
/// Nothing is stored; call `PassSession.importCommit` to write it.
#[wasm_bindgen(js_name = importPreview)]
pub fn import_preview(format: &str, data: &[u8]) -> Result<JsValue, JsError> {
    to_js(&preview_json(&parse_import(format, data, js_sys::Date::now() as i64)?))
}
