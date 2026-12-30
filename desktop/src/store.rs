//! What the screens show: the opened vault. Keys never leave the session (`session`); this holds plaintext only
//! while unlocked and is dropped on lock.

use beebeeb_pass::api::Role;
use beebeeb_pass::model::{Item, ItemType};
use uuid::Uuid;

/// An opened vault: the plaintext the screens show. Items are sorted by title.
#[derive(Clone)]
pub struct OpenVault {
    pub name: String,
    pub vault_id: Uuid,
    pub items: Vec<(Uuid, Item)>,
    /// False when this is the last synced copy read from disk and the server could not be reached.
    pub online: bool,
    /// Shown from the copy; the answer of the server is on its way.
    pub behind: bool,
    /// Unix ms of the last successful sync (from the crate snapshot); 0 = never. Shown as "last synced" offline.
    pub last_synced: u64,
    /// There is no vault to show, and Travel mode is not why.
    pub nothing: bool,
    /// Somebody else's vault: the Beebeeb Pass entry in it is theirs.
    pub received: bool,
    /// What this account may do in it.
    pub role: Role,
}

impl OpenVault {
    pub fn new(name: String, vault_id: Uuid, mut items: Vec<(Uuid, Item)>, online: bool) -> Self {
        items.sort_by_key(|(_, item)| item.title.to_lowercase());
        Self {
            name,
            vault_id,
            items,
            online,
            behind: false,
            last_synced: 0,
            nothing: false,
            received: false,
            role: Role::Owner,
        }
    }

    /// Nothing to show: the account has no vault listed and the plan does not let one be made.
    pub fn nothing() -> Self {
        Self {
            name: "Personal".into(),
            vault_id: Uuid::nil(),
            items: Vec::new(),
            online: false,
            behind: false,
            last_synced: 0,
            nothing: true,
            received: false,
            role: Role::Owner,
        }
    }

    /// Somebody else's vault that this account may only look at.
    pub fn only_look(&self) -> bool {
        self.role == Role::Viewer
    }

    /// Whether this account decides who else gets in.
    pub fn may_share(&self) -> bool {
        matches!(self.role, Role::Owner | Role::Manager)
    }

    pub fn synced(mut self, unix_ms: u64) -> Self {
        self.last_synced = unix_ms;
        self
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
