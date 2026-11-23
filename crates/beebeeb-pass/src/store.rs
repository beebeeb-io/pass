//! On-device store (po-04). Interfaces only, except `MemoryBackend`, which works.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use uuid::Uuid;

use crate::api::*;
use crate::error::{PassError, TransportError};

#[allow(async_fn_in_trait)]
pub trait LocalBackend {
    async fn read(&self, name: &str) -> Result<Option<Vec<u8>>, PassError>;
    async fn write(&self, name: &str, bytes: &[u8]) -> Result<(), PassError>; // atomic replace
    async fn remove(&self, name: &str) -> Result<(), PassError>; // absent = Ok
    async fn list(&self, prefix: &str) -> Result<Vec<String>, PassError>;
}

pub const STORE_FILE: &str = "store.json";
pub const ATT_PREFIX: &str = "att/";
pub const HISTORY_KEEP: usize = 20;

#[derive(Clone, Default)]
pub struct MemoryBackend(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

impl MemoryBackend {
    fn map(&self) -> Result<std::sync::MutexGuard<'_, BTreeMap<String, Vec<u8>>>, PassError> {
        self.0
            .lock()
            .map_err(|_| PassError::Cache("memory backend poisoned".into()))
    }
}

impl LocalBackend for MemoryBackend {
    async fn read(&self, name: &str) -> Result<Option<Vec<u8>>, PassError> {
        Ok(self.map()?.get(name).cloned())
    }
    async fn write(&self, name: &str, bytes: &[u8]) -> Result<(), PassError> {
        self.map()?.insert(name.to_string(), bytes.to_vec());
        Ok(())
    }
    async fn remove(&self, name: &str) -> Result<(), PassError> {
        self.map()?.remove(name);
        Ok(())
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, PassError> {
        Ok(self
            .map()?
            .keys()
            .filter(|k| k.starts_with(prefix))
            .cloned()
            .collect())
    }
}

pub struct LocalTransport<B: LocalBackend> {
    backend: B,
}

fn nyb() -> PassError {
    PassError::Format("not built yet".into())
}

impl<B: LocalBackend> LocalTransport<B> {
    pub async fn open(_backend: B) -> Result<Self, PassError> {
        Err(nyb())
    }
    pub fn backend(&self) -> &B {
        &self.backend
    }
    pub fn stored_ciphertext(&self, _vault_id: &Uuid, _item_id: &Uuid) -> Option<Vec<u8>> {
        None
    }
    pub fn vault_ids(&self) -> Vec<Uuid> {
        Vec::new()
    }
    /// Removes the store and `att/*`, never `root.json`.
    pub async fn wipe(&self) -> Result<(), PassError> {
        Err(nyb())
    }
}

fn unsupported() -> TransportError {
    TransportError::Http {
        status: 501,
        body: "not built yet".into(),
    }
}

impl<B: LocalBackend> PassTransport for LocalTransport<B> {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        Err(unsupported())
    }
    async fn create_vault(&self, _: &CreateVault) -> Result<u64, TransportError> {
        Err(unsupported())
    }
    async fn update_vault(&self, _: &Uuid, _: &UpdateVault) -> Result<u64, TransportError> {
        Err(unsupported())
    }
    async fn list_items(&self, _: &Uuid, _: u64) -> Result<ItemsResponse, TransportError> {
        Err(unsupported())
    }
    async fn put_item(&self, _: &Uuid, _: &Uuid, _: &PutItem) -> Result<u64, TransportError> {
        Err(unsupported())
    }
    async fn delete_item(&self, _: &Uuid, _: &Uuid, _: u64) -> Result<u64, TransportError> {
        Err(unsupported())
    }
}
