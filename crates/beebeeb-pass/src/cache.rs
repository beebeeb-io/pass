//! Local cache the sync client reads and writes. The trait holds DECRYPTED items: an implementation
//! must protect them at rest (the native store seals them with a device key) and never log them.

use std::collections::HashMap;

use uuid::Uuid;

use crate::error::PassError;
use crate::model::Item;

/// An item as of its last sync, with the server revision it had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedItem {
    pub revision: u64,
    pub item: Item,
}

pub trait PassCache {
    /// Highest vault revision pulled so far (0 = never).
    fn vault_revision(&self, vault_id: &Uuid) -> Result<u64, PassError>;
    fn set_vault_revision(&mut self, vault_id: &Uuid, revision: u64) -> Result<(), PassError>;
    fn get_item(&self, vault_id: &Uuid, item_id: &Uuid) -> Result<Option<CachedItem>, PassError>;
    fn put_item(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
        item: CachedItem,
    ) -> Result<(), PassError>;
    fn remove_item(&mut self, vault_id: &Uuid, item_id: &Uuid) -> Result<(), PassError>;
    fn list_items(&self, vault_id: &Uuid) -> Result<Vec<(Uuid, CachedItem)>, PassError>;
}

#[derive(Debug, Default)]
pub struct MemoryCache {
    revisions: HashMap<Uuid, u64>,
    items: HashMap<(Uuid, Uuid), CachedItem>,
}

impl MemoryCache {
    pub fn new() -> Self {
        Self::default()
    }
}

impl PassCache for MemoryCache {
    fn vault_revision(&self, v: &Uuid) -> Result<u64, PassError> {
        Ok(self.revisions.get(v).copied().unwrap_or(0))
    }
    fn set_vault_revision(&mut self, v: &Uuid, r: u64) -> Result<(), PassError> {
        self.revisions.insert(*v, r);
        Ok(())
    }
    fn get_item(&self, v: &Uuid, i: &Uuid) -> Result<Option<CachedItem>, PassError> {
        Ok(self.items.get(&(*v, *i)).cloned())
    }
    fn put_item(&mut self, v: &Uuid, i: &Uuid, item: CachedItem) -> Result<(), PassError> {
        self.items.insert((*v, *i), item);
        Ok(())
    }
    fn remove_item(&mut self, v: &Uuid, i: &Uuid) -> Result<(), PassError> {
        self.items.remove(&(*v, *i));
        Ok(())
    }
    fn list_items(&self, v: &Uuid) -> Result<Vec<(Uuid, CachedItem)>, PassError> {
        Ok(self
            .items
            .iter()
            .filter(|((vid, _), _)| vid == v)
            .map(|((_, id), c)| (*id, c.clone()))
            .collect())
    }
}
