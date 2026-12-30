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
    /// How many items of a vault are not in Trash.
    fn count_live(&self, vault_id: &Uuid) -> Result<usize, PassError> {
        Ok(self
            .list_items(vault_id)?
            .iter()
            .filter(|(_, c)| c.item.trashed.is_none())
            .count())
    }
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
    fn count_live(&self, vault_id: &Uuid) -> Result<usize, PassError> {
        Ok(self
            .items
            .iter()
            .filter(|((v, _), c)| v == vault_id && c.item.trashed.is_none())
            .count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ItemType;

    #[test]
    fn counting_leaves_out_the_trash_and_other_vaults() {
        let (one, two) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut cache = MemoryCache::new();
        for (n, vault, trashed) in [
            (1, one, None),
            (2, one, None),
            (3, one, Some(1)),
            (4, two, None),
        ] {
            let mut item = Item::new(ItemType::Login, format!("Item {n}"), 1);
            item.trashed = trashed;
            let cached = CachedItem { revision: 1, item };
            cache.put_item(&vault, &Uuid::from_u128(n), cached).unwrap();
        }
        for (vault, live) in [(one, 2), (two, 1)] {
            let listed = cache.list_items(&vault).unwrap();
            let by_list = listed
                .iter()
                .filter(|(_, c)| c.item.trashed.is_none())
                .count();
            assert_eq!(cache.count_live(&vault).unwrap(), by_list);
            assert_eq!(by_list, live);
        }
    }
}
