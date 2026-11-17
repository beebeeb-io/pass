//! What the screens show: the opened vault. Keys never leave the session (`session`); this holds plaintext only
//! while unlocked and is dropped on lock.

use beebeeb_pass::model::{Item, ItemType};
use uuid::Uuid;

/// An opened vault: the plaintext the screens show. Items are sorted by title.
pub struct OpenVault {
    pub name: String,
    pub vault_id: Uuid,
    pub items: Vec<(Uuid, Item)>,
    /// False when this is the last synced copy read from disk and the server could not be reached.
    pub online: bool,
}

impl OpenVault {
    pub fn new(name: String, vault_id: Uuid, mut items: Vec<(Uuid, Item)>, online: bool) -> Self {
        items.sort_by_key(|(_, item)| item.title.to_lowercase());
        Self { name, vault_id, items, online }
    }
}

pub fn type_name(t: ItemType) -> &'static str {
    match t {
        ItemType::Login => "Login",
        ItemType::Note => "Secure note",
        ItemType::Card => "Card",
        ItemType::Identity => "Identity",
        other => other.label(),
    }
}
