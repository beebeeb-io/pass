//! Stateless exports: TOTP, password generator and import preview. No keys, no network.

use beebeeb_pass::generator::GeneratorOptions;
use beebeeb_pass::totp::Totp;
use beebeeb_pass_import::{Format, Import, ImportError, SOURCES};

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

#[derive(uniffi::Record, Debug)]
pub struct SkippedItem {
    pub label: String,
    pub reason: String,
    /// The item itself did come in, only a part of it (a file, a passkey) stayed out.
    #[uniffi(default = false)]
    pub kept: bool,
}

/// A CXF collection (Proton vault, Apple group) that becomes a tag, with the items directly in it.
#[derive(uniffi::Record, Debug)]
pub struct CollectionCount {
    pub name: String,
    pub count: u64,
}

/// A source vault (Proton Pass) with its items; `import_commit_into_vaults` keeps it as a vault.
#[derive(uniffi::Record, Debug)]
pub struct ImportVaultCount {
    pub name: String,
    pub items: u64,
}

/// What one Beebeeb vault received from `import_commit_into_vaults`.
#[derive(uniffi::Record, Debug)]
pub struct ImportVaultResult {
    /// The vault's name (the source vault's name when it was created).
    pub name: String,
    pub vault_id: String,
    /// The import created this vault.
    pub created: bool,
    pub imported: u64,
    pub updated: u64,
    pub unchanged: u64,
}

#[derive(uniffi::Record, Debug)]
pub struct ImportVaultsOutcome {
    pub vaults: Vec<ImportVaultResult>,
    /// Items the vault refused for good, as `label: reason`.
    pub failed: Vec<String>,
    /// Items not written because the server kept asking to wait, as `label: reason`; importing the same
    /// file again with "Update matching items" writes them. Never counted as failed.
    pub pending: Vec<String>,
    /// File items dropped because an identical one is earlier in the same source vault.
    pub identical_in_file: u64,
    /// Existing items that matched an imported one but were not the one updated.
    pub duplicates_found: u64,
}

#[derive(uniffi::Record, Debug)]
pub struct ImportPreview {
    pub total: u64,
    pub logins: u64,
    pub notes: u64,
    pub cards: u64,
    pub identities: u64,
    /// Everything created that is none of the four above (passwords, wifi, ssh, ...): the "Other" line, so the parts add up to `total`.
    pub other: u64,
    pub skipped: Vec<SkippedItem>,
    pub collections: Vec<CollectionCount>,
    /// Source vaults, in the order the parser met them; empty for sources without vaults.
    pub vaults: Vec<ImportVaultCount>,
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
        ..GeneratorOptions::default()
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

/// Parse an export through the registry. `format` is a `Format::id()` (`1pux`, `1password-csv`,
/// `bitwarden-json`, `bitwarden-csv`, `chrome-csv`, `firefox-csv`, `safari-csv` (alias
/// `apple-passwords-csv`), `lastpass-csv`, `dashlane-csv`, `dashlane-json`, `keeper-csv`, `keeper-json`,
/// `nordpass-csv`, `keepass-xml`, `keepass-csv`, `kdbx`, `proton-json`, `proton-csv`, `beebeeb`, `cxf`).
/// Errors are codes: `unknown_format` (unknown id, or the bytes are not that source's export, never a
/// panic), `password_required`, `wrong_password`, `encrypted_unsupported`. The password is wiped after use.
pub(crate) fn parse_import(
    format: &str,
    data: &[u8],
    now_ms: i64,
    password: Option<String>,
) -> Result<Import, PassFfiError> {
    let password = password.map(zeroize::Zeroizing::new);
    let f = Format::from_id(format).ok_or_else(|| PassFfiError::msg("unknown_format"))?;
    // Parsers read untrusted files: a bug in one must surface as an error, not take the app down.
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        beebeeb_pass_import::import(f, data, now_ms, password.as_ref().map(|p| p.as_str()))
    }))
    .map_err(|_| PassFfiError::msg("unknown_format"))?;
    r.map_err(|e| {
        PassFfiError::msg(match e {
            ImportError::PasswordRequired => "password_required",
            ImportError::WrongPassword => "wrong_password",
            ImportError::Encrypted => "encrypted_unsupported",
            ImportError::UnknownFormat | ImportError::Format(..) => "unknown_format",
        })
    })
}

/// One source in the import picker: where the export file comes from and how to make it.
#[derive(uniffi::Record, Debug)]
pub struct ImportSourceInfo {
    pub id: String,
    pub name: String,
    /// Format ids this source's export uses (`import_preview` takes one).
    pub formats: Vec<String>,
    /// The steps to make the file, one short sentence each.
    pub steps: Vec<String>,
    /// The file is made on a computer.
    pub computer: bool,
    /// It is not encrypted, so it has to be deleted afterwards.
    pub plain_file: bool,
}

/// Where an export file comes from, one list for all apps.
#[uniffi::export]
pub fn import_sources() -> Vec<ImportSourceInfo> {
    SOURCES
        .iter()
        .map(|s| ImportSourceInfo {
            id: s.id.to_string(),
            name: s.name.to_string(),
            formats: s.format_ids().into_iter().map(str::to_string).collect(),
            steps: s.steps.iter().map(|s| s.to_string()).collect(),
            computer: s.computer,
            plain_file: s.plain_file,
        })
        .collect()
}

/// Format id guessed from the file name and its first bytes (a few KiB), or `None`: ask the user to pick.
#[uniffi::export]
pub fn guess_import_format(file_name: String, first_bytes: Vec<u8>) -> Option<String> {
    beebeeb_pass_import::guess(&file_name, &first_bytes).map(|f| f.id().to_string())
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
                kept: s.kept,
            })
            .collect(),
        collections: p
            .collections
            .iter()
            .map(|(name, n)| CollectionCount {
                name: name.clone(),
                count: *n as u64,
            })
            .collect(),
        vaults: p
            .vaults
            .iter()
            .map(|(name, n)| ImportVaultCount {
                name: name.clone(),
                items: *n as u64,
            })
            .collect(),
    }
}

/// What an import would add. Nothing is stored; `PassSession::import_commit` writes it.
#[uniffi::export]
pub fn import_preview(
    format: String,
    data: Vec<u8>,
    password: Option<String>,
) -> Result<ImportPreview, PassFfiError> {
    Ok(preview_of(&parse_import(
        &format,
        &data,
        now_ms(),
        password,
    )?))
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
