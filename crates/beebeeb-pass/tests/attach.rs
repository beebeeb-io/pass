//! Attachments against an in-memory server: multi-chunk round trip, swapped/truncated chunk, delete.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use beebeeb_pass::PassError;
use beebeeb_pass::TransportError;
use beebeeb_pass::api::*;
use beebeeb_pass::attach::{self, CHUNK_SIZE};
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::envelope::VaultKey;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, ItemType};
use beebeeb_pass::store::{LocalTransport, MemoryBackend};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::transport::AnyTransport;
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

#[derive(Clone, Default)]
struct Server(Rc<RefCell<Inner>>);
#[derive(Default)]
struct Inner {
    items: BTreeMap<Uuid, (u64, String)>,
    /// attachment id -> chunks
    blobs: BTreeMap<String, BTreeMap<u32, Vec<u8>>>,
    completed: Vec<String>,
    created: Vec<(String, u64, u32)>,
    fail_chunk: Option<u32>,
}

impl PassTransport for Server {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        unimplemented!()
    }
    async fn create_vault(&self, _: &CreateVault) -> Result<u64, TransportError> {
        unimplemented!()
    }
    async fn update_vault(&self, _: &Uuid, _: &UpdateVault) -> Result<u64, TransportError> {
        unimplemented!()
    }
    // Nothing changed elsewhere: uploads and deletes pull before they read the item.
    async fn list_items(&self, _: &Uuid, since: u64) -> Result<ItemsResponse, TransportError> {
        Ok(ItemsResponse {
            revision: since,
            items: vec![],
        })
    }
    async fn put_item(&self, _: &Uuid, item: &Uuid, b: &PutItem) -> Result<u64, TransportError> {
        let mut s = self.0.borrow_mut();
        let cur = s.items.get(item).map(|x| x.0).unwrap_or(0);
        if cur != b.base_revision {
            return Err(TransportError::Conflict {
                current_revision: cur,
            });
        }
        s.items.insert(*item, (cur + 1, b.ciphertext.clone()));
        Ok(cur + 1)
    }
    async fn delete_item(&self, _: &Uuid, _: &Uuid, _: u64) -> Result<u64, TransportError> {
        unimplemented!()
    }
    async fn attachment_create(
        &self,
        _: &Uuid,
        _: &Uuid,
        a: &str,
        size: u64,
        chunks: u32,
    ) -> Result<(), TransportError> {
        let mut s = self.0.borrow_mut();
        s.created.push((a.into(), size, chunks));
        s.blobs.insert(a.into(), BTreeMap::new());
        Ok(())
    }
    async fn attachment_put_chunk(
        &self,
        _: &Uuid,
        _: &Uuid,
        a: &str,
        i: u32,
        f: &[u8],
    ) -> Result<(), TransportError> {
        let mut s = self.0.borrow_mut();
        if s.fail_chunk == Some(i) {
            return Err(TransportError::Http {
                status: 500,
                body: "boom".into(),
            });
        }
        s.blobs.get_mut(a).unwrap().insert(i, f.to_vec());
        Ok(())
    }
    async fn attachment_complete(&self, _: &Uuid, _: &Uuid, a: &str) -> Result<(), TransportError> {
        self.0.borrow_mut().completed.push(a.into());
        Ok(())
    }
    async fn attachment_get_chunk(
        &self,
        _: &Uuid,
        _: &Uuid,
        a: &str,
        i: u32,
    ) -> Result<Vec<u8>, TransportError> {
        let s = self.0.borrow();
        s.blobs
            .get(a)
            .and_then(|b| b.get(&i))
            .cloned()
            .ok_or(TransportError::Http {
                status: 404,
                body: "{}".into(),
            })
    }
    async fn attachment_delete(&self, _: &Uuid, _: &Uuid, a: &str) -> Result<(), TransportError> {
        self.0.borrow_mut().blobs.remove(a);
        Ok(())
    }
}

impl HttpDriver for Server {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let mut s = self.0.borrow_mut();
        let seg: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        match (method, seg.as_slice()) {
            ("POST", ["v1", "pass", "vaults", _, "items", _, "attachments"]) => {
                let v: serde_json::Value = serde_json::from_str(&body.unwrap()).unwrap();
                s.blobs
                    .insert(v["attachment_id"].as_str().unwrap().into(), BTreeMap::new());
                Ok((200, "{}".into()))
            }
            ("POST", [.., aid, "complete"]) => {
                s.completed.push((*aid).into());
                Ok((200, "{}".into()))
            }
            ("DELETE", [.., "attachments", aid]) => Ok(if s.blobs.remove(*aid).is_some() {
                (200, "{}".into())
            } else {
                (404, "{}".into())
            }),
            ("GET", ["v1", "pass", "usage"]) => {
                Ok((200, r#"{"used_bytes":5,"quota_bytes":10}"#.into()))
            }
            _ => Ok((404, "{}".into())),
        }
    }
    async fn request_bytes(
        &self,
        method: &str,
        path: &str,
        body: Option<Vec<u8>>,
        _ct: Option<&str>,
    ) -> Result<(u16, Vec<u8>), TransportError> {
        let mut s = self.0.borrow_mut();
        let seg: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let [.., aid, "chunks", n] = seg.as_slice() else {
            return Ok((404, vec![]));
        };
        let n: u32 = n.parse().unwrap();
        match method {
            "PUT" => {
                s.blobs.get_mut(*aid).unwrap().insert(n, body.unwrap());
                Ok((200, vec![]))
            }
            "GET" => Ok(match s.blobs.get(*aid).and_then(|b| b.get(&n)) {
                Some(c) => (200, c.clone()),
                None => (404, vec![]),
            }),
            _ => Ok((405, vec![])),
        }
    }
}

struct Env {
    server: Server,
    auth: AuthSession<Server>,
    client: SyncClient<Server, MemoryCache>,
    vault: Uuid,
    item: Uuid,
}

fn env() -> Env {
    let server = Server::default();
    let auth = AuthSession::new(server.clone());
    let mut client = SyncClient::new(
        server.clone(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    let vault = Uuid::new_v4();
    let item = Uuid::new_v4();
    client.add_vault_key(vault, VaultKey::from_bytes([7u8; 32]));
    block_on(client.save_item(&vault, &item, Item::new(ItemType::Document, "Docs", 1))).unwrap();
    Env {
        server,
        auth,
        client,
        vault,
        item,
    }
}

fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 % 251) as u8).collect()
}

fn upload(
    e: &mut Env,
    bytes: &[u8],
    progress: &mut Vec<(u32, u32)>,
) -> Result<attach::Attachment, PassError> {
    block_on(attach::attach_upload(
        &e.auth,
        &mut e.client,
        &e.vault,
        &e.item,
        "a.bin",
        "application/octet-stream",
        bytes,
        &mut |d, t| progress.push((d, t)),
    ))
}

fn download(e: &mut Env, id: &str) -> Result<Vec<u8>, PassError> {
    block_on(attach::attach_download(
        &e.auth,
        &mut e.client,
        &e.vault,
        &e.item,
        id,
    ))
}

#[test]
fn multi_chunk_round_trip() {
    let mut e = env();
    let bytes = data(2 * CHUNK_SIZE + 12_345);
    let mut p = vec![];
    let att = upload(&mut e, &bytes, &mut p).unwrap();
    assert_eq!(att.chunks, 3);
    assert_eq!(att.size, bytes.len() as u64);
    assert_eq!(p, vec![(1, 3), (2, 3), (3, 3)]);
    assert!(e.server.0.borrow().completed.contains(&att.id));
    // Entry saved on the item, and the stored blob is not plaintext.
    let item = e
        .client
        .cache()
        .get_item(&e.vault, &e.item)
        .unwrap()
        .unwrap()
        .item;
    assert_eq!(item.attachments.len(), 1);
    assert_eq!(item.attachments[0].id, att.id);
    assert_ne!(
        &e.server.0.borrow().blobs[&att.id][&0][12..40],
        &bytes[..28]
    );
    assert_eq!(download(&mut e, &att.id).unwrap(), bytes);
    // Exact multiple of the chunk size, a tiny file and an empty file also round trip.
    for n in [CHUNK_SIZE, 10, 0] {
        let b = data(n);
        let a = upload(&mut e, &b, &mut vec![]).unwrap();
        assert_eq!(download(&mut e, &a.id).unwrap(), b, "size {n}");
    }
}

#[test]
fn swapped_or_truncated_chunk_fails() {
    let mut e = env();
    let bytes = data(3 * CHUNK_SIZE);
    let att = upload(&mut e, &bytes, &mut vec![]).unwrap();
    let orig = e.server.0.borrow().blobs[&att.id].clone();

    // Swap chunks 0 and 1.
    {
        let mut s = e.server.0.borrow_mut();
        let b = s.blobs.get_mut(&att.id).unwrap();
        b.insert(0, orig[&1].clone());
        b.insert(1, orig[&0].clone());
    }
    assert!(matches!(download(&mut e, &att.id), Err(PassError::Decrypt)));

    // A chunk from another attachment (different key and id).
    let other = upload(&mut e, &bytes, &mut vec![]).unwrap();
    {
        let mut s = e.server.0.borrow_mut();
        let foreign = s.blobs[&other.id][&1].clone();
        let b = s.blobs.get_mut(&att.id).unwrap();
        *b = orig.clone();
        b.insert(1, foreign);
    }
    assert!(matches!(download(&mut e, &att.id), Err(PassError::Decrypt)));

    // Server drops the last chunk: the count in the item is authoritative, the fetch of chunk 2 is a 404.
    e.server
        .0
        .borrow_mut()
        .blobs
        .get_mut(&att.id)
        .unwrap()
        .remove(&2);
    assert!(download(&mut e, &att.id).is_err());

    // Truncated: the last frame is replaced by an earlier one (right count, wrong position / last flag).
    {
        let mut s = e.server.0.borrow_mut();
        let b = s.blobs.get_mut(&att.id).unwrap();
        *b = orig.clone();
        b.insert(2, orig[&1].clone());
    }
    assert!(matches!(download(&mut e, &att.id), Err(PassError::Decrypt)));

    // A cut-off frame body.
    {
        let mut s = e.server.0.borrow_mut();
        let b = s.blobs.get_mut(&att.id).unwrap();
        *b = orig.clone();
        b.get_mut(&2).unwrap().truncate(100);
    }
    assert!(matches!(download(&mut e, &att.id), Err(PassError::Decrypt)));

    // Untouched copy still opens.
    e.server.0.borrow_mut().blobs.insert(att.id.clone(), orig);
    assert_eq!(download(&mut e, &att.id).unwrap(), bytes);
}

#[test]
fn delete_removes_entry_and_blob() {
    let mut e = env();
    let a = upload(&mut e, &data(100), &mut vec![]).unwrap();
    let b = upload(&mut e, &data(200), &mut vec![]).unwrap();
    block_on(attach::attach_delete(
        &e.auth,
        &mut e.client,
        &e.vault,
        &e.item,
        &a.id,
    ))
    .unwrap();
    let item = e
        .client
        .cache()
        .get_item(&e.vault, &e.item)
        .unwrap()
        .unwrap()
        .item;
    assert_eq!(
        item.attachments
            .iter()
            .map(|x| x.id.clone())
            .collect::<Vec<_>>(),
        vec![b.id.clone()]
    );
    assert!(!e.server.0.borrow().blobs.contains_key(&a.id));
    assert!(e.server.0.borrow().blobs.contains_key(&b.id));
    assert!(download(&mut e, &a.id).is_err());
    assert_eq!(download(&mut e, &b.id).unwrap(), data(200));
}

#[test]
fn over_100_mib_is_refused_and_usage_reads() {
    let mut e = env();
    let big = vec![0u8; attach::MAX_FILE_SIZE + 1];
    match upload(&mut e, &big, &mut vec![]) {
        Err(PassError::Limit(m)) => assert!(m.contains("100 MB")),
        other => panic!("{other:?}"),
    }
    assert!(e.server.0.borrow().blobs.is_empty());
    assert_eq!(block_on(attach::usage(&e.auth)).unwrap(), (5, 10));
}

fn fake_client() -> (Server, SyncClient<Server, MemoryCache>, Uuid, Uuid) {
    let e = env();
    (e.server, e.client, e.vault, e.item)
}

#[test]
fn transport_generic_round_trip_remove_and_failed_upload() {
    for n in [1usize, CHUNK_SIZE, 9 * 1024 * 1024] {
        let (server, mut c, v, i) = fake_client();
        let bytes = data(n);
        let att = block_on(attach::upload(
            &mut c,
            &v,
            &i,
            "a",
            "x/y",
            &bytes,
            &mut |_, _| {},
        ))
        .unwrap();
        assert_eq!(
            block_on(attach::download(&mut c, &v, &i, &att.id)).unwrap(),
            bytes
        );
        let stored: u64 = server.0.borrow().blobs[&att.id]
            .values()
            .map(|f| f.len() as u64)
            .sum();
        assert_eq!(
            server.0.borrow().created[0],
            (att.id.clone(), stored, att.chunks)
        );
        block_on(attach::remove(&mut c, &v, &i, &att.id)).unwrap();
        assert!(server.0.borrow().blobs.is_empty());
        let item = c.cache().get_item(&v, &i).unwrap().unwrap().item;
        assert!(item.attachments.is_empty());
    }
}

#[test]
fn failed_chunk_leaves_no_blob() {
    let (server, mut c, v, i) = fake_client();
    server.0.borrow_mut().fail_chunk = Some(1);
    let r = block_on(attach::upload(
        &mut c,
        &v,
        &i,
        "a",
        "x",
        &data(9 * 1024 * 1024),
        &mut |_, _| {},
    ));
    assert!(r.is_err());
    assert!(server.0.borrow().blobs.is_empty());
    let item = c.cache().get_item(&v, &i).unwrap().unwrap().item;
    assert!(item.attachments.is_empty());
}

#[test]
fn copy_frames_is_byte_identical() {
    let (a, mut ca, v, i) = fake_client();
    let b = Server::default();
    let bytes = data(9 * 1024 * 1024);
    let att = block_on(attach::upload(
        &mut ca,
        &v,
        &i,
        "a",
        "x",
        &bytes,
        &mut |_, _| {},
    ))
    .unwrap();
    let (v2, i2) = (Uuid::new_v4(), Uuid::new_v4());
    block_on(attach::copy_frames(&a, (&v, &i), &b, (&v2, &i2), &att)).unwrap();
    assert_eq!(a.0.borrow().blobs[&att.id], b.0.borrow().blobs[&att.id]);
    assert!(b.0.borrow().completed.contains(&att.id));
}

#[test]
fn any_transport_routes_to_the_chosen_side() {
    let local = Server::default();
    let remote = Server::default();
    let any: AnyTransport<Server, Server> = AnyTransport::Local(local.clone());
    assert!(any.is_local() && any.local().is_some() && any.remote().is_none());
    let (v, i) = (Uuid::new_v4(), Uuid::new_v4());
    block_on(any.attachment_create(&v, &i, "x", 1, 1)).unwrap();
    assert!(local.0.borrow().blobs.contains_key("x"));
    assert!(remote.0.borrow().blobs.is_empty());
    // The stub local store answers 501 (not Network) for attachments.
    let stub: AnyTransport<Server, LocalTransport<MemoryBackend>> =
        AnyTransport::Remote(remote.clone());
    block_on(stub.attachment_create(&v, &i, "y", 1, 1)).unwrap();
    assert!(remote.0.borrow().blobs.contains_key("y"));
}
