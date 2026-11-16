//! Item and vault metadata plaintext. Core-only: the server never sees these.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemType {
    Login,
    Note,
    Card,
    Identity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    Text,
    Hidden,
    Url,
    Email,
    Phone,
    Date,
    Otp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    /// Stable id (UUIDv4 string) so rename and reorder merge cleanly.
    pub id: String,
    pub name: String,
    pub kind: FieldKind,
    pub value: String,
}

/// `{type, title, fields, urls, totp?, notes, created, updated}`; timestamps are unix milliseconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    #[serde(rename = "type")]
    pub item_type: ItemType,
    pub title: String,
    #[serde(default)]
    pub fields: Vec<Field>,
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp: Option<String>,
    #[serde(default)]
    pub notes: String,
    pub created: i64,
    pub updated: i64,
}

impl Item {
    pub fn new(item_type: ItemType, title: impl Into<String>, now_ms: i64) -> Self {
        Self {
            item_type,
            title: title.into(),
            fields: vec![],
            urls: vec![],
            totp: None,
            notes: String::new(),
            created: now_ms,
            updated: now_ms,
        }
    }
}

/// Vault metadata, sealed with the vault key under the vault-meta AAD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultMeta {
    pub name: String,
    #[serde(default)]
    pub icon: String,
}
