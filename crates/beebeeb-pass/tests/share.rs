//! Two users in-process against a fake server: invite, accept, approve, finish, decrypt, fingerprint,
//! removal, and a single-item share that opens only that item.

use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use beebeeb_core::kdf::MasterKey;
use beebeeb_core::opaque::{derive_x25519_private, derive_x25519_public};
use beebeeb_pass::api::*;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::cache::{CachedItem, MemoryCache, PassCache};
use beebeeb_pass::envelope::{ItemKey, VaultKey, decrypt_item, encrypt_item};
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType};
use beebeeb_pass::share::*;
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::{PassError, TransportError};
use serde_json::{Value, json};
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

struct NoTransport;
impl PassTransport for NoTransport {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> { unreachable!() }
    async fn create_vault(&self, _: &CreateVault) -> Result<u64, TransportError> { unreachable!() }
    async fn update_vault(&self, _: &Uuid, _: &UpdateVault) -> Result<u64, TransportError> { unreachable!() }
    async fn list_items(&self, _: &Uuid, _: u64) -> Result<ItemsResponse, TransportError> { unreachable!() }
    async fn put_item(&self, _: &Uuid, _: &Uuid, _: &PutItem) -> Result<u64, TransportError> { unreachable!() }
    async fn delete_item(&self, _: &Uuid, _: &Uuid, _: u64) -> Result<u64, TransportError> { unreachable!() }
}

struct Invite_ {
    id: Uuid,
    vault: Uuid,
    inviter: Uuid,
    invitee: Uuid,
    role: String,
    status: String,
    wrapped: Option<String>,
}
struct Share_ {
    id: Uuid,
    vault: Uuid,
    item: Uuid,
    from: Uuid,
    to: Uuid,
    ciphertext: String,
    wrapped: Option<String>,
}

#[derive(Default)]
struct Server {
    keys: Vec<(Uuid, String)>,
    emails: Vec<(String, Uuid)>,
    members: Vec<(Uuid, Uuid, String)>,
    member_wraps: Vec<(Uuid, Uuid, String)>,
    invites: Vec<Invite_>,
    shares: Vec<Share_>,
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Server>>, Uuid);

impl Fake {
    fn handle(&self, method: &str, path: &str, body: Option<String>) -> (u16, String) {
        let v: Value = body.and_then(|b| serde_json::from_str(&b).ok()).unwrap_or_default();
        let me = self.1;
        let mut s = self.0.borrow_mut();
        let seg: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let u = |x: &str| Uuid::parse_str(x).unwrap();
        let ok = |j: Value| (200, j.to_string());
        match (method, seg.as_slice()) {
            ("GET", ["v1", "auth", "me"]) => ok(json!({"user_id": me})),
            ("GET", ["v1", "auth", "public-key", id]) => {
                let k = s.keys.iter().find(|k| k.0 == u(id)).unwrap().1.clone();
                ok(json!({"user_id": id, "public_key": k}))
            }
            ("GET", ["v1", "pass", "vaults", vid, "members"]) => {
                let vid = u(vid);
                let members: Vec<_> = s.members.iter().filter(|m| m.0 == vid).map(|m| json!({"user_id": m.1, "role": m.2})).collect();
                let inv: Vec<_> = s.invites.iter().filter(|i| i.vault == vid)
                    .map(|i| json!({"id": i.id, "role": i.role, "status": i.status, "invitee_id": i.invitee})).collect();
                ok(json!({"members": members, "invites": inv}))
            }
            ("POST", ["v1", "pass", "vaults", vid, "invites"]) => {
                let to = s.emails.iter().find(|e| e.0 == v["email"].as_str().unwrap()).unwrap().1;
                s.invites.push(Invite_ { id: Uuid::new_v4(), vault: u(vid), inviter: me, invitee: to,
                    role: v["role"].as_str().unwrap().into(), status: "pending".into(), wrapped: None });
                (202, "{}".into())
            }
            ("GET", ["v1", "pass", "invites"]) => {
                let inv: Vec<_> = s.invites.iter().filter(|i| i.invitee == me).map(|i| json!({
                    "id": i.id, "vault_id": i.vault, "inviter_id": i.inviter, "role": i.role, "status": i.status,
                    "wrapped_key": i.wrapped})).collect();
                ok(json!({"invites": inv}))
            }
            ("POST", ["v1", "pass", "invites", id, "accept"]) => {
                s.invites.iter_mut().find(|i| i.id == u(id)).unwrap().status = "accepted".into();
                ok(json!({}))
            }
            ("POST", ["v1", "pass", "vaults", _, "invites", iid, "approve"]) => {
                let i = s.invites.iter_mut().find(|i| i.id == u(iid)).unwrap();
                i.status = "approved".into();
                i.wrapped = Some(v["wrapped_key"].as_str().unwrap().into());
                ok(json!({}))
            }
            ("POST", ["v1", "pass", "invites", id, "finish"]) => {
                let i = s.invites.iter_mut().find(|i| i.id == u(id)).unwrap();
                i.status = "done".into();
                i.wrapped = None;
                let (vault, role) = (i.vault, i.role.clone());
                s.members.push((vault, me, role));
                s.member_wraps.push((vault, me, v["wrapped_key"].as_str().unwrap().into()));
                ok(json!({}))
            }
            ("DELETE", ["v1", "pass", "vaults", vid, "members", uid]) => {
                s.members.retain(|m| !(m.0 == u(vid) && m.1 == u(uid)));
                (204, String::new())
            }
            ("POST", ["v1", "pass", "vaults", vid, "items", iid, "shares"]) => {
                let to = s.emails.iter().find(|e| e.0 == v["email"].as_str().unwrap()).unwrap().1;
                let id = Uuid::new_v4();
                s.shares.push(Share_ { id, vault: u(vid), item: u(iid), from: me, to,
                    ciphertext: v["ciphertext"].as_str().unwrap().into(), wrapped: None });
                (202, json!({"share_id": id, "recipient_id": to}).to_string())
            }
            ("POST", ["v1", "pass", "shared-items", id, "approve"]) => {
                s.shares.iter_mut().find(|x| x.id == u(id)).unwrap().wrapped = Some(v["wrapped_key"].as_str().unwrap().into());
                ok(json!({}))
            }
            ("GET", ["v1", "pass", "shared-items"]) => {
                let l: Vec<_> = s.shares.iter().filter(|x| x.to == me).map(|x| json!({
                    "share_id": x.id, "vault_id": x.vault, "item_id": x.item, "role": "viewer", "from_id": x.from})).collect();
                ok(json!({"items": l}))
            }
            ("GET", ["v1", "pass", "shared-items", id]) => {
                let x = s.shares.iter().find(|x| x.id == u(id) && x.to == me).unwrap();
                ok(json!({"vault_id": x.vault, "item_id": x.item, "from_id": x.from, "wrapped_key": x.wrapped, "ciphertext": x.ciphertext}))
            }
            _ => (404, format!("no route {method} {path}")),
        }
    }
}

impl HttpDriver for Fake {
    async fn request(&self, m: &str, p: &str, b: Option<String>) -> Result<(u16, String), TransportError> {
        Ok(self.handle(m, p, b))
    }
}

struct User {
    id: Uuid,
    master_bytes: [u8; 32],
    auth: AuthSession<Fake>,
    client: SyncClient<NoTransport, MemoryCache>,
}

fn user(server: &Rc<RefCell<Server>>, seed: u8, email: &str) -> User {
    let id = Uuid::new_v4();
    let master_bytes = [seed; 32];
    let master = MasterKey::from_bytes(master_bytes);
    let pk = derive_x25519_public(&derive_x25519_private(&master));
    {
        let mut s = server.borrow_mut();
        s.keys.push((id, STANDARD.encode(pk)));
        s.emails.push((email.into(), id));
    }
    let mut auth = AuthSession::new(Fake(server.clone(), id));
    auth.adopt_session("tok");
    auth.unlock(&master).unwrap();
    User { id, master_bytes, auth, client: SyncClient::new(NoTransport, MemoryCache::new(), MergePolicy::LastWriterWins) }
}

fn login_item(title: &str) -> Item {
    let mut it = Item::new(ItemType::Login, title, 1);
    it.fields.push(Field::new("password", FieldKind::Hidden, "hunter2-secret"));
    it
}

#[test]
fn invite_approve_finish_decrypt_fingerprint_remove() {
    let server = Rc::new(RefCell::new(Server::default()));
    let mut alice = user(&server, 1, "alice@x.eu");
    let mut bob = user(&server, 2, "bob@x.eu");
    let vault = Uuid::new_v4();
    let vk = VaultKey::generate();
    alice.client.add_vault_key(vault, VaultKey::from_bytes(*vk.as_bytes()));
    server.borrow_mut().members.push((vault, alice.id, "owner".into()));
    let item_id = Uuid::new_v4();
    let env = encrypt_item(&vk, &vault, &item_id, &login_item("Netflix")).unwrap();

    block_on(async {
        invite(&alice.auth, &vault, " Bob@X.eu ", Role::Editor).await.unwrap();
        let inv = invites(&bob.auth).await.unwrap();
        assert_eq!((inv.len(), inv[0].status.as_str(), inv[0].role), (1, "pending", Role::Editor));
        let iid = inv[0].id.clone();
        // Approving before accept fails: the invitee is unknown to the owner.
        // (The fake lists the invitee id at once, so only finish is gated on approval.)
        assert!(finish_invite(&bob.auth, &mut bob.client, &iid).await.is_err());
        accept_invite(&bob.auth, &iid).await.unwrap();
        approve_invite(&alice.auth, &mut alice.client, &vault, &iid).await.unwrap();
        assert_eq!(invites(&bob.auth).await.unwrap()[0].status, "ready");
        finish_invite(&bob.auth, &mut bob.client, &iid).await.unwrap();

        // Bob holds the same vault key and opens an item Alice sealed.
        let bvk = bob.client.vault_key(&vault).expect("bob has the vault key");
        assert_eq!(bvk.as_bytes(), vk.as_bytes());
        let it = decrypt_item(bvk, &vault, &item_id, &env).unwrap();
        assert_eq!(it.title, "Netflix");

        // The wrap Bob stored opens under his pass_root only.
        let wrap = server.borrow().member_wraps[0].2.clone();
        let raw = unb64(&wrap).unwrap();
        let back = beebeeb_pass::envelope::unwrap_vault_key(bob.auth.pass_root().unwrap(), &vault, &raw).unwrap();
        assert_eq!(back.as_bytes(), vk.as_bytes());
        assert!(beebeeb_pass::envelope::unwrap_vault_key(alice.auth.pass_root().unwrap(), &vault, &raw).is_err());

        // Safety number: equal on both sides, 12 groups of 5.
        let fa = fingerprint(&alice.auth, &bob.id.to_string()).await.unwrap();
        let fb = fingerprint(&bob.auth, &alice.id.to_string()).await.unwrap();
        assert_eq!(fa, fb);
        assert_eq!(fa.split(' ').count(), 12);

        // Members, then removal drops the row.
        let m = members(&alice.auth, &vault).await.unwrap();
        assert_eq!(m.len(), 2);
        remove_member(&alice.auth, &vault, &bob.id.to_string()).await.unwrap();
        let m = members(&alice.auth, &vault).await.unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].role, Role::Owner);
    });
    let _ = bob.master_bytes;
}

#[test]
fn item_share_opens_only_that_item() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let carol = user(&server, 3, "carol@x.eu");
    let vault = Uuid::new_v4();
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    // Put both items in a cache the client owns.
    let mut cache = MemoryCache::new();
    cache.put_item(&vault, &a, CachedItem { revision: 1, item: login_item("Shared one") }).unwrap();
    cache.put_item(&vault, &b, CachedItem { revision: 1, item: login_item("Private two") }).unwrap();
    let vk = VaultKey::generate();
    let mut client = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
    client.add_vault_key(vault, vk);
    client.set_item_key(vault, a, ItemKey::generate());
    client.set_item_key(vault, b, ItemKey::generate());

    block_on(async {
        share_item(&alice.auth, &mut client, &vault, &a, "carol@x.eu", Role::Viewer).await.unwrap();
        let list = shared_items(&carol.auth).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].item_id, a);
        let (id, item) = open_shared_item(&carol.auth, &list[0].share_id).await.unwrap();
        assert_eq!((id, item.title.as_str()), (a, "Shared one"));
        assert_eq!(item.fields[0].value, "hunter2-secret");

        // The wrapped key is bound to item `a`: the same share pointed at item `b` does not open.
        server.borrow_mut().shares[0].item = b;
        assert!(matches!(open_shared_item(&carol.auth, &list[0].share_id).await, Err(PassError::Decrypt)));
    });
}
