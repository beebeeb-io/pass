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
        Item {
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
        }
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

/// The account entry of a local vault (an `ItemType::Account` item, wire "account"): who the account is, so a
/// local vault can sync later. Decision: one entry per account, kept in the vault that was open when the account
/// was made (newest `created_ms` wins if a merge ever leaves two). It never holds the master key, the words or
/// a session token; `password` is set only when Pass generated the account password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountEntry {
    pub email: String,
    pub api_base: String,
    pub user_id: String,
    pub created_ms: i64,
    pub password: Option<String>,
}

const F_EMAIL: &str = "Email";
const F_API: &str = "API base";
const F_USER: &str = "User ID";
const F_CREATED: &str = "Created";
const F_PASSWORD: &str = "Password";

impl AccountEntry {
    pub fn to_item(&self) -> Item {
        let mut it = Item::new(ItemType::Account, self.email.clone(), self.created_ms);
        it.fields = vec![
            Field::new(F_EMAIL, FieldKind::Email, self.email.clone()),
            Field::new(F_API, FieldKind::Url, self.api_base.clone()),
            Field::new(F_USER, FieldKind::Text, self.user_id.clone()),
            Field::new(F_CREATED, FieldKind::Text, self.created_ms.to_string()),
        ];
        if let Some(p) = &self.password {
            it.fields
                .push(Field::new(F_PASSWORD, FieldKind::Hidden, p.clone()));
        }
        it
    }

    /// `None` for any other item type or an entry missing a field.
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
