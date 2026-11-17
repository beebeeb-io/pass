//! The local vault this scaffold opens: sealed with `beebeeb-pass` envelopes only (no sync, no server).
//!
//! The password goes through core's `derive_master_key`, then `derive_product_key(master, Pass)` is the vault
//! root that wraps the vault key; items and the vault name are sealed under that key. A wrong password fails
//! the unwrap, so unlock is decided by the envelope and by nothing else.

use beebeeb_core::kdf::derive_master_key;
use beebeeb_core::product_keys::{Product, derive_product_key};
use beebeeb_pass::PassError;
use beebeeb_pass::envelope::{
    VaultKey, decrypt_item, decrypt_vault_meta, encrypt_item, encrypt_vault_meta, unwrap_vault_key, wrap_vault_key,
};
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, VaultMeta};
use uuid::Uuid;

#[derive(Debug, PartialEq, Eq)]
pub enum UnlockError {
    /// The password does not open the vault key.
    WrongPassword,
    /// The password could not be turned into a key, or the vault is damaged.
    Failed,
}

/// What is kept on disk (here: in memory): ciphertext only.
#[derive(Clone)]
pub struct SealedVault {
    salt: [u8; 16],
    vault_id: Uuid,
    wrapped_key: Vec<u8>,
    meta: Vec<u8>,
    items: Vec<(Uuid, Vec<u8>)>,
}

/// An opened vault: the plaintext the screens show. Items are sorted by title.
pub struct OpenVault {
    pub name: String,
    pub items: Vec<(Uuid, Item)>,
    /// The vault key, held while unlocked so edits can be sealed; wiped on drop (lock).
    pub key: VaultKey,
    pub vault_id: Uuid,
}

impl OpenVault {
    fn sort(&mut self) {
        self.items.sort_by_key(|(_, item)| item.title.to_lowercase());
    }

    /// Add or replace an item, sealing it into `sealed` first; the plaintext list follows only on success.
    pub fn put(&mut self, sealed: &mut SealedVault, id: Uuid, item: Item) -> Result<(), PassError> {
        let env = encrypt_item(&self.key, &self.vault_id, &id, &item)?;
        match sealed.items.iter_mut().find(|(i, _)| *i == id) {
            Some(slot) => slot.1 = env,
            None => sealed.items.push((id, env)),
        }
        match self.items.iter_mut().find(|(i, _)| *i == id) {
            Some(slot) => slot.1 = item,
            None => self.items.push((id, item)),
        }
        self.sort();
        Ok(())
    }

    pub fn delete(&mut self, sealed: &mut SealedVault, id: Uuid) {
        sealed.items.retain(|(i, _)| *i != id);
        self.items.retain(|(i, _)| *i != id);
    }
}

fn pass_root(password: &str, salt: &[u8]) -> Result<beebeeb_core::product_keys::ProductKey, PassError> {
    let master = derive_master_key(password, salt).map_err(|_| PassError::Decrypt)?;
    derive_product_key(&master, Product::Pass).map_err(|_| PassError::Decrypt)
}

impl SealedVault {
    /// A new vault holding `items`, sealed under `password`.
    pub fn create(password: &str, name: &str, items: Vec<Item>) -> Result<Self, PassError> {
        let mut salt = [0u8; 16];
        salt[..].copy_from_slice(&Uuid::new_v4().into_bytes());
        let vault_id = Uuid::new_v4();
        let key = VaultKey::generate();
        let root = pass_root(password, &salt)?;
        let wrapped_key = wrap_vault_key(&root, &vault_id, &key)?;
        let meta = encrypt_vault_meta(&key, &vault_id, &VaultMeta { name: name.into(), icon: String::new() })?;
        let mut sealed = Vec::new();
        for item in &items {
            let id = Uuid::new_v4();
            sealed.push((id, encrypt_item(&key, &vault_id, &id, item)?));
        }
        Ok(Self { salt, vault_id, wrapped_key, meta, items: sealed })
    }

    pub fn unlock(&self, password: &str) -> Result<OpenVault, UnlockError> {
        let root = pass_root(password, &self.salt).map_err(|_| UnlockError::Failed)?;
        let key = unwrap_vault_key(&root, &self.vault_id, &self.wrapped_key).map_err(|e| match e {
            PassError::Decrypt => UnlockError::WrongPassword,
            _ => UnlockError::Failed,
        })?;
        let meta = decrypt_vault_meta(&key, &self.vault_id, &self.meta).map_err(|_| UnlockError::Failed)?;
        let mut items = Vec::new();
        for (id, env) in &self.items {
            let item = decrypt_item(&key, &self.vault_id, id, env).map_err(|_| UnlockError::Failed)?;
            items.push((*id, item));
        }
        let mut open = OpenVault { name: meta.name, items, key, vault_id: self.vault_id };
        open.sort();
        Ok(open)
    }
}

fn field(name: &str, kind: FieldKind, value: &str) -> Field {
    Field { id: Uuid::new_v4().to_string(), name: name.into(), kind, value: value.into() }
}

/// The sample items a fresh scaffold vault holds, until sync brings the person's own.
pub fn sample_items(now_ms: i64) -> Vec<Item> {
    let mut github = Item::new(ItemType::Login, "GitHub", now_ms);
    github.fields = vec![
        field("Username", FieldKind::Text, "guus@beebeeb.io"),
        field("Password", FieldKind::Hidden, "correct-horse-battery-staple"),
    ];
    github.urls = vec!["https://github.com".into()];
    github.totp = Some("otpauth://totp/GitHub".into());
    let mut hetzner = Item::new(ItemType::Login, "Hetzner Cloud", now_ms);
    hetzner.fields = vec![
        field("Username", FieldKind::Text, "ops@initlabs.nl"),
        field("Password", FieldKind::Hidden, "tr0ub4dor&3-xkcd-936"),
    ];
    hetzner.urls = vec!["https://console.hetzner.cloud".into()];
    let mut note = Item::new(ItemType::Note, "Server room door code", now_ms);
    note.notes = "Rack 4, left door. Rotate every quarter.".into();
    let mut card = Item::new(ItemType::Card, "Company card", now_ms);
    card.fields = vec![
        field("Cardholder", FieldKind::Text, "Initlabs B.V."),
        field("Number", FieldKind::Hidden, "4111 1111 1111 1111"),
        field("Expiry", FieldKind::Text, "08/29"),
    ];
    let mut ident = Item::new(ItemType::Identity, "Guus", now_ms);
    ident.fields = vec![field("Email", FieldKind::Email, "guus@beebeeb.io"), field("Phone", FieldKind::Phone, "+31 20 000 0000")];
    vec![github, hetzner, note, card, ident]
}

pub fn type_name(t: ItemType) -> &'static str {
    match t {
        ItemType::Login => "Login",
        ItemType::Note => "Secure note",
        ItemType::Card => "Card",
        ItemType::Identity => "Identity",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_password_opens_and_wrong_one_is_refused() {
        let vault = SealedVault::create("pw-one", "Personal", sample_items(1)).unwrap();
        let open = vault.unlock("pw-one").unwrap();
        assert_eq!(open.name, "Personal");
        assert_eq!(open.items.len(), 5);
        assert_eq!(open.items[0].1.title, "Company card");
        assert_eq!(vault.unlock("pw-two").err(), Some(UnlockError::WrongPassword));
    }

    #[test]
    fn put_and_delete_survive_a_relock() {
        let mut vault = SealedVault::create("pw", "Personal", sample_items(1)).unwrap();
        let mut open = vault.unlock("pw").unwrap();
        let id = Uuid::new_v4();
        open.put(&mut vault, id, Item::new(ItemType::Note, "Added", 2)).unwrap();
        let gone = open.items.iter().find(|(_, i)| i.title == "Company card").unwrap().0;
        open.delete(&mut vault, gone);
        let again = vault.unlock("pw").unwrap();
        assert_eq!(again.items.len(), 5);
        assert!(again.items.iter().any(|(i, it)| *i == id && it.title == "Added"));
        assert!(again.items.iter().all(|(i, _)| *i != gone));
    }
}
