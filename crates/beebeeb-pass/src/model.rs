//! Item and vault metadata plaintext. Core-only: the server never sees these.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemType {
    Login,
    Note,
    Card,
    Identity,
    Password,
    Custom,
    Wifi,
    Ssh,
    Passport,
    DriverLicence,
    ApiCredential,
    Document,
    Passkey,
    /// The account entry of a local vault. On the wire it is a `login` carrying the `bb_account` marker
    /// key (see `Item`'s serde), so builds that predate it still read the vault.
    Account,
    /// A type this build does not know (a newer client wrote it). Never written as itself: the original
    /// wire name is kept in `Item::extra` and restored on write, so a pull never fails and nothing is lost.
    #[serde(other)]
    Unknown,
}

impl ItemType {
    pub const ALL: [ItemType; 14] = [
        ItemType::Login,
        ItemType::Note,
        ItemType::Card,
        ItemType::Identity,
        ItemType::Password,
        ItemType::Custom,
        ItemType::Wifi,
        ItemType::Ssh,
        ItemType::Passport,
        ItemType::DriverLicence,
        ItemType::ApiCredential,
        ItemType::Document,
        ItemType::Passkey,
        ItemType::Account,
    ];

    /// Human label, for clients without their own strings.
    pub fn label(self) -> &'static str {
        match self {
            ItemType::Login => "Login",
            ItemType::Note => "Secure note",
            ItemType::Card => "Card",
            ItemType::Identity => "Identity",
            ItemType::Password => "Password",
            ItemType::Custom => "Custom",
            ItemType::Wifi => "Wi-Fi",
            ItemType::Ssh => "SSH key",
            ItemType::Passport => "Passport",
            ItemType::DriverLicence => "Driver licence",
            ItemType::ApiCredential => "API credential",
            ItemType::Document => "Document",
            ItemType::Passkey => "Passkey",
            ItemType::Account => "Account",
            ItemType::Unknown => "Unknown",
        }
    }

    /// The serde (snake_case) name, as stored in the item JSON.
    pub fn name(self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Hidden,
    Url,
    Email,
    Phone,
    Date,
    Otp,
    Month,
    Pin,
    Multiline,
    SshPrivate,
    SshPublic,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    /// Stable id (UUIDv4 string) so rename and reorder merge cleanly.
    pub id: String,
    pub name: String,
    pub kind: FieldKind,
    pub value: String,
    /// Asks for re-authentication before the value is shown or filled.
    #[serde(default, skip_serializing_if = "is_false")]
    pub requestable: bool,
}

impl Field {
    pub fn new(name: impl Into<String>, kind: FieldKind, value: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            kind,
            value: value.into(),
            requestable: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passkey {
    pub id: String,
    pub rp_id: String,
    pub user_name: String,
    pub user_handle: String,
    pub credential_id: String,
    /// PKCS#8 private key, base64.
    pub key: String,
    pub alg: i64,
    pub created: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub chunks: u32,
    /// Attachment key, base64.
    pub key: String,
}

fn two() -> u8 {
    2
}

/// Item model v2. Timestamps are unix milliseconds. Keys this client does not know are kept in `extra`
/// and written back. A v1 item (no `v`, none of the new keys) reads as v2 with defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "ItemWire", into = "ItemWire")]
pub struct Item {
    pub v: u8,
    pub item_type: ItemType,
    pub title: String,
    pub fields: Vec<Field>,
    pub sections: Vec<Section>,
    pub urls: Vec<String>,
    pub totp: Option<String>,
    pub notes: String,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub pinned: bool,
    pub archived: Option<i64>,
    pub trashed: Option<i64>,
    /// `YYYY-MM` or `YYYY-MM-DD`.
    pub expires: Option<String>,
    pub passkeys: Vec<Passkey>,
    pub attachments: Vec<Attachment>,
    pub created: i64,
    pub updated: i64,
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Marker key (in `extra`) of the account entry; its wire type is `login`.
const ACCOUNT_MARK: &str = "bb_account";
/// Where an unknown wire type's name is kept so it is written back unchanged.
const UNKNOWN_MARK: &str = "bb_unknown_type";

/// The stored JSON shape of [`Item`]: the type is a plain string here so an unknown one never fails the parse.
#[derive(Serialize, Deserialize)]
pub(crate) struct ItemWire {
    #[serde(default = "two")]
    pub v: u8,
    #[serde(rename = "type")]
    pub item_type: String,
    pub title: String,
    #[serde(default)]
    pub fields: Vec<Field>,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp: Option<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed: Option<i64>,
    /// `YYYY-MM` or `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<String>,
    #[serde(default)]
    pub passkeys: Vec<Passkey>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    pub created: i64,
    pub updated: i64,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl From<ItemWire> for Item {
    fn from(mut w: ItemWire) -> Self {
        let mut extra = std::mem::take(&mut w.extra);
        let item_type = match serde_json::from_value::<ItemType>(serde_json::Value::String(
            w.item_type.clone(),
        )) {
            Ok(ItemType::Login)
                if extra.get(ACCOUNT_MARK) == Some(&serde_json::Value::Bool(true)) =>
            {
                extra.remove(ACCOUNT_MARK);
                ItemType::Account
            }
            // "unknown" itself, or a name this build lacks: keep the name.
            Ok(ItemType::Unknown) | Err(_) => {
                if let Some(serde_json::Value::String(orig)) = extra.remove(UNKNOWN_MARK) {
                    if orig != w.item_type {
                        extra.insert(UNKNOWN_MARK.into(), serde_json::Value::String(orig));
                    }
                } else if w.item_type != "unknown" {
                    extra.insert(UNKNOWN_MARK.into(), w.item_type.clone().into());
                }
                ItemType::Unknown
            }
            Ok(t) => t,
        };
        let mut item = Item {
            v: w.v,
            item_type,
            title: w.title,
            fields: w.fields,
            sections: w.sections,
            urls: w.urls,
            totp: w.totp,
            notes: w.notes,
            tags: w.tags,
            favorite: w.favorite,
            pinned: w.pinned,
            archived: w.archived,
            trashed: w.trashed,
            expires: w.expires,
            passkeys: w.passkeys,
            attachments: w.attachments,
            created: w.created,
            updated: w.updated,
            extra,
        };
        item.distinct_ids();
        item
    }
}

impl From<Item> for ItemWire {
    fn from(i: Item) -> Self {
        let mut extra = i.extra;
        let item_type = match i.item_type {
            ItemType::Account => {
                extra.insert(ACCOUNT_MARK.into(), serde_json::Value::Bool(true));
                "login".to_string()
            }
            ItemType::Unknown => match extra.remove(UNKNOWN_MARK) {
                Some(serde_json::Value::String(orig)) => orig,
                _ => "unknown".to_string(),
            },
            t => t.name(),
        };
        ItemWire {
            v: i.v,
            item_type,
            title: i.title,
            fields: i.fields,
            sections: i.sections,
            urls: i.urls,
            totp: i.totp,
            notes: i.notes,
            tags: i.tags,
            favorite: i.favorite,
            pinned: i.pinned,
            archived: i.archived,
            trashed: i.trashed,
            expires: i.expires,
            passkeys: i.passkeys,
            attachments: i.attachments,
            created: i.created,
            updated: i.updated,
            extra,
        }
    }
}

/// Gives an entry the type its stored form reads as: a marked login is the account entry, and that one needs no mark.
pub(crate) fn settle_type(item: &mut Item) {
    let marked = item.extra.get(ACCOUNT_MARK) == Some(&serde_json::Value::Bool(true));
    if marked && item.item_type == ItemType::Login {
        item.item_type = ItemType::Account;
    }
    if item.item_type == ItemType::Account {
        item.extra.remove(ACCOUNT_MARK);
    }
}

impl Item {
    pub fn new(item_type: ItemType, title: impl Into<String>, now_ms: i64) -> Self {
        Self {
            v: 2,
            item_type,
            title: title.into(),
            fields: vec![],
            sections: vec![],
            urls: vec![],
            totp: None,
            notes: String::new(),
            tags: vec![],
            favorite: false,
            pinned: false,
            archived: None,
            trashed: None,
            expires: None,
            passkeys: vec![],
            attachments: vec![],
            created: now_ms,
            updated: now_ms,
            extra: Default::default(),
        }
    }

    /// A new item of a type with its standard (empty) fields.
    pub fn from_template(item_type: ItemType, title: impl Into<String>, now_ms: i64) -> Self {
        let mut it = Self::new(item_type, title, now_ms);
        it.fields = template(item_type)
            .into_iter()
            .map(|s| Field::new(s.name, s.kind, ""))
            .collect();
        it
    }

    /// No two fields of one list, and no two sections, share an id: a later one that repeats an id gets "<id>-2", "<id>-3" and so on,
    /// the same on every device. Editors and the merge go by the id.
    pub fn distinct_ids(&mut self) {
        distinct_in(&mut self.fields, |f| f.id.as_str(), |f, id| f.id = id);
        distinct_in(&mut self.sections, |s| s.id.as_str(), |s, id| s.id = id);
        for s in &mut self.sections {
            distinct_in(&mut s.fields, |f| f.id.as_str(), |f, id| f.id = id);
        }
    }
}

/// Gives a later entry of `list` that repeats an id "<id>-2", "<id>-3" and so on: the first keeps it and a new id stands
/// nowhere else in the list. Compares in the list, so nothing is allocated when all ids differ.
fn distinct_in<T>(list: &mut [T], id: impl Fn(&T) -> &str, set: impl Fn(&mut T, String)) {
    let mut next: std::collections::HashMap<String, u32> = Default::default();
    for i in 1..list.len() {
        if !(0..i).any(|j| id(&list[j]) == id(&list[i])) {
            continue;
        }
        let mut n = next.get(id(&list[i])).copied().unwrap_or(2);
        let fresh = loop {
            let c = format!("{}-{n}", id(&list[i]));
            if !list.iter().any(|x| id(x) == c.as_str()) {
                break c;
            }
            n += 1;
        };
        next.insert(id(&list[i]).to_string(), n + 1);
        set(&mut list[i], fresh);
    }
}

/// One standard field of an item type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldSpec {
    pub name: &'static str,
    pub kind: FieldKind,
}

const fn fs(name: &'static str, kind: FieldKind) -> FieldSpec {
    FieldSpec { name, kind }
}

/// The standard fields of each type (passport and driver licence also use `Item::expires`).
pub fn template(t: ItemType) -> Vec<FieldSpec> {
    use FieldKind::*;
    match t {
        ItemType::Login => vec![fs("Username", Text), fs("Password", Hidden)],
        ItemType::Card => vec![
            fs("Cardholder", Text),
            fs("Number", Hidden),
            fs("Expiry", Month),
            fs("CVC", Hidden),
            fs("PIN", Pin),
        ],
        ItemType::Identity => vec![
            fs("Full name", Text),
            fs("Email", Email),
            fs("Phone", Phone),
            fs("Birth date", Date),
            fs("Address", Multiline),
            fs("Company", Text),
        ],
        ItemType::Wifi => vec![
            fs("SSID", Text),
            fs("Password", Hidden),
            fs("Security", Text),
        ],
        ItemType::Ssh => vec![
            fs("Host", Text),
            fs("User", Text),
            fs("Password", Hidden),
            fs("Private key", SshPrivate),
            fs("Public key", SshPublic),
            fs("Fingerprint", Text),
        ],
        ItemType::Passport | ItemType::DriverLicence => vec![
            fs("Full name", Text),
            fs("Number", Hidden),
            fs("Country", Text),
            fs("Issued", Date),
            fs("Expires", Date),
        ],
        ItemType::ApiCredential => {
            vec![
                fs("Key ID", Text),
                fs("Secret", Hidden),
                fs("Endpoint", Url),
            ]
        }
        ItemType::Password => vec![fs("Password", Hidden)],
        ItemType::Document => vec![fs("Notes", Multiline)],
        ItemType::Note
        | ItemType::Custom
        | ItemType::Passkey
        | ItemType::Account
        | ItemType::Unknown => vec![],
    }
}

/// Title of the key entry ("Beebeeb Pass").
pub const KEY_ENTRY_TITLE: &str = "Beebeeb Pass";
/// Error code of every refused way out for the key entry: item share, Send link, member invite to its vault.
pub const KEY_ENTRY_PROTECTED: &str = "key_entry_protected";

/// The `key_entry_protected` refusal.
pub fn key_entry_protected() -> crate::error::PassError {
    crate::error::PassError::Auth(KEY_ENTRY_PROTECTED.into())
}

/// Error code of a write into the entry of a vault somebody else owns: it would be sealed under the wrong master key.
pub const KEY_ENTRY_NOT_YOURS: &str = "key_entry_not_yours";

/// The `key_entry_not_yours` refusal.
pub fn key_entry_not_yours() -> crate::error::PassError {
    crate::error::PassError::Auth(KEY_ENTRY_NOT_YOURS.into())
}

/// Error code when an own entry could not be stored in its own envelope, and nothing says why.
pub const KEY_ENTRY_OPEN: &str = "key_entry_open";

/// The `key_entry_open` refusal.
pub fn key_entry_open() -> crate::error::PassError {
    crate::error::PassError::Auth(KEY_ENTRY_OPEN.into())
}

/// Error code of a refused move of an item with attachments: the files live under the item in its own vault and
/// the server deletes them with it.
pub const ITEM_HAS_ATTACHMENTS: &str = "item_has_attachments";

/// The `item_has_attachments` refusal.
pub fn item_has_attachments() -> crate::error::PassError {
    crate::error::PassError::Auth(ITEM_HAS_ATTACHMENTS.into())
}

const F_WORDS: &str = "Master key";
/// Hidden field of the key entry with 12 words it held before, which open another master key: they may be the only copy
/// (Go offline that deletes the account's vaults, and then this vault's own words are written). One field for each.
pub const EARLIER_WORDS: &str = "Earlier master key";
pub(crate) const F_EMAIL: &str = "Email";
pub(crate) const F_PASSWORD: &str = "Password";
pub(crate) const F_API: &str = "API base";
pub(crate) const F_USER: &str = "User ID";
const F_CREATED: &str = "Created";

/// The key entry's fields in their order, with their kinds.
const KEY_FIELDS: [(&str, FieldKind); 6] = [
    (F_WORDS, FieldKind::Hidden),
    (F_EMAIL, FieldKind::Email),
    (F_PASSWORD, FieldKind::Hidden),
    (F_API, FieldKind::Url),
    (F_USER, FieldKind::Text),
    (F_CREATED, FieldKind::Text),
];

impl Item {
    /// The key entry ("Beebeeb Pass", `ItemType::Account`): it never leaves through a share, a Send link, a member
    /// invite or a plaintext export. The mark counts on any type: an old client may have changed the type.
    pub fn is_key_entry(&self) -> bool {
        self.item_type == ItemType::Account
            || self.extra.get(ACCOUNT_MARK) == Some(&serde_json::Value::Bool(true))
    }

    fn field_value(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.value.as_str())
            .filter(|v| !v.is_empty())
    }

    /// The secret of the item's first one-time code: its own, else the first field of the kind code, also in a section.
    pub fn first_code(&self) -> Option<&str> {
        if let Some(t) = self.totp.as_deref().filter(|v| !v.trim().is_empty()) {
            return Some(t);
        }
        let ok = |f: &&Field| f.kind == FieldKind::Otp && !f.value.trim().is_empty();
        self.fields
            .iter()
            .find(ok)
            .or_else(|| self.sections.iter().flat_map(|s| s.fields.iter()).find(ok))
            .map(|f| f.value.as_str())
    }

    /// It holds a passkey, or came in as one from another app.
    pub fn has_passkey(&self) -> bool {
        !self.passkeys.is_empty() || self.item_type == ItemType::Passkey
    }
}

/// The 12 words as the key entry stores them: core's normalisation (trim, lowercase, single spaces).
pub fn normalize_words(words: &str) -> zeroize::Zeroizing<String> {
    beebeeb_core::recovery::normalize_phrase(words)
}

/// Whether these are the 12 words of a master key (normalised, checksum too). Quick: no key is derived.
pub(crate) fn is_phrase(words: &str) -> bool {
    beebeeb_core::recovery::phrase_is_complete(words)
        && bip39::Mnemonic::parse_in_normalized(bip39::Language::English, words).is_ok()
}

/// The value of a words field as the entry keeps and compares it: 12 words normalised, anything else as it was typed.
pub(crate) fn kept_words(value: &str) -> zeroize::Zeroizing<String> {
    let words = normalize_words(value);
    if is_phrase(&words) {
        words
    } else {
        zeroize::Zeroizing::new(value.to_string())
    }
}

/// What a write into the key entry sets. `None` keeps the field as it is, with one exception: a
/// password goes when the entry moves to another account (see [`merge_key_entry`]).
#[derive(Default, Clone, Copy)]
pub struct KeyEntryUpdate<'a> {
    /// The 12 words, already proven to open the vault's master key (stored normalised).
    pub words: Option<&'a str>,
    pub email: Option<&'a str>,
    pub password: Option<&'a str>,
    pub api_base: Option<&'a str>,
    pub user_id: Option<&'a str>,
}

impl<'a> KeyEntryUpdate<'a> {
    /// The account fields of a c2 entry (the password only when it has one).
    pub fn account(e: &'a AccountEntry) -> Self {
        Self {
            words: None,
            email: Some(&e.email),
            password: e.password.as_deref(),
            api_base: Some(&e.api_base),
            user_id: Some(&e.user_id),
        }
    }
}

/// Sets `name` to `value` in the key entry, inserting a missing field at its place in [`KEY_FIELDS`]; `true` if the
/// item changed. An existing field keeps its id (rename and reorder merge on the id).
fn set_key_field(item: &mut Item, name: &str, value: &str) -> bool {
    if let Some(f) = item.fields.iter_mut().find(|f| f.name == name) {
        if f.value == value {
            return false;
        }
        f.value = value.to_string();
        return true;
    }
    let rank = |n: &str| KEY_FIELDS.iter().position(|(k, _)| *k == n);
    let me = rank(name).unwrap_or(KEY_FIELDS.len());
    let at = item
        .fields
        .iter()
        .position(|f| rank(&f.name).is_some_and(|r| r > me))
        .unwrap_or(item.fields.len());
    let kind = KEY_FIELDS
        .iter()
        .find(|(k, _)| *k == name)
        .map(|(_, k)| *k)
        .unwrap_or(FieldKind::Text);
    item.fields.insert(at, Field::new(name, kind, value));
    true
}

/// Whether `up` names another account than the entry does: by user id, or by email when either has no user id.
fn is_other_account(item: &Item, up: &KeyEntryUpdate<'_>) -> bool {
    let differs = |old: Option<&str>, new: Option<&str>| {
        let new = new.map(str::trim).filter(|v| !v.is_empty());
        Some(!old?.trim().eq_ignore_ascii_case(new?))
    };
    differs(item.field_value(F_USER), up.user_id)
        .or_else(|| differs(item.field_value(F_EMAIL), up.email))
        .unwrap_or(false)
}

/// Writes `up` into a key entry (or a c2 account entry, which this retitles): the title becomes "Beebeeb Pass",
/// a missing "Created" is added, each `Some` field is set. Words are never removed: other ones that were there stay as
/// [`EARLIER_WORDS`]. A saved password is
/// removed when `up` is for another account: it opens the earlier one. `true` if anything changed; then `updated`
/// is `now_ms`.
pub fn merge_key_entry(item: &mut Item, up: &KeyEntryUpdate<'_>, now_ms: i64) -> bool {
    let mut changed = false;
    if item.item_type != ItemType::Account {
        item.item_type = ItemType::Account;
        changed = true;
    }
    if item.title != KEY_ENTRY_TITLE {
        item.title = KEY_ENTRY_TITLE.to_string();
        changed = true;
    }
    if let Some(w) = up.words {
        let w = normalize_words(w);
        if !w.is_empty() {
            let old = item.field_value(F_WORDS).map(kept_words);
            changed |= set_key_field(item, F_WORDS, &w);
            changed |= old.is_some_and(|old| add_earlier_words(item, &old));
        }
    }
    // Before the account fields below replace the ones this compares with.
    if is_other_account(item, up) {
        let before = item.fields.len();
        item.fields.retain(|f| f.name != F_PASSWORD);
        changed |= item.fields.len() != before;
    }
    for (name, v) in [
        (F_EMAIL, up.email.map(|e| e.trim().to_lowercase())),
        (F_PASSWORD, up.password.map(str::to_string)),
        (F_API, up.api_base.map(str::to_string)),
        (F_USER, up.user_id.map(str::to_string)),
    ] {
        if let Some(v) = v.filter(|v| !v.is_empty()) {
            changed |= set_key_field(item, name, &v);
        }
    }
    if item.field_value(F_CREATED).is_none() {
        let created = item.created.to_string();
        changed |= set_key_field(item, F_CREATED, &created);
    }
    if changed {
        item.updated = now_ms;
    }
    changed
}

/// A new key entry made at `now_ms` holding `up`.
pub fn new_key_entry(up: &KeyEntryUpdate<'_>, now_ms: i64) -> Item {
    let mut it = Item::new(ItemType::Account, KEY_ENTRY_TITLE, now_ms);
    merge_key_entry(&mut it, up, now_ms);
    it.updated = now_ms;
    it
}

/// What a key entry holds, without its secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEntrySummary {
    pub has_words: bool,
    pub has_account: bool,
    /// It has no "Master key", but a block that this master key does not open.
    pub locked: bool,
    /// Unix ms the entry was made.
    pub created_ms: i64,
}

impl KeyEntrySummary {
    /// `None` for any other item type.
    pub fn of(item: &Item) -> Option<Self> {
        if !item.is_key_entry() {
            return None;
        }
        Some(Self {
            has_words: item.field_value(F_WORDS).is_some(),
            has_account: item.field_value(F_EMAIL).is_some(),
            locked: item.field_value(F_WORDS).is_none()
                && !crate::entry_seal::blocks(item).is_empty(),
            created_ms: item
                .field_value(F_CREATED)
                .and_then(|c| c.parse().ok())
                .unwrap_or(item.created),
        })
    }
}

/// The words a key entry holds (normalised), if any.
pub fn key_entry_words(item: &Item) -> Option<zeroize::Zeroizing<String>> {
    item.is_key_entry()
        .then(|| item.field_value(F_WORDS))
        .flatten()
        .map(|w| zeroize::Zeroizing::new(w.to_string()))
}

/// The user id and the email of the account the entry names, where it has them.
pub(crate) fn key_entry_identity(item: &Item) -> (Option<&str>, Option<&str>) {
    (item.field_value(F_USER), item.field_value(F_EMAIL))
}

/// A field that Pass itself writes into the entry.
pub(crate) fn is_key_entry_field(name: &str) -> bool {
    name == EARLIER_WORDS || KEY_FIELDS.iter().any(|(k, _)| *k == name)
}

/// How many fields are called "Master key" and hold something: more than one only after a merge of two apps' edits.
pub(crate) fn count_own_words(item: &Item) -> usize {
    let own = |f: &&Field| f.name == F_WORDS && !f.value.is_empty();
    item.fields.iter().filter(own).count()
}

/// Every 12 words the key entry holds (as [`kept_words`] gives them): its own first, then [`EARLIER_WORDS`].
pub fn all_key_entry_words(item: &Item) -> Vec<zeroize::Zeroizing<String>> {
    let named = |n: &'static str| item.fields.iter().filter(move |f| f.name == n);
    named(F_WORDS)
        .chain(named(EARLIER_WORDS))
        .map(|f| kept_words(&f.value))
        .filter(|w| !w.trim().is_empty())
        .collect()
}

/// Keeps `words` in the key entry as [`EARLIER_WORDS`], unless it holds them already; `true` if the item changed.
pub fn add_earlier_words(item: &mut Item, words: &str) -> bool {
    let words = kept_words(words);
    if words.trim().is_empty() || all_key_entry_words(item).contains(&words) {
        return false;
    }
    let after = |f: &Field| f.name == F_WORDS || f.name == EARLIER_WORDS;
    let at = item.fields.iter().rposition(after).map_or(0, |i| i + 1);
    let field = Field::new(EARLIER_WORDS, FieldKind::Hidden, words.as_str());
    item.fields.insert(at, field);
    true
}

/// Makes `own` the words of the key entry and `earlier` its only earlier ones. Words that were there keep their field id and what
/// was set on the field, so the same call gives the same item every time.
pub fn set_key_entry_words(
    item: &mut Item,
    own: Option<&str>,
    earlier: &[zeroize::Zeroizing<String>],
) {
    let is_words = |f: &Field| f.name == F_WORDS || f.name == EARLIER_WORDS;
    let (old, rest) = std::mem::take(&mut item.fields)
        .into_iter()
        .partition::<Vec<_>, _>(is_words);
    item.fields = rest;
    if let Some(own) = own {
        set_key_field(item, F_WORDS, &kept_words(own));
    }
    for w in earlier {
        add_earlier_words(item, w);
    }
    for f in item.fields.iter_mut().filter(|f| is_words(f)) {
        let same = |o: &&Field| kept_words(&o.value).as_str() == f.value;
        if let Some(o) = old.iter().find(same) {
            f.id.clone_from(&o.id);
            f.requestable = o.requestable;
        }
    }
}

/// The account part of the key entry (epic Interfaces "Key entry", an `ItemType::Account` item titled "Beebeeb
/// Pass"): who the account is, so a local vault can sync later. One key entry per vault root; it holds the 12
/// words ("Master key") and, with an account, these fields. A local vault's entry has words only and is not an
/// `AccountEntry` (`from_item` answers only for entries with the account fields). Never a session token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountEntry {
    pub email: String,
    pub api_base: String,
    pub user_id: String,
    pub created_ms: i64,
    pub password: Option<String>,
}

impl AccountEntry {
    /// A key entry with these account fields and no words.
    pub fn to_item(&self) -> Item {
        new_key_entry(&KeyEntryUpdate::account(self), self.created_ms)
    }

    /// `None` for any other item type or an entry missing an account field.
    pub fn from_item(item: &Item) -> Option<Self> {
        if item.item_type != ItemType::Account {
            return None;
        }
        let get = |n: &str| {
            item.fields
                .iter()
                .find(|f| f.name == n)
                .map(|f| f.value.clone())
        };
        Some(Self {
            email: get(F_EMAIL)?,
            api_base: get(F_API)?,
            user_id: get(F_USER)?,
            created_ms: get(F_CREATED)?.parse().ok()?,
            password: get(F_PASSWORD),
        })
    }
}

/// Vault metadata, sealed with the vault key under the vault-meta AAD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultMeta {
    pub name: String,
    #[serde(default)]
    pub icon: String,
    /// One of the 8 vault colour tokens (empty = default).
    #[serde(default)]
    pub color: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_with_one_id_open_apart() {
        let json = r#"{
            "v": 2,
            "type": "login",
            "title": "Site",
            "fields": [
                {"id": "f1", "name": "Member no", "kind": "text", "value": "12"},
                {"id": "f1", "name": "Member number", "kind": "text", "value": "13"},
                {"id": "f1", "name": "Old membership", "kind": "text", "value": "11"},
                {"id": "f1-2", "name": "Since", "kind": "text", "value": "2020"}
            ],
            "created": 1,
            "updated": 2
        }"#;
        let item: Item = serde_json::from_str(json).unwrap();
        let ids: Vec<&str> = item.fields.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["f1", "f1-3", "f1-4", "f1-2"]);
        assert_eq!(item.fields[0].value, "12");
        assert_eq!(item.fields[1].value, "13");
        // Written and read again: the same item.
        let written = serde_json::to_string(&item).unwrap();
        let again: Item = serde_json::from_str(&written).unwrap();
        assert_eq!(again, item);
        // The same JSON twice gives equal items.
        let twice: Item = serde_json::from_str(json).unwrap();
        assert_eq!(twice, item);
    }

    #[test]
    fn sections_with_one_id_open_apart_and_their_fields_too() {
        let json = r#"{
            "v": 2,
            "type": "note",
            "title": "Note",
            "sections": [
                {"id": "s1", "name": "Work", "fields": [
                    {"id": "f1", "name": "A", "kind": "text", "value": "1"},
                    {"id": "f1", "name": "B", "kind": "text", "value": "2"}
                ]},
                {"id": "s1", "name": "Home", "fields": [
                    {"id": "f1", "name": "C", "kind": "text", "value": "3"},
                    {"id": "f1", "name": "D", "kind": "text", "value": "4"}
                ]}
            ],
            "fields": [
                {"id": "f1", "name": "E", "kind": "text", "value": "5"}
            ],
            "created": 1,
            "updated": 2
        }"#;
        let item: Item = serde_json::from_str(json).unwrap();
        assert_eq!(item.fields[0].id, "f1");
        assert_eq!(item.sections[0].id, "s1");
        assert_eq!(item.sections[1].id, "s1-2");
        let ids = |s: &Section| -> Vec<String> {
            s.fields.iter().map(|f| f.id.clone()).collect()
        };
        assert_eq!(ids(&item.sections[0]), ["f1", "f1-2"]);
        assert_eq!(ids(&item.sections[1]), ["f1", "f1-2"]);
        let again: Item =
            serde_json::from_str(&serde_json::to_string(&item).unwrap()).unwrap();
        assert_eq!(again, item);
    }

    #[test]
    fn first_code_takes_the_own_else_the_code_field() {
        let mut item = Item::new(ItemType::Login, "Site", 1);
        assert_eq!(item.first_code(), None);
        item.fields.push(Field::new("Backup", FieldKind::Otp, "  "));
        assert_eq!(item.first_code(), None);
        item.sections.push(Section {
            id: "s1".into(),
            name: "Work".into(),
            fields: vec![Field::new("Work code", FieldKind::Otp, "otpauth://totp/w?secret=W")],
        });
        assert_eq!(item.first_code(), Some("otpauth://totp/w?secret=W"));
        item.totp = Some("otpauth://totp/s?secret=S".into());
        assert_eq!(item.first_code(), Some("otpauth://totp/s?secret=S"));
        item.totp = Some(" ".into());
        assert_eq!(item.first_code(), Some("otpauth://totp/w?secret=W"));
        item.fields.push(Field::new("Own", FieldKind::Otp, "otpauth://totp/o?secret=O"));
        assert_eq!(item.first_code(), Some("otpauth://totp/o?secret=O"));
        assert!(!item.has_passkey());
        item.item_type = ItemType::Passkey;
        assert!(item.has_passkey());
    }
}
