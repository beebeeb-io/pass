//! Importers that turn other password managers' exports into Beebeeb Pass items.
//!
//! Pure functions over bytes: no I/O, no network. Nothing here logs or prints item content.
//! Entries that cannot be represented are reported in [`Preview::skipped`] with a reason, never
//! dropped silently.

mod bitwarden;
mod chrome;
mod onepassword;
mod time;

use std::collections::BTreeMap;

use beebeeb_pass::model::{Field, FieldKind, Item, ItemType};

pub use bitwarden::import_bitwarden_json;
pub use chrome::import_chrome_csv;
pub use onepassword::{import_1pux, import_1pux_data, import_1password_csv};

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("not a valid {0} export: {1}")]
    Format(&'static str, String),
    #[error("encrypted exports are not supported; export unencrypted")]
    Encrypted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// Title of the skipped entry (may be empty), or `row N` for csv rows without a title.
    pub label: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preview {
    pub login: usize,
    pub note: usize,
    pub card: usize,
    pub identity: usize,
    pub skipped: Vec<Skipped>,
}

impl Preview {
    pub fn total(&self) -> usize {
        self.login + self.note + self.card + self.identity
    }

    pub fn counts(&self) -> BTreeMap<&'static str, usize> {
        BTreeMap::from([
            ("login", self.login),
            ("note", self.note),
            ("card", self.card),
            ("identity", self.identity),
        ])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    pub items: Vec<Item>,
    pub preview: Preview,
}

#[derive(Default)]
pub(crate) struct Builder {
    items: Vec<Item>,
    preview: Preview,
}

impl Builder {
    pub fn push(&mut self, item: Item) {
        match item.item_type {
            ItemType::Login => self.preview.login += 1,
            ItemType::Note => self.preview.note += 1,
            ItemType::Card => self.preview.card += 1,
            ItemType::Identity => self.preview.identity += 1,
        }
        self.items.push(item);
    }

    pub fn skip(&mut self, label: impl Into<String>, reason: impl Into<String>) {
        self.preview.skipped.push(Skipped { label: label.into(), reason: reason.into() });
    }

    pub fn finish(self) -> Import {
        Import { items: self.items, preview: self.preview }
    }
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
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
    });
}

pub(crate) fn add_url(item: &mut Item, url: &str) {
    let url = url.trim();
    if !url.is_empty() && !item.urls.iter().any(|u| u == url) {
        item.urls.push(url.to_string());
    }
}
