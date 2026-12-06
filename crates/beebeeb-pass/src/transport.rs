//! A transport that is either the account server or the on-device store, chosen at unlock.
use uuid::Uuid;

use crate::api::*;
use crate::error::TransportError;

pub enum AnyTransport<R, L> {
    Remote(R),
    Local(L),
}

impl<R, L> AnyTransport<R, L> {
    pub fn is_local(&self) -> bool {
        matches!(self, Self::Local(_))
    }
    pub fn local(&self) -> Option<&L> {
        match self {
            Self::Local(l) => Some(l),
            Self::Remote(_) => None,
        }
    }
    pub fn remote(&self) -> Option<&R> {
        match self {
            Self::Remote(r) => Some(r),
            Self::Local(_) => None,
        }
    }
}

macro_rules! dispatch {
    ($self:ident, $m:ident($($a:expr),*)) => {
        match $self {
            AnyTransport::Remote(t) => t.$m($($a),*).await,
            AnyTransport::Local(t) => t.$m($($a),*).await,
        }
    };
}

impl<R: PassTransport, L: PassTransport> PassTransport for AnyTransport<R, L> {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        dispatch!(self, list_vaults())
    }
    async fn create_vault(&self, body: &CreateVault) -> Result<u64, TransportError> {
        dispatch!(self, create_vault(body))
    }
    async fn update_vault(&self, v: &Uuid, body: &UpdateVault) -> Result<u64, TransportError> {
        dispatch!(self, update_vault(v, body))
    }
    async fn list_items(&self, v: &Uuid, since: u64) -> Result<ItemsResponse, TransportError> {
        dispatch!(self, list_items(v, since))
    }
    async fn put_item(&self, v: &Uuid, i: &Uuid, body: &PutItem) -> Result<u64, TransportError> {
        dispatch!(self, put_item(v, i, body))
    }
    async fn delete_item(&self, v: &Uuid, i: &Uuid, base: u64) -> Result<u64, TransportError> {
        dispatch!(self, delete_item(v, i, base))
    }
    async fn put_items_bulk(
        &self,
        v: &Uuid,
        body: &BulkRequest,
    ) -> Result<BulkResponse, TransportError> {
        dispatch!(self, put_items_bulk(v, body))
    }
    async fn delete_items_bulk(
        &self,
        v: &Uuid,
        body: &BulkDeleteRequest,
    ) -> Result<BulkDeleteResponse, TransportError> {
        dispatch!(self, delete_items_bulk(v, body))
    }
    async fn item_history(&self, v: &Uuid, i: &Uuid) -> Result<HistoryResponse, TransportError> {
        dispatch!(self, item_history(v, i))
    }
    async fn usage_get(&self, v: &Uuid) -> Result<UsageBlob, TransportError> {
        dispatch!(self, usage_get(v))
    }
    async fn usage_put(
        &self,
        v: &Uuid,
        sealed_b64: &str,
        expected_version: u64,
    ) -> Result<u64, TransportError> {
        dispatch!(self, usage_put(v, sealed_b64, expected_version))
    }
    async fn delete_vault(&self, v: &Uuid, base: u64) -> Result<(), TransportError> {
        dispatch!(self, delete_vault(v, base))
    }
    async fn attachment_create(
        &self,
        v: &Uuid,
        i: &Uuid,
        a: &str,
        size: u64,
        chunks: u32,
    ) -> Result<(), TransportError> {
        dispatch!(self, attachment_create(v, i, a, size, chunks))
    }
    async fn attachment_put_chunk(
        &self,
        v: &Uuid,
        i: &Uuid,
        a: &str,
        index: u32,
        frame: &[u8],
    ) -> Result<(), TransportError> {
        dispatch!(self, attachment_put_chunk(v, i, a, index, frame))
    }
    async fn attachment_complete(&self, v: &Uuid, i: &Uuid, a: &str) -> Result<(), TransportError> {
        dispatch!(self, attachment_complete(v, i, a))
    }
    async fn attachment_get_chunk(
        &self,
        v: &Uuid,
        i: &Uuid,
        a: &str,
        index: u32,
    ) -> Result<Vec<u8>, TransportError> {
        dispatch!(self, attachment_get_chunk(v, i, a, index))
    }
    async fn attachment_delete(&self, v: &Uuid, i: &Uuid, a: &str) -> Result<(), TransportError> {
        dispatch!(self, attachment_delete(v, i, a))
    }
}
