//! Deleting a whole vault: the owner/last-vault rules, and a delete over the offline store.

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::{Product, ProductKey, derive_product_key};
use beebeeb_pass::api::{PassTransport, Role};
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, ItemType, VaultMeta};
use beebeeb_pass::store::{LocalTransport, MemoryBackend};
use beebeeb_pass::sync::{SyncClient, VaultInfo};
use beebeeb_pass::vault_delete::{DeleteRefusal, DeleteVaultError, delete_owned_vault, may_delete};
use uuid::Uuid;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

fn root() -> ProductKey {
    derive_product_key(&MasterKey::from_bytes([7; 32]), Product::Pass).unwrap()
}

fn meta(name: &str) -> VaultMeta {
    VaultMeta {
        name: name.into(),
        icon: String::new(),
        color: String::new(),
    }
}

fn info(role: Role, revision: u64) -> VaultInfo {
    VaultInfo {
        id: Uuid::new_v4(),
        role,
        revision,
        name: "v".into(),
        icon: String::new(),
        color: String::new(),
        created_at: None,
    }
}

#[test]
fn rules() {
    let own = info(Role::Owner, 4);
    let own2 = info(Role::Owner, 9);
    let shared = info(Role::Manager, 2);
    let list = vec![own.clone(), own2.clone(), shared.clone()];
    assert_eq!(may_delete(&list, &own.id), Ok(4));
    assert_eq!(may_delete(&list, &own2.id), Ok(9));
    // Shared with me, even as manager: never mine to delete.
    assert_eq!(may_delete(&list, &shared.id), Err(DeleteRefusal::NotOwner));
    assert_eq!(
        may_delete(&list, &Uuid::new_v4()),
        Err(DeleteRefusal::NotFound)
    );
    // The only owned vault stays, however many shared vaults there are.
    let one = vec![own.clone(), shared.clone()];
    assert_eq!(may_delete(&one, &own.id), Err(DeleteRefusal::LastVault));
    assert_eq!(DeleteRefusal::LastVault.code(), "last_vault");
}

#[test]
fn delete_vault_with_items_offline() {
    block_on(async {
        let store = LocalTransport::open(MemoryBackend::default())
            .await
            .unwrap();
        let mut c = SyncClient::new(store, MemoryCache::new(), MergePolicy::LastWriterWins);
        let r = root();
        let (keep, _) = c.create_new_vault(&r, &meta("Personal")).await.unwrap();
        let (gone, _) = c.create_new_vault(&r, &meta("Old")).await.unwrap();
        for t in ["a", "b", "c"] {
            c.save_item(&gone, &Uuid::new_v4(), Item::new(ItemType::Login, t, 1))
                .await
                .unwrap();
        }
        c.save_item(&keep, &Uuid::new_v4(), Item::new(ItemType::Login, "k", 1))
            .await
            .unwrap();
        // A rename bumps the revision; the delete reads the fresh one, no conflict.
        let rev = c
            .list_vaults(&r)
            .await
            .unwrap()
            .iter()
            .find(|v| v.id == gone)
            .unwrap()
            .revision;
        c.update_vault_meta(&gone, &meta("Older"), rev)
            .await
            .unwrap();

        delete_owned_vault(&mut c, &r, &gone).await.unwrap();

        let listed = c.list_vaults(&r).await.unwrap();
        assert_eq!(listed.iter().map(|v| v.id).collect::<Vec<_>>(), vec![keep]);
        assert!(c.vault_key(&gone).is_none());
        assert!(c.cache().list_items(&gone).unwrap().is_empty());
        assert_eq!(c.cache().list_items(&keep).unwrap().len(), 1);
        assert!(c.transport().list_items(&gone, 0).await.is_err());

        // What is left is the last owned vault: refused, nothing sent.
        assert!(matches!(
            delete_owned_vault(&mut c, &r, &keep).await,
            Err(DeleteVaultError::Refused(DeleteRefusal::LastVault))
        ));
        assert!(matches!(
            delete_owned_vault(&mut c, &r, &gone).await,
            Err(DeleteVaultError::Refused(DeleteRefusal::NotFound))
        ));
        assert_eq!(c.list_vaults(&r).await.unwrap().len(), 1);
    });
}
