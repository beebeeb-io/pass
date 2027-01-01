//! Importers that turn other password managers' exports into Beebeeb Pass items.
//!
//! Pure functions over bytes: no I/O, no network. Nothing here logs or prints item content.
//! Entries that cannot be represented, and parts of an item that stay behind, are reported in
//! [`Preview::skipped`] with a reason, never dropped silently. The caller passes `now_ms` (unix ms) for the created/updated stamps: there is no
//! clock here, so the crate builds on wasm32.

mod beebeeb;
mod bitwarden;
mod bitwarden_csv;
mod chrome;
mod cxf;
mod dashlane_csv;
mod dashlane_json;
mod firefox;
mod kdbx;
mod keepass_csv;
mod keepass_xml;
mod keeper_csv;
mod keeper_json;
mod lastpass;
mod limits;
mod nordpass;
mod onepassword;
mod plan;
mod proton_csv;
mod proton_json;
mod reasons;
mod safari;
pub mod sources;
mod time;

use std::collections::BTreeMap;

use beebeeb_pass::model::{Field, FieldKind, Item};
use zeroize::Zeroizing;

pub use bitwarden::import_bitwarden_json;
pub use chrome::import_chrome_csv;
pub use onepassword::{import_1password_csv, import_1pux, import_1pux_data};
pub use plan::{
    Action, Existing, Matcher, Plan, cleanup_candidates, fingerprint, is_imported, plan, source_id,
};
pub use sources::{SOURCES, Source};

/// `extra` key: the source app's own id for the item (`cxf:<exporter>:<id>`), for matching a re-import.
pub const SOURCE_ID: &str = "import_source_id";
/// `extra` key: the format id of the import that wrote the item. Its presence marks the item as imported.
pub const IMPORTED_FROM: &str = "imported_from";
/// `extra` key: the tags the import applied, so an update replaces those and keeps the ones the user added.
pub const SOURCE_TAGS: &str = "import_tags";
/// `extra` key: which line of the file the item came from, so it is found again under another title.
pub const IMPORT_KEY: &str = "import_key";

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("not a valid {0} export: {1}")]
    Format(&'static str, String),
    #[error("encrypted exports are not supported; export unencrypted")]
    Encrypted,
    /// The source is password-protected and none was given.
    #[error("password_required")]
    PasswordRequired,
    /// A password was given and it does not open the source.
    #[error("wrong_password")]
    WrongPassword,
    /// The bytes are not the chosen source's export (or the format id is unknown).
    #[error("unknown_format")]
    UnknownFormat,
}

impl ImportError {
    /// The parsers report the two password cases as plain `Format` messages; lift them to the typed arms.
    fn typed(self) -> Self {
        match &self {
            ImportError::Format(_, m)
                if m == "password required" || m == "the file password is required" =>
            {
                ImportError::PasswordRequired
            }
            ImportError::Format(_, m)
                if m == "wrong password" || m == "wrong password or damaged file" =>
            {
                ImportError::WrongPassword
            }
            _ => self,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// Title of the skipped entry (may be empty), or `row N` for csv rows without a title.
    pub label: String,
    pub reason: String,
    /// The item itself did come in, only a part of it (a file, a passkey) stayed out. Such a line is no item of its own.
    pub kept: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preview {
    pub login: usize,
    pub note: usize,
    pub card: usize,
    pub identity: usize,
    /// Items per serde type name, including the four above and every newer type.
    pub type_counts: BTreeMap<String, usize>,
    pub skipped: Vec<Skipped>,
    /// Collection paths (`Work`, `Work/Clients`) with the items directly in each; each became a tag on its items.
    pub collections: Vec<(String, usize)>,
    /// Source vaults (Proton Pass) with the items in each, in the order the parser met them. Empty for sources
    /// without vaults.
    pub vaults: Vec<(String, usize)>,
}

impl Preview {
    /// Every item that will be created, whatever its type (equals the created count of a commit).
    pub fn total(&self) -> usize {
        self.type_counts.values().sum()
    }

    /// Items per serde type name; the four common types are always present (0 when none).
    pub fn counts(&self) -> BTreeMap<String, usize> {
        let mut m = self.type_counts.clone();
        for k in ["login", "note", "card", "identity"] {
            m.entry(k.to_string()).or_insert(0);
        }
        m
    }
}

/// A file of an imported item, to upload once the item is saved.
#[derive(Clone, PartialEq, Eq)]
pub struct ImportFile {
    pub name: String,
    pub mime: String,
    pub bytes: Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for ImportFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportFile")
            .field("name", &self.name)
            .field("mime", &self.mime)
            .field("len", &self.bytes.len())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    pub items: Vec<Item>,
    pub preview: Preview,
    /// The source vault of each item (same order as `items`), for a commit that keeps the source's vaults.
    /// Empty when the source has no vaults (every format but Proton Pass); `None` for an item outside one.
    /// The vault name is also a tag on the item, so a single-vault commit keeps it.
    pub item_vaults: Vec<Option<String>>,
    /// The files of each item (same order as `items`). Empty when the source has none (every format but Beebeeb's own).
    /// `preview.skipped` names them too, with `kept`: a host that uploads them takes that line out itself.
    pub item_files: Vec<Vec<ImportFile>>,
}

impl Import {
    /// The source vault of item `i`, if the source has vaults and the item is in a named one.
    pub fn vault_of(&self, i: usize) -> Option<&str> {
        self.item_vaults.get(i).and_then(|v| v.as_deref())
    }

    /// The Beebeeb Pass entries in the file (a Beebeeb backup; more than one only after a merge left two). They must not
    /// go into every vault: see `beebeeb_pass::entry_guard::keep_entries_out`.
    pub fn key_entries(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|i| i.is_key_entry())
    }

    /// Takes those of [`Self::key_entries`] out of `items` that have a reason in `why` (same order); the lines say so,
    /// to report them as not imported.
    pub fn leave_key_entries(&mut self, why: &[Option<&str>]) -> Vec<Skipped> {
        let mut why = why.iter().copied();
        let reasons: Vec<Option<&str>> = self
            .items
            .iter()
            .map(|i| i.is_key_entry().then(|| why.next().flatten()).flatten())
            .collect();
        // Empty for a source without vaults.
        let mut n = reasons.iter();
        self.item_vaults
            .retain(|_| n.next().is_none_or(Option::is_none));
        // Empty for a source without files.
        let mut n = reasons.iter();
        self.item_files
            .retain(|_| n.next().is_none_or(Option::is_none));
        let mut n = reasons.iter();
        let mut out = Vec::new();
        self.items.retain(|i| {
            let why = n.next().copied().flatten();
            out.extend(why.map(|why| Skipped {
                label: i.title.clone(),
                reason: format!("not imported: {why}"),
                kept: false,
            }));
            why.is_none()
        });
        out
    }
}

#[derive(Default)]
pub(crate) struct Builder {
    items: Vec<Item>,
    preview: Preview,
    item_vaults: Vec<Option<String>>,
    item_files: Vec<Vec<ImportFile>>,
}

impl Builder {
    pub fn push(&mut self, item: Item) {
        let name = item.item_type.name();
        match name.as_str() {
            "login" => self.preview.login += 1,
            "note" => self.preview.note += 1,
            "card" => self.preview.card += 1,
            "identity" => self.preview.identity += 1,
            _ => {}
        }
        *self.preview.type_counts.entry(name).or_insert(0) += 1;
        self.items.push(item);
        self.item_vaults.push(None);
        self.item_files.push(Vec::new());
    }

    /// `push` for an item whose files are in the source (our own export).
    pub fn push_with_files(&mut self, item: Item, files: Vec<ImportFile>) {
        self.push(item);
        if let Some(last) = self.item_files.last_mut() {
            *last = files;
        }
    }

    /// `push` for an item from a source vault (Proton Pass); an empty name is no vault.
    pub fn push_in_vault(&mut self, item: Item, vault: &str) {
        self.push(item);
        let vault = vault.trim();
        if vault.is_empty() {
            return;
        }
        if let Some(last) = self.item_vaults.last_mut() {
            *last = Some(vault.to_string());
        }
        match self.preview.vaults.iter_mut().find(|v| v.0 == vault) {
            Some(v) => v.1 += 1,
            None => self.preview.vaults.push((vault.to_string(), 1)),
        }
    }

    /// An entry that does not come in.
    pub fn skip(&mut self, label: impl Into<String>, reason: impl Into<String>) {
        self.preview.skipped.push(Skipped {
            label: label.into(),
            reason: reason.into(),
            kept: false,
        });
    }

    /// A part that stays out of an item that does come in.
    pub fn part(&mut self, label: impl Into<String>, reason: impl Into<String>) {
        self.preview.skipped.push(Skipped {
            label: label.into(),
            reason: reason.into(),
            kept: true,
        });
    }

    /// How many lines there are now, for [`Self::left_out`].
    pub fn lines(&self) -> usize {
        self.preview.skipped.len()
    }

    /// The item of the lines from `from` on stays out after all: they are no parts.
    pub fn left_out(&mut self, from: usize) {
        for line in self.preview.skipped.iter_mut().skip(from) {
            line.kept = false;
        }
    }

    /// Collection paths seen by a source that has them (CXF); they were applied as tags.
    pub fn collections(&mut self, paths: Vec<(String, usize)>) {
        for (p, n) in paths {
            match self.preview.collections.iter_mut().find(|c| c.0 == p) {
                Some(c) => c.1 += n,
                None => self.preview.collections.push((p, n)),
            }
        }
    }

    pub fn finish(self) -> Import {
        let item_vaults = if self.item_vaults.iter().any(Option::is_some) {
            self.item_vaults
        } else {
            Vec::new()
        };
        let item_files = if self.item_files.iter().any(|f| !f.is_empty()) {
            self.item_files
        } else {
            Vec::new()
        };
        Import {
            items: self.items,
            preview: self.preview,
            item_vaults,
            item_files,
        }
    }
}

/// Add a field when the value is non-empty.
pub(crate) fn add_field(item: &mut Item, name: &str, kind: FieldKind, value: &str) {
    if value.is_empty() {
        return;
    }
    item.fields.push(Field {
        id: uuid::Uuid::new_v4().to_string(),
        name: name.to_string(),
        kind,
        value: value.to_string(),
        requestable: false,
    });
}

pub(crate) fn add_url(item: &mut Item, url: &str) {
    let url = url.trim();
    if !url.is_empty() && !item.urls.iter().any(|u| u == url) {
        item.urls.push(url.to_string());
    }
}

/// Every import source. `id()` is the stable string the web layer uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    OnePux,
    OnePasswordCsv,
    BitwardenJson,
    BitwardenCsv,
    /// Chrome, Edge, Brave, Opera and Vivaldi share one csv layout.
    ChromeCsv,
    FirefoxCsv,
    SafariCsv,
    LastpassCsv,
    DashlaneCsv,
    DashlaneJson,
    KeeperCsv,
    KeeperJson,
    NordpassCsv,
    KeepassXml,
    KeepassCsv,
    Kdbx,
    ProtonJson,
    ProtonCsv,
    Beebeeb,
    /// FIDO Credential Exchange (CXF) json.
    Cxf,
}

impl Format {
    pub const ALL: [Format; 20] = [
        Format::OnePux,
        Format::OnePasswordCsv,
        Format::BitwardenJson,
        Format::BitwardenCsv,
        Format::ChromeCsv,
        Format::FirefoxCsv,
        Format::SafariCsv,
        Format::LastpassCsv,
        Format::DashlaneCsv,
        Format::DashlaneJson,
        Format::KeeperCsv,
        Format::KeeperJson,
        Format::NordpassCsv,
        Format::KeepassXml,
        Format::KeepassCsv,
        Format::Kdbx,
        Format::ProtonJson,
        Format::ProtonCsv,
        Format::Beebeeb,
        Format::Cxf,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Format::OnePux => "1pux",
            Format::OnePasswordCsv => "1password-csv",
            Format::BitwardenJson => "bitwarden-json",
            Format::BitwardenCsv => "bitwarden-csv",
            Format::ChromeCsv => "chrome-csv",
            Format::FirefoxCsv => "firefox-csv",
            Format::SafariCsv => "safari-csv",
            Format::LastpassCsv => "lastpass-csv",
            Format::DashlaneCsv => "dashlane-csv",
            Format::DashlaneJson => "dashlane-json",
            Format::KeeperCsv => "keeper-csv",
            Format::KeeperJson => "keeper-json",
            Format::NordpassCsv => "nordpass-csv",
            Format::KeepassXml => "keepass-xml",
            Format::KeepassCsv => "keepass-csv",
            Format::Kdbx => "kdbx",
            Format::ProtonJson => "proton-json",
            Format::ProtonCsv => "proton-csv",
            Format::Beebeeb => "beebeeb",
            Format::Cxf => "cxf",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::OnePux => "1Password (.1pux)",
            Format::OnePasswordCsv => "1Password (csv)",
            Format::BitwardenJson => "Bitwarden (json)",
            Format::BitwardenCsv => "Bitwarden (csv)",
            Format::ChromeCsv => "Chrome, Edge, Brave, Opera, Vivaldi (csv)",
            Format::FirefoxCsv => "Firefox (csv)",
            Format::SafariCsv => "Safari (csv)",
            Format::LastpassCsv => "LastPass (csv)",
            Format::DashlaneCsv => "Dashlane (csv)",
            Format::DashlaneJson => "Dashlane (json)",
            Format::KeeperCsv => "Keeper (csv)",
            Format::KeeperJson => "Keeper (json)",
            Format::NordpassCsv => "NordPass (csv)",
            Format::KeepassXml => "KeePass (xml)",
            Format::KeepassCsv => "KeePass (csv)",
            Format::Kdbx => "KeePass database (.kdbx)",
            Format::ProtonJson => "Proton Pass (json)",
            Format::ProtonCsv => "Proton Pass (csv)",
            Format::Beebeeb => "Beebeeb Pass (encrypted export)",
            Format::Cxf => "Credential Exchange (cxf)",
        }
    }

    /// Lower-case file extensions without the dot.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Format::OnePux => &["1pux"],
            Format::BitwardenJson
            | Format::DashlaneJson
            | Format::KeeperJson
            | Format::ProtonJson
            | Format::Cxf => &["json"],
            Format::KeepassXml => &["xml"],
            Format::Kdbx => &["kdbx"],
            Format::Beebeeb => &["bbpass", "zip"],
            Format::DashlaneCsv => &["csv", "zip"],
            _ => &["csv"],
        }
    }

    pub fn from_id(id: &str) -> Option<Format> {
        // Aliases the apps use: Apple Passwords exports the Safari csv layout.
        let id = match id {
            "apple-passwords-csv" => "safari-csv",
            other => other,
        };
        Format::ALL.into_iter().find(|f| f.id() == id)
    }

    /// Only `Kdbx` and `Beebeeb` (encrypted containers) use the password.
    pub fn needs_password(self) -> bool {
        matches!(self, Format::Kdbx | Format::Beebeeb)
    }
}

/// Parse `bytes` as `format`. `password` is only read by formats that need one. A missing password is
/// [`ImportError::PasswordRequired`], a wrong one [`ImportError::WrongPassword`].
pub fn import(
    format: Format,
    bytes: &[u8],
    now_ms: i64,
    password: Option<&str>,
) -> Result<Import, ImportError> {
    let mut r = dispatch(format, bytes, now_ms, password).map_err(ImportError::typed)?;
    for line in &mut r.preview.skipped {
        line.reason = reasons::plain(&line.reason);
    }
    for it in &mut r.items {
        it.extra.insert(
            IMPORTED_FROM.to_string(),
            serde_json::Value::String(format.id().to_string()),
        );
        it.extra.insert(
            SOURCE_TAGS.to_string(),
            serde_json::Value::Array(
                it.tags
                    .iter()
                    .cloned()
                    .map(serde_json::Value::String)
                    .collect(),
            ),
        );
    }
    Ok(r)
}

fn dispatch(
    format: Format,
    bytes: &[u8],
    now_ms: i64,
    password: Option<&str>,
) -> Result<Import, ImportError> {
    let imported = match format {
        Format::OnePux => import_1pux(bytes, now_ms),
        Format::OnePasswordCsv => import_1password_csv(bytes, now_ms),
        Format::BitwardenJson => bitwarden::import(bytes, now_ms, password),
        Format::BitwardenCsv => bitwarden_csv::import(bytes, now_ms, password),
        Format::ChromeCsv => import_chrome_csv(bytes, now_ms),
        Format::FirefoxCsv => firefox::import(bytes, now_ms, password),
        Format::SafariCsv => safari::import(bytes, now_ms, password),
        Format::LastpassCsv => lastpass::import(bytes, now_ms, password),
        Format::DashlaneCsv => dashlane_csv::import(bytes, now_ms, password),
        Format::DashlaneJson => dashlane_json::import(bytes, now_ms, password),
        Format::KeeperCsv => keeper_csv::import(bytes, now_ms, password),
        Format::KeeperJson => keeper_json::import(bytes, now_ms, password),
        Format::NordpassCsv => nordpass::import(bytes, now_ms, password),
        Format::KeepassXml => keepass_xml::import(bytes, now_ms, password),
        Format::KeepassCsv => keepass_csv::import(bytes, now_ms, password),
        Format::Kdbx => kdbx::import(bytes, now_ms, password),
        Format::ProtonJson => proton_json::import(bytes, now_ms, password),
        Format::ProtonCsv => proton_csv::import(bytes, now_ms, password),
        Format::Beebeeb => beebeeb::import(bytes, now_ms, password),
        Format::Cxf => cxf::import(bytes, now_ms),
    }?;
    limits::check_entries(imported.items.len())?;
    Ok(imported)
}

/// Best guess of the format from the file name and its first bytes (a few KiB is enough). `None` when
/// nothing matches; the caller then asks the user to pick a source.
pub fn guess(file_name: &str, first_bytes: &[u8]) -> Option<Format> {
    let name = file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(file_name)
        .to_lowercase();
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let has = |s: &str| name.contains(s);
    match ext {
        "1pux" => return Some(Format::OnePux),
        "kdbx" => return Some(Format::Kdbx),
        "bbpass" => return Some(Format::Beebeeb),
        _ => {}
    }
    if beebeeb_pass::export::is_export_file(first_bytes) {
        return Some(Format::Beebeeb);
    }
    // zip container: 1pux (has export.data) or our own old (v1) encrypted export
    if first_bytes.starts_with(b"PK") {
        // The names of the first files stand readable in a zip.
        let inside = String::from_utf8_lossy(first_bytes).to_lowercase();
        let dashlane = ["credentials.csv", "securenotes.csv", "payments.csv", "personalinfo.csv", "ids.csv"];
        return Some(if has("beebeeb") || has("bbpass") {
            Format::Beebeeb
        } else if has("proton") {
            Format::ProtonJson // Proton Pass export zip holds Data.json
        } else if !inside.contains("export.data")
            && (has("dashlane") || dashlane.iter().any(|n| inside.contains(n)))
        {
            Format::DashlaneCsv
        } else {
            Format::OnePux
        });
    }
    let text = String::from_utf8_lossy(&first_bytes[..first_bytes.len().min(8192)]);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let low = text.to_lowercase();
    if text.starts_with('<') || ext == "xml" {
        return (low.contains("<keepassfile") || has("keepass") || text.starts_with('<'))
            .then_some(Format::KeepassXml);
    }
    if text.starts_with('{') || text.starts_with('[') || ext == "json" {
        let compact: String = low.chars().filter(|c| !c.is_whitespace()).collect();
        let f = if compact.starts_with("{\"accounts\"") {
            Format::OnePux // export.data inside a 1pux
        } else if compact.contains("\"vaults\"")
            && (compact.contains("\"userid\"") || compact.contains("\"version\""))
        {
            Format::ProtonJson // a Proton export, also under another file name
        } else if compact.contains("\"encrypted\":")
            && (compact.contains("\"folders\"")
                || compact.contains("\"items\"")
                || compact.contains("enckeyvalidation"))
        {
            Format::BitwardenJson
        } else if compact.contains("\"records\"") || has("keeper") {
            Format::KeeperJson
        } else if compact.contains("\"vaults\"") || has("proton") {
            Format::ProtonJson
        } else if has("dashlane") || compact.contains("\"authentifiants\"") {
            Format::DashlaneJson
        } else if has("bitwarden") {
            Format::BitwardenJson
        } else {
            return None;
        };
        return Some(f);
    }
    let header = low.lines().next().unwrap_or("");
    if header.is_empty() && ext != "csv" {
        return None;
    }
    let cols: Vec<&str> = header
        .split(',')
        .map(|c| c.trim().trim_matches('"'))
        .collect();
    let col = |c: &str| cols.contains(&c);
    let f = if col("login_uri") && col("folder") {
        Format::BitwardenCsv
    } else if col("httprealm") {
        Format::FirefoxCsv
    } else if col("grouping") && col("extra") {
        Format::LastpassCsv
    } else if col("otpauth")
        && col("title")
        && (col("website") || col("favorite") || col("archived") || col("tags"))
    {
        Format::OnePasswordCsv
    } else if col("otpauth") && col("title") && col("url") {
        Format::SafariCsv
    } else if col("otpsecret")
        || (col("title") && col("note") && col("category") && col("username"))
    {
        Format::DashlaneCsv
    } else if col("cardholdername") || col("cardnumber") {
        Format::NordpassCsv
    } else if col("account") && col("login name") && col("web site") {
        Format::KeepassCsv
    } else if col("email") && col("vault") && col("username") && col("password") {
        Format::ProtonCsv
    } else if col("name") && col("url") && col("username") && col("password") {
        Format::ChromeCsv
    } else if has("keeper") {
        Format::KeeperCsv // keeper csv has no header row
    } else {
        return None;
    };
    Some(f)
}
