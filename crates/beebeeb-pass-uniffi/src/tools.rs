//! Stateless exports: TOTP, password generator and import preview. No keys, no network.

use beebeeb_pass::generator::GeneratorOptions;
use beebeeb_pass::totp::Totp;
use beebeeb_pass_import::{Import, ImportError};

use crate::{PassFfiError, now_ms};

#[derive(uniffi::Record)]
pub struct TotpState {
    pub code: String,
    pub remaining: u64,
    pub period: u64,
    pub digits: u32,
    pub issuer: Option<String>,
    pub account: Option<String>,
}

#[derive(uniffi::Record)]
pub struct GeneratorSpec {
    pub length: u32,
    pub lowercase: bool,
    pub uppercase: bool,
    pub digits: bool,
    pub symbols: bool,
}

#[derive(uniffi::Record)]
pub struct SkippedItem {
    pub label: String,
    pub reason: String,
}

#[derive(uniffi::Record)]
pub struct ImportPreview {
    pub total: u64,
    pub logins: u64,
    pub notes: u64,
    pub cards: u64,
    pub identities: u64,
    /// Everything created that is none of the four above (passwords, wifi, ssh, ...): the "Other" line, so the parts add up to `total`.
    pub other: u64,
    pub skipped: Vec<SkippedItem>,
}

/// `otpauth://` URI or bare base32 secret -> the code at `unix_secs`.
#[uniffi::export]
pub fn totp_code(secret_or_uri: String, unix_secs: u64) -> Result<String, PassFfiError> {
    Ok(Totp::parse(&secret_or_uri)
        .map_err(PassFfiError::msg)?
        .code_at(unix_secs))
}

#[uniffi::export]
pub fn totp_state(secret_or_uri: String, unix_secs: u64) -> Result<TotpState, PassFfiError> {
    let t = Totp::parse(&secret_or_uri).map_err(PassFfiError::msg)?;
    Ok(TotpState {
        code: t.code_at(unix_secs),
        remaining: t.remaining(unix_secs),
        period: t.period,
        digits: t.digits,
        issuer: t.issuer.clone(),
        account: t.account.clone(),
    })
}

fn options(s: &GeneratorSpec) -> GeneratorOptions {
    GeneratorOptions {
        length: s.length as usize,
        lowercase: s.lowercase,
        uppercase: s.uppercase,
        digits: s.digits,
        symbols: s.symbols,
    }
}

/// Random password (8-40 chars, at least one of each enabled class).
#[uniffi::export]
pub fn generate_password(spec: GeneratorSpec) -> Result<String, PassFfiError> {
    options(&spec).generate().map_err(PassFfiError::msg)
}

/// Nominal entropy in bits for the same options.
#[uniffi::export]
pub fn password_entropy(spec: GeneratorSpec) -> Result<f64, PassFfiError> {
    options(&spec).entropy_bits().map_err(PassFfiError::msg)
}

/// Parse an export. `format`: `1pux` | `1password-csv` | `bitwarden-json` | `chrome-csv`.
pub(crate) fn parse_import(format: &str, data: &[u8], now_ms: i64) -> Result<Import, PassFfiError> {
    let r: Result<Import, ImportError> = match format {
        "1pux" => beebeeb_pass_import::import_1pux(data, now_ms),
        "1password-csv" => beebeeb_pass_import::import_1password_csv(data, now_ms),
        "bitwarden-json" => beebeeb_pass_import::import_bitwarden_json(data, now_ms),
        "chrome-csv" => beebeeb_pass_import::import_chrome_csv(data, now_ms),
        "cxf" => beebeeb_pass_import::import(beebeeb_pass_import::Format::Cxf, data, now_ms, None),
        // Filled in by c6; until then they are refused.
        "bitwarden-csv" | "proton-json" | "proton-csv" | "keepass-xml" | "keepass-csv"
        | "kdbx" | "apple-passwords-csv" => {
            return Err(PassFfiError::msg(format!("unsupported format: {format}")));
        }
        other => return Err(PassFfiError::msg(format!("unknown import format: {other}"))),
    };
    r.map_err(PassFfiError::msg)
}

/// What is left of `total` after the four named types (the web's "other" line).
fn other_count(total: u64, named: [u64; 4]) -> u64 {
    total.saturating_sub(named.iter().sum())
}

pub(crate) fn preview_of(import: &Import) -> ImportPreview {
    let p = &import.preview;
    let counts = p.counts();
    let n = |k: &str| counts.get(k).copied().unwrap_or(0) as u64;
    ImportPreview {
        total: p.total() as u64,
        logins: n("login"),
        notes: n("note"),
        cards: n("card"),
        identities: n("identity"),
        other: other_count(
            p.total() as u64,
            [n("login"), n("note"), n("card"), n("identity")],
        ),
        skipped: p
            .skipped
            .iter()
            .map(|s| SkippedItem {
                label: s.label.clone(),
                reason: s.reason.clone(),
            })
            .collect(),
    }
}

/// What an import would add. Nothing is stored; `PassSession::import_commit` writes it.
#[uniffi::export]
pub fn import_preview(
    format: String,
    data: Vec<u8>,
    _password: Option<String>,
) -> Result<ImportPreview, PassFfiError> {
    Ok(preview_of(&parse_import(&format, &data, now_ms())?))
}

#[cfg(test)]
mod other_tests {
    use super::*;

    #[test]
    fn other_is_what_the_four_types_leave_of_the_total() {
        assert_eq!(other_count(7, [3, 2, 1, 0]), 1);
        assert_eq!(other_count(3, [3, 0, 0, 0]), 0);
        assert_eq!(other_count(0, [0; 4]), 0);
    }
}
