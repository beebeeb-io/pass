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
use beebeeb_pass::peers::{self, PeerStore};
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
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        unreachable!()
    }
    async fn create_vault(&self, _: &CreateVault) -> Result<u64, TransportError> {
        unreachable!()
    }
    async fn update_vault(&self, _: &Uuid, _: &UpdateVault) -> Result<u64, TransportError> {
        unreachable!()
    }
    async fn list_items(&self, _: &Uuid, _: u64) -> Result<ItemsResponse, TransportError> {
        unreachable!()
    }
    async fn put_item(&self, _: &Uuid, _: &Uuid, _: &PutItem) -> Result<u64, TransportError> {
        unreachable!()
    }
    async fn delete_item(&self, _: &Uuid, _: &Uuid, _: u64) -> Result<u64, TransportError> {
        unreachable!()
    }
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
    /// The owner's address as the server's `from_email` (None: an older server that omits it).
    from_email: Option<String>,
    /// Item shares a manager made from a vault the caller owns, as the `from_my_vaults` rows.
    vault_shares: Vec<Value>,
    /// Whether the server sends `from_my_vaults` at all (false: an older server).
    with_vault_shares: bool,
    /// How many times a share's copy was written through `PUT`.
    puts: usize,
}

impl Server {
    fn vault_shares_on() -> Self {
        Self {
            with_vault_shares: true,
            ..Self::default()
        }
    }
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Server>>, Uuid);

impl Fake {
    fn handle(&self, method: &str, path: &str, body: Option<String>) -> (u16, String) {
        let v: Value = body
            .and_then(|b| serde_json::from_str(&b).ok())
            .unwrap_or_default();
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
                let members: Vec<_> = s
                    .members
                    .iter()
                    .filter(|m| m.0 == vid)
                    .map(|m| json!({"user_id": m.1, "role": m.2}))
                    .collect();
                let inv: Vec<_> = s.invites.iter().filter(|i| i.vault == vid)
                    .map(|i| json!({"id": i.id, "role": i.role, "status": i.status, "invitee_id": i.invitee})).collect();
                let mut out = json!({"members": members, "invites": inv});
                if let Some(e) = &s.from_email {
                    out["from_email"] = json!(e);
                }
                ok(out)
            }
            ("POST", ["v1", "pass", "vaults", vid, "invites"]) => {
                let to = s
                    .emails
                    .iter()
                    .find(|e| e.0 == v["email"].as_str().unwrap())
                    .unwrap()
                    .1;
                s.invites.push(Invite_ {
                    id: Uuid::new_v4(),
                    vault: u(vid),
                    inviter: me,
                    invitee: to,
                    role: v["role"].as_str().unwrap().into(),
                    status: "pending".into(),
                    wrapped: None,
                });
                (202, "{}".into())
            }
            ("GET", ["v1", "pass", "invites"]) => {
                let inv: Vec<_> = s.invites.iter().filter(|i| i.invitee == me).map(|i| json!({
                    "id": i.id, "vault_id": i.vault, "inviter_id": i.inviter, "role": i.role, "status": i.status,
                    "inviter_email": s.emails.iter().find(|e| e.1 == i.inviter).map(|e| e.0.clone()),
                    "wrapped_key": i.wrapped})).collect();
                ok(json!({"invites": inv}))
            }
            ("DELETE", ["v1", "pass", "invites", id]) => {
                // The invitee, or an owner/admin of the invite's vault; anyone else is refused.
                let inv = s.invites.iter().find(|i| i.id == u(id)).unwrap();
                let may = inv.invitee == me
                    || s.members.iter().any(|m| {
                        m.0 == inv.vault && m.1 == me && (m.2 == "owner" || m.2 == "admin")
                    });
                if !may {
                    return (403, r#"{"error":"forbidden"}"#.into());
                }
                s.invites.retain(|i| i.id != u(id));
                (204, String::new())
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
                s.member_wraps
                    .push((vault, me, v["wrapped_key"].as_str().unwrap().into()));
                ok(json!({}))
            }
            ("DELETE", ["v1", "pass", "vaults", vid, "members", uid]) => {
                s.members.retain(|m| !(m.0 == u(vid) && m.1 == u(uid)));
                (204, String::new())
            }
            ("POST", ["v1", "pass", "vaults", vid, "items", iid, "shares"]) => {
                let id = Uuid::new_v4();
                let Some(to) = s
                    .emails
                    .iter()
                    .find(|e| e.0 == v["email"].as_str().unwrap())
                    .map(|e| e.1)
                else {
                    // No account: the real server parks a pending share and answers without a recipient.
                    s.shares.push(Share_ {
                        id,
                        vault: u(vid),
                        item: u(iid),
                        from: me,
                        to: Uuid::nil(),
                        ciphertext: v["ciphertext"].as_str().unwrap().into(),
                        wrapped: None,
                    });
                    return (202, json!({"share_id": id}).to_string());
                };
                s.shares.push(Share_ {
                    id,
                    vault: u(vid),
                    item: u(iid),
                    from: me,
                    to,
                    ciphertext: v["ciphertext"].as_str().unwrap().into(),
                    wrapped: None,
                });
                (202, json!({"share_id": id, "recipient_id": to}).to_string())
            }
            ("POST", ["v1", "pass", "shared-items", id, "approve"]) => {
                s.shares.iter_mut().find(|x| x.id == u(id)).unwrap().wrapped =
                    Some(v["wrapped_key"].as_str().unwrap().into());
                ok(json!({}))
            }
            ("GET", ["v1", "pass", "shared-items"]) => {
                let l: Vec<_> = s.shares.iter().filter(|x| x.to == me).map(|x| json!({
                    "share_id": x.id, "vault_id": x.vault, "item_id": x.item, "role": "viewer", "from_id": x.from, "from_email": format!("sender-{}@x.eu", x.from)})).collect();
                let out: Vec<_> = s.shares.iter().filter(|x| x.from == me).map(|x| json!({
                    "share_id": x.id, "vault_id": x.vault, "item_id": x.item, "recipient_id": x.to, "role": "viewer",
                    "status": if x.wrapped.is_some() { "active" } else { "pending" }})).collect();
                let mut answer = json!({"items": l, "outgoing": out});
                if s.with_vault_shares {
                    answer["from_my_vaults"] = json!(s.vault_shares);
                }
                ok(answer)
            }
            ("DELETE", ["v1", "pass", "shared-items", id]) => {
                s.shares.retain(|x| x.id != u(id));
                s.vault_shares
                    .retain(|x| x["share_id"].as_str() != Some(id));
                (204, String::new())
            }
            ("PUT", ["v1", "pass", "shared-items", id]) => {
                s.shares
                    .iter_mut()
                    .find(|x| x.id == u(id))
                    .unwrap()
                    .ciphertext = v["ciphertext"].as_str().unwrap().into();
                s.puts += 1;
                ok(json!({"revision": 1}))
            }
            ("GET", ["v1", "pass", "shared-items", id]) => {
                let x = s
                    .shares
                    .iter()
                    .find(|x| x.id == u(id) && (x.to == me || x.from == me))
                    .unwrap();
                ok(
                    json!({"vault_id": x.vault, "item_id": x.item, "from_id": x.from, "wrapped_key": x.wrapped, "ciphertext": x.ciphertext}),
                )
            }
            _ => (404, format!("no route {method} {path}")),
        }
    }
}

impl HttpDriver for Fake {
    async fn request(
        &self,
        m: &str,
        p: &str,
        b: Option<String>,
    ) -> Result<(u16, String), TransportError> {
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
    User {
        id,
        master_bytes,
        auth,
        client: SyncClient::new(NoTransport, MemoryCache::new(), MergePolicy::LastWriterWins),
    }
}

fn login_item(title: &str) -> Item {
    let mut it = Item::new(ItemType::Login, title, 1);
    it.fields
        .push(Field::new("password", FieldKind::Hidden, "hunter2-secret"));
    it
}

#[test]
fn invite_approve_finish_decrypt_fingerprint_remove() {
    let server = Rc::new(RefCell::new(Server::default()));
    let mut alice = user(&server, 1, "alice@x.eu");
    let mut bob = user(&server, 2, "bob@x.eu");
    let vault = Uuid::new_v4();
    let vk = VaultKey::generate();
    alice
        .client
        .add_vault_key(vault, VaultKey::from_bytes(*vk.as_bytes()));
    server
        .borrow_mut()
        .members
        .push((vault, alice.id, "owner".into()));
    let item_id = Uuid::new_v4();
    let env = encrypt_item(&vk, &vault, &item_id, &login_item("Netflix")).unwrap();
    let (mut astore, mut bstore) = (PeerStore::new(), PeerStore::new());

    block_on(async {
        invite(&alice.auth, &vault, " Bob@X.eu ", Role::Editor)
            .await
            .unwrap();
        let inv = invites(&bob.auth, &bstore).await.unwrap();
        assert_eq!(
            (inv.len(), inv[0].status.as_str(), inv[0].role),
            (1, "pending", Role::Editor)
        );
        let iid = inv[0].id.clone();
        // Approving before accept fails: the invitee is unknown to the owner.
        // (The fake lists the invitee id at once, so only finish is gated on approval.)
        assert!(
            finish_invite(&bob.auth, &mut bob.client, &mut bstore, &iid)
                .await
                .is_err()
        );
        accept_invite(&bob.auth, &mut bstore, &iid).await.unwrap();
        assert!(invites(&bob.auth, &bstore).await.unwrap()[0].accepted_here);
        let fp = safety(&alice.auth, &bob.id.to_string())
            .await
            .unwrap()
            .key_fp;
        approve_invite(
            &alice.auth,
            &mut alice.client,
            &mut astore,
            &vault,
            &iid,
            "bob@x.eu",
            true,
            &fp,
        )
        .await
        .unwrap();
        assert_eq!(
            invites(&bob.auth, &bstore).await.unwrap()[0].status,
            "ready"
        );
        finish_invite(&bob.auth, &mut bob.client, &mut bstore, &iid)
            .await
            .unwrap();

        // Bob holds the same vault key and opens an item Alice sealed.
        let bvk = bob.client.vault_key(&vault).expect("bob has the vault key");
        assert_eq!(bvk.as_bytes(), vk.as_bytes());
        let it = decrypt_item(bvk, &vault, &item_id, &env).unwrap();
        assert_eq!(it.title, "Netflix");

        // The wrap Bob stored opens under his pass_root only.
        let wrap = server.borrow().member_wraps[0].2.clone();
        let raw = unb64(&wrap).unwrap();
        let back =
            beebeeb_pass::envelope::unwrap_vault_key(bob.auth.pass_root().unwrap(), &vault, &raw)
                .unwrap();
        assert_eq!(back.as_bytes(), vk.as_bytes());
        assert!(
            beebeeb_pass::envelope::unwrap_vault_key(alice.auth.pass_root().unwrap(), &vault, &raw)
                .is_err()
        );

        // Safety number: equal on both sides, 12 groups of 5.
        let fa = fingerprint(&alice.auth, &bob.id.to_string()).await.unwrap();
        let fb = fingerprint(&bob.auth, &alice.id.to_string()).await.unwrap();
        assert_eq!(fa, fb);
        assert_eq!(fa.split(' ').count(), 12);

        // Members, then removal drops the row.
        let m = members(&alice.auth, &vault).await.unwrap();
        assert_eq!(m.len(), 2);
        remove_member(&alice.auth, &vault, &bob.id.to_string())
            .await
            .unwrap();
        let m = members(&alice.auth, &vault).await.unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].role, Role::Owner);
    });
    let _ = bob.master_bytes;
}

#[test]
fn members_read_from_email_onto_the_owner_row_only_when_sent() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let bob = user(&server, 2, "bob@x.eu");
    let vault = Uuid::new_v4();
    {
        let mut s = server.borrow_mut();
        s.members.push((vault, alice.id, "owner".into()));
        s.members.push((vault, bob.id, "editor".into()));
    }
    block_on(async {
        // Without from_email: every address stays empty.
        let m = members(&bob.auth, &vault).await.unwrap();
        assert!(m.iter().all(|x| x.email.is_empty()));
        // With it: the owner row carries it, the other member stays blind.
        server.borrow_mut().from_email = Some("alice@x.eu".into());
        let m = members(&bob.auth, &vault).await.unwrap();
        let owner = m.iter().find(|x| x.role == Role::Owner).unwrap();
        assert_eq!(owner.email, "alice@x.eu");
        let other = m.iter().find(|x| x.role == Role::Editor).unwrap();
        assert!(other.email.is_empty());
    });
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
    cache
        .put_item(
            &vault,
            &a,
            CachedItem {
                revision: 1,
                item: login_item("Shared one"),
            },
        )
        .unwrap();
    cache
        .put_item(
            &vault,
            &b,
            CachedItem {
                revision: 1,
                item: login_item("Private two"),
            },
        )
        .unwrap();
    let vk = VaultKey::generate();
    let mut client = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
    client.add_vault_key(vault, vk);
    client.set_item_key(vault, a, ItemKey::generate());
    client.set_item_key(vault, b, ItemKey::generate());

    block_on(async {
        let mut store = PeerStore::new();
        let fp = safety(&alice.auth, &carol.id.to_string())
            .await
            .unwrap()
            .key_fp;
        share_item(
            &alice.auth,
            &mut client,
            &mut store,
            &vault,
            &a,
            "carol@x.eu",
            Role::Viewer,
            true,
            &fp,
        )
        .await
        .unwrap();
        let list = shared_items(&carol.auth, &PeerStore::new()).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].item_id, a);
        let (id, item) = open_shared_item(&carol.auth, &PeerStore::new(), &list[0].share_id)
            .await
            .unwrap();
        assert_eq!((id, item.title.as_str()), (a, "Shared one"));
        assert_eq!(item.fields[0].value, "hunter2-secret");

        // The wrapped key is bound to item `a`: the same share pointed at item `b` does not open.
        server.borrow_mut().shares[0].item = b;
        assert!(matches!(
            open_shared_item(&carol.auth, &PeerStore::new(), &list[0].share_id).await,
            Err(PassError::Decrypt)
        ));
    });
}

// ---- key hand-over: pins, compare, receiving side (pf-202) ----

fn code(e: &PassError) -> (&str, serde_json::Value) {
    let (c, j) = peers::code_of(e).unwrap_or_else(|| panic!("not a coded error: {e}"));
    (c, serde_json::from_str(j).unwrap())
}

/// Swaps the server's key for `u` for the one derived from a different master key.
fn swap_key(server: &Rc<RefCell<Server>>, u: &User) {
    let other = MasterKey::from_bytes([99; 32]);
    let pk = STANDARD.encode(derive_x25519_public(&derive_x25519_private(&other)));
    server
        .borrow_mut()
        .keys
        .iter_mut()
        .find(|k| k.0 == u.id)
        .unwrap()
        .1 = pk;
}

/// Alice owns a vault with Bob invited and accepted; Bob's store is `bstore`.
fn invited() -> (Rc<RefCell<Server>>, User, User, Uuid, String, PeerStore) {
    let server = Rc::new(RefCell::new(Server::default()));
    let mut alice = user(&server, 1, "alice@x.eu");
    let bob = user(&server, 2, "bob@x.eu");
    let vault = Uuid::new_v4();
    alice.client.add_vault_key(vault, VaultKey::generate());
    server
        .borrow_mut()
        .members
        .push((vault, alice.id, "owner".into()));
    let mut bstore = PeerStore::new();
    let iid = block_on(async {
        invite(&alice.auth, &vault, "bob@x.eu", Role::Editor)
            .await
            .unwrap();
        let iid = invites(&bob.auth, &bstore).await.unwrap()[0].id.clone();
        accept_invite(&bob.auth, &mut bstore, &iid).await.unwrap();
        iid
    });
    (server, alice, bob, vault, iid, bstore)
}

fn sealed_invites(server: &Rc<RefCell<Server>>) -> usize {
    server
        .borrow()
        .invites
        .iter()
        .filter(|i| i.wrapped.is_some())
        .count()
}

#[test]
fn a_key_swapped_between_the_number_and_the_seal_is_refused() {
    let (server, mut alice, bob, vault, iid, _) = invited();
    let mut astore = PeerStore::new();
    block_on(async {
        let shown = safety(&alice.auth, &bob.id.to_string()).await.unwrap();
        swap_key(&server, &bob);
        let e = approve_invite(
            &alice.auth,
            &mut alice.client,
            &mut astore,
            &vault,
            &iid,
            "bob@x.eu",
            true,
            &shown.key_fp,
        )
        .await
        .unwrap_err();
        let (c, j) = code(&e);
        assert_eq!(c, "peer_key_changed");
        assert_ne!(j["new_key_fp"].as_str().unwrap(), shown.key_fp);
        assert_ne!(j["new_digits"].as_str().unwrap(), shown.digits);
    });
    assert_eq!(sealed_invites(&server), 0, "nothing was sealed or posted");
    assert!(
        astore.peers().is_empty(),
        "no pin for a key the user never saw"
    );
}

#[test]
fn core_refuses_a_key_other_than_the_compared_one() {
    // The seal itself (not only the gate) is bound to the fingerprint.
    let (_, alice, bob, ..) = invited();
    let other = MasterKey::from_bytes([99; 32]);
    let pk = STANDARD.encode(derive_x25519_public(&derive_x25519_private(&other)));
    let shown = block_on(safety(&alice.auth, &bob.id.to_string())).unwrap();
    let fp = peers::norm_fp(&shown.key_fp).unwrap();
    let mut raw = [0u8; 32];
    for (i, b) in raw.iter_mut().enumerate() {
        *b = u8::from_str_radix(&fp[i * 2..i * 2 + 2], 16).unwrap();
    }
    let r = beebeeb_core::share_flow::member::approve_request(
        &Uuid::new_v4().to_string(),
        &Uuid::new_v4().to_string(),
        &pk,
        &MasterKey::from_bytes([1; 32]),
        &beebeeb_core::kdf::FileKey::from_bytes([5; 32]),
        beebeeb_core::share_flow::member::PeerKeyExpectation::Compared(raw),
    );
    assert!(matches!(
        r,
        Err(beebeeb_core::share_flow::ShareFlowError::PeerKeyChanged)
    ));
}

#[test]
fn first_contact_needs_a_compare_for_invite_and_item_share() {
    let (server, mut alice, bob, vault, iid, _) = invited();
    let mut astore = PeerStore::new();
    block_on(async {
        // Vault invite approve.
        let e = approve_invite(
            &alice.auth,
            &mut alice.client,
            &mut astore,
            &vault,
            &iid,
            "bob@x.eu",
            false,
            "",
        )
        .await
        .unwrap_err();
        let (c, j) = code(&e);
        assert_eq!(c, "compare_required");
        let shown = safety(&alice.auth, &bob.id.to_string()).await.unwrap();
        assert_eq!(j["digits"].as_str().unwrap(), shown.digits);
        assert_eq!(j["key_fp"].as_str().unwrap(), shown.key_fp);
        assert_eq!(shown.digits.split(' ').count(), 12);
        assert!(shown.digits.split(' ').all(|g| g.len() == 5));
        assert_eq!(sealed_invites(&server), 0);
        assert!(astore.peers().is_empty());
        // compared without the fingerprint of what was shown is not a compare.
        assert!(
            approve_invite(
                &alice.auth,
                &mut alice.client,
                &mut astore,
                &vault,
                &iid,
                "bob@x.eu",
                true,
                ""
            )
            .await
            .is_err()
        );

        // First item share to another address.
        let (a, ik) = (Uuid::new_v4(), ItemKey::generate());
        let mut cache = MemoryCache::new();
        cache
            .put_item(
                &vault,
                &a,
                CachedItem {
                    revision: 1,
                    item: login_item("One"),
                },
            )
            .unwrap();
        let mut c2 = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
        c2.set_item_key(vault, a, ik);
        let e = share_item(
            &alice.auth,
            &mut c2,
            &mut astore,
            &vault,
            &a,
            "bob@x.eu",
            Role::Viewer,
            false,
            "",
        )
        .await
        .unwrap_err();
        assert_eq!(code(&e).0, "compare_required");
        assert!(
            server.borrow().shares.iter().all(|s| s.wrapped.is_none()),
            "no key handed over"
        );
    });
}

#[test]
fn approve_with_unknown_address_always_asks_for_the_compare() {
    let (server, mut alice, bob, vault, iid, _) = invited();
    let mut astore = PeerStore::new();
    block_on(async {
        let shown = safety(&alice.auth, &bob.id.to_string()).await.unwrap();
        // Compare once with the address known: the id is now pinned as compared.
        let kf = shown.key_fp.as_str();
        // Empty address, never compared: compare_required.
        let e = approve_invite(
            &alice.auth,
            &mut alice.client,
            &mut astore,
            &vault,
            &iid,
            "",
            false,
            "",
        )
        .await
        .unwrap_err();
        assert_eq!(code(&e).0, "compare_required");
        // Compare with the address known: the id is now pinned as compared (and sealed once).
        approve_invite(
            &alice.auth,
            &mut alice.client,
            &mut astore,
            &vault,
            &iid,
            "bob@x.eu",
            true,
            kf,
        )
        .await
        .unwrap();
        assert_eq!(sealed_invites(&server), 1);
        let e = approve_invite(
            &alice.auth,
            &mut alice.client,
            &mut astore,
            &vault,
            &iid,
            "",
            false,
            "",
        )
        .await
        .unwrap_err();
        assert_eq!(code(&e).0, "compare_required");
        approve_invite(
            &alice.auth,
            &mut alice.client,
            &mut astore,
            &vault,
            &iid,
            "",
            true,
            kf,
        )
        .await
        .unwrap();
        assert_eq!(sealed_invites(&server), 1);
    });
}

#[test]
fn share_item_with_an_empty_address_always_asks_for_the_compare() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let carol = user(&server, 3, "carol@x.eu");
    let vault = Uuid::new_v4();
    let a = Uuid::new_v4();
    let mut cache = MemoryCache::new();
    cache
        .put_item(
            &vault,
            &a,
            CachedItem {
                revision: 1,
                item: login_item("One"),
            },
        )
        .unwrap();
    let mut client = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
    client.set_item_key(vault, a, ItemKey::generate());
    let mut store = PeerStore::new();
    let sealed = |server: &Rc<RefCell<Server>>| {
        server
            .borrow()
            .shares
            .iter()
            .filter(|s| s.wrapped.is_some())
            .count()
    };
    block_on(async {
        let shown = safety(&alice.auth, &carol.id.to_string()).await.unwrap();
        // Compare once with the address known: Carol's id is pinned as compared.
        share_item(
            &alice.auth,
            &mut client,
            &mut store,
            &vault,
            &a,
            "carol@x.eu",
            Role::Viewer,
            true,
            &shown.key_fp,
        )
        .await
        .unwrap();
        assert_eq!(sealed(&server), 1);
        // A server that answers an empty address with that compared id.
        server.borrow_mut().emails.push((String::new(), carol.id));
        for addr in ["", "  "] {
            let e = share_item(
                &alice.auth,
                &mut client,
                &mut store,
                &vault,
                &a,
                addr,
                Role::Viewer,
                false,
                "",
            )
            .await
            .unwrap_err();
            let (c, j) = code(&e);
            assert_eq!(c, "compare_required");
            assert_eq!(j["digits"].as_str().unwrap(), shown.digits);
            assert_eq!(sealed(&server), 1, "no key handed over");
        }
        // With the compare the seal goes through.
        share_item(
            &alice.auth,
            &mut client,
            &mut store,
            &vault,
            &a,
            "",
            Role::Viewer,
            true,
            &shown.key_fp,
        )
        .await
        .unwrap();
        assert_eq!(sealed(&server), 2);
    });
}

#[test]
fn a_pinned_peer_seals_without_asking_and_a_changed_key_stops() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let carol = user(&server, 3, "carol@x.eu");
    let vault = Uuid::new_v4();
    let a = Uuid::new_v4();
    let mut cache = MemoryCache::new();
    cache
        .put_item(
            &vault,
            &a,
            CachedItem {
                revision: 1,
                item: login_item("One"),
            },
        )
        .unwrap();
    let mut client = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
    client.set_item_key(vault, a, ItemKey::generate());
    let mut store = PeerStore::new();
    block_on(async {
        let shown = safety(&alice.auth, &carol.id.to_string()).await.unwrap();
        share_item(
            &alice.auth,
            &mut client,
            &mut store,
            &vault,
            &a,
            "Carol@X.eu",
            Role::Viewer,
            true,
            &shown.key_fp,
        )
        .await
        .unwrap();
        assert_eq!(
            store.by_email("carol@x.eu").unwrap().user_id,
            carol.id.to_string()
        );
        // Later seals: no compare asked.
        share_item(
            &alice.auth,
            &mut client,
            &mut store,
            &vault,
            &a,
            "carol@x.eu",
            Role::Editor,
            false,
            "",
        )
        .await
        .unwrap();
        assert_eq!(
            server
                .borrow()
                .shares
                .iter()
                .filter(|s| s.wrapped.is_some())
                .count(),
            2
        );

        // The server now serves another key for Carol: nothing is sealed.
        swap_key(&server, &carol);
        let e = share_item(
            &alice.auth,
            &mut client,
            &mut store,
            &vault,
            &a,
            "carol@x.eu",
            Role::Viewer,
            false,
            "",
        )
        .await
        .unwrap_err();
        let (c, j) = code(&e);
        assert_eq!(c, "peer_key_changed");
        assert_eq!(j["old_digits"].as_str().unwrap(), shown.digits);
        assert_ne!(j["new_digits"].as_str().unwrap(), shown.digits);
        assert_eq!(
            server
                .borrow()
                .shares
                .iter()
                .filter(|s| s.wrapped.is_some())
                .count(),
            2,
            "the third share got no key"
        );
        // Even with compared = true for the OLD number the changed key is refused.
        let e = share_item(
            &alice.auth,
            &mut client,
            &mut store,
            &vault,
            &a,
            "carol@x.eu",
            Role::Viewer,
            true,
            &shown.key_fp,
        )
        .await
        .unwrap_err();
        assert_eq!(code(&e).0, "peer_key_changed");

        // Re-pin only after a new compare of the new number.
        let new_fp = j["new_key_fp"].as_str().unwrap().to_string();
        let e = repin(
            &alice.auth,
            &mut store,
            "carol@x.eu",
            &carol.id.to_string(),
            false,
            &new_fp,
        )
        .await
        .unwrap_err();
        assert_eq!(code(&e).0, "compare_required");
        repin(
            &alice.auth,
            &mut store,
            "carol@x.eu",
            &carol.id.to_string(),
            true,
            &new_fp,
        )
        .await
        .unwrap();
        share_item(
            &alice.auth,
            &mut client,
            &mut store,
            &vault,
            &a,
            "carol@x.eu",
            Role::Viewer,
            false,
            "",
        )
        .await
        .unwrap();
    });
}

#[test]
fn another_user_id_for_a_pinned_address_is_a_change() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let carol = user(&server, 3, "carol@x.eu");
    let evil = user(&server, 4, "evil@x.eu");
    let vault = Uuid::new_v4();
    let a = Uuid::new_v4();
    let mut cache = MemoryCache::new();
    cache
        .put_item(
            &vault,
            &a,
            CachedItem {
                revision: 1,
                item: login_item("One"),
            },
        )
        .unwrap();
    let mut client = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
    client.set_item_key(vault, a, ItemKey::generate());
    let mut store = PeerStore::new();
    block_on(async {
        let shown = safety(&alice.auth, &carol.id.to_string()).await.unwrap();
        share_item(
            &alice.auth,
            &mut client,
            &mut store,
            &vault,
            &a,
            "carol@x.eu",
            Role::Viewer,
            true,
            &shown.key_fp,
        )
        .await
        .unwrap();
        // The server answers "carol@x.eu" with the evil account from now on.
        let evil_id = evil.id;
        server
            .borrow_mut()
            .emails
            .iter_mut()
            .find(|e| e.0 == "carol@x.eu")
            .unwrap()
            .1 = evil_id;
        let e = share_item(
            &alice.auth,
            &mut client,
            &mut store,
            &vault,
            &a,
            "carol@x.eu",
            Role::Viewer,
            false,
            "",
        )
        .await
        .unwrap_err();
        assert_eq!(code(&e).0, "peer_key_changed");
        assert!(
            server
                .borrow()
                .shares
                .iter()
                .filter(|s| s.to == evil_id)
                .all(|s| s.wrapped.is_none())
        );
    });
}

#[test]
fn the_receiver_computes_the_same_digits_before_anything_is_sealed() {
    let (_, alice, bob, _, iid, bstore) = invited();
    block_on(async {
        let sender = safety(&alice.auth, &bob.id.to_string()).await.unwrap();
        let receiver = safety(&bob.auth, &alice.id.to_string()).await.unwrap();
        assert_eq!(sender.digits, receiver.digits);
        assert_eq!(sender.digits.split(' ').count(), 12);
        // Each side's fingerprint is that of the OTHER party's key.
        assert_ne!(sender.key_fp, receiver.key_fp);
        // The accept recorded the inviter's key (compared = false).
        let a = bstore.accepted_invite(&iid).unwrap();
        assert_eq!(a.inviter_id, alice.id.to_string());
        assert_eq!(a.key_fp, receiver.key_fp);
        assert!(!bstore.by_user_id(&alice.id.to_string()).unwrap().compared);
    });
}

#[test]
fn an_unaccepted_or_planted_invite_is_never_finished() {
    let server = Rc::new(RefCell::new(Server::default()));
    let bob = user(&server, 2, "bob@x.eu");
    let evil = user(&server, 4, "evil@x.eu");
    let vault = Uuid::new_v4();
    let mut store = PeerStore::new();
    let mut client = SyncClient::new(NoTransport, MemoryCache::new(), MergePolicy::LastWriterWins);
    let planted = Uuid::new_v4();
    server.borrow_mut().invites.push(Invite_ {
        id: planted,
        vault,
        inviter: evil.id,
        invitee: bob.id,
        role: "editor".into(),
        status: "approved".into(),
        wrapped: Some("AAAA".into()),
    });
    block_on(async {
        let e = finish_invite(&bob.auth, &mut client, &mut store, &planted.to_string())
            .await
            .unwrap_err();
        assert_eq!(code(&e).0, "invite_not_accepted");
        assert!(client.vault_key(&vault).is_none());
        assert!(!invites(&bob.auth, &store).await.unwrap()[0].accepted_here);
    });
    assert!(
        server.borrow().members.is_empty(),
        "nothing was finished on the server"
    );
}

#[test]
fn an_inviter_key_that_changed_after_accept_is_not_opened() {
    let (server, mut alice, bob, vault, iid, mut bstore) = invited();
    let mut astore = PeerStore::new();
    let mut bclient = SyncClient::new(NoTransport, MemoryCache::new(), MergePolicy::LastWriterWins);
    block_on(async {
        let fp = safety(&alice.auth, &bob.id.to_string())
            .await
            .unwrap()
            .key_fp;
        approve_invite(
            &alice.auth,
            &mut alice.client,
            &mut astore,
            &vault,
            &iid,
            "bob@x.eu",
            true,
            &fp,
        )
        .await
        .unwrap();
        swap_key(&server, &alice);
        let e = finish_invite(&bob.auth, &mut bclient, &mut bstore, &iid)
            .await
            .unwrap_err();
        assert_eq!(code(&e).0, "peer_key_changed");
        assert!(bclient.vault_key(&vault).is_none());
    });
}

#[test]
fn item_shares_list_revoke_and_show_the_sender_mark() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let carol = user(&server, 3, "carol@x.eu");
    let vault = Uuid::new_v4();
    let a = Uuid::new_v4();
    let mut cache = MemoryCache::new();
    cache
        .put_item(
            &vault,
            &a,
            CachedItem {
                revision: 1,
                item: login_item("One"),
            },
        )
        .unwrap();
    let mut client = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
    client.set_item_key(vault, a, ItemKey::generate());
    let mut astore = PeerStore::new();
    let mut cstore = PeerStore::new();
    block_on(async {
        let fp = safety(&alice.auth, &carol.id.to_string())
            .await
            .unwrap()
            .key_fp;
        share_item(
            &alice.auth,
            &mut client,
            &mut astore,
            &vault,
            &a,
            "carol@x.eu",
            Role::Viewer,
            true,
            &fp,
        )
        .await
        .unwrap();
        let got = shared_items(&carol.auth, &cstore).await.unwrap();
        assert_eq!(
            (got[0].from_id.clone(), got[0].from_compared),
            (alice.id.to_string(), false)
        );
        assert_eq!(got[0].from_email, format!("sender-{}@x.eu", alice.id));
        let alice_info = safety(&carol.auth, &alice.id.to_string()).await.unwrap();
        // The receiver compares the sender's number, then pins the sender as compared.
        repin(
            &carol.auth,
            &mut cstore,
            "",
            &alice.id.to_string(),
            true,
            &alice_info.key_fp,
        )
        .await
        .unwrap();
        assert!(shared_items(&carol.auth, &cstore).await.unwrap()[0].from_compared);
        assert!(
            !cstore
                .mark_compared(&alice.id.to_string(), &"0".repeat(64))
                .unwrap()
        );

        // Alice's list carries the address from her pin store; revoking removes the share.
        let mine = my_item_shares(&alice.auth, &astore).await.unwrap();
        assert_eq!(
            (
                mine.len(),
                mine[0].recipient_email.as_str(),
                mine[0].recipient_compared,
                mine[0].status.as_str()
            ),
            (1, "carol@x.eu", true, "active")
        );
        let of_member = member_item_shares(&alice.auth, &astore, &vault, &carol.id.to_string())
            .await
            .unwrap();
        assert_eq!(of_member.len(), 1);
        revoke_item_share(&alice.auth, &mine[0].share_id)
            .await
            .unwrap();
        assert!(
            my_item_shares(&alice.auth, &astore)
                .await
                .unwrap()
                .is_empty()
        );
    });
}

#[test]
fn opening_an_item_from_a_pinned_sender_whose_key_changed_is_refused() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let carol = user(&server, 3, "carol@x.eu");
    let vault = Uuid::new_v4();
    let a = Uuid::new_v4();
    let mut cache = MemoryCache::new();
    cache
        .put_item(
            &vault,
            &a,
            CachedItem {
                revision: 1,
                item: login_item("One"),
            },
        )
        .unwrap();
    let mut client = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
    client.set_item_key(vault, a, ItemKey::generate());
    let (mut astore, mut cstore) = (PeerStore::new(), PeerStore::new());
    block_on(async {
        let fp = safety(&alice.auth, &carol.id.to_string())
            .await
            .unwrap()
            .key_fp;
        share_item(
            &alice.auth,
            &mut client,
            &mut astore,
            &vault,
            &a,
            "carol@x.eu",
            Role::Viewer,
            true,
            &fp,
        )
        .await
        .unwrap();
        let sid = shared_items(&carol.auth, &cstore).await.unwrap()[0]
            .share_id
            .clone();
        let info = safety(&carol.auth, &alice.id.to_string()).await.unwrap();
        repin(
            &carol.auth,
            &mut cstore,
            "",
            &alice.id.to_string(),
            true,
            &info.key_fp,
        )
        .await
        .unwrap();
        open_shared_item(&carol.auth, &cstore, &sid).await.unwrap();
        swap_key(&server, &alice);
        let e = open_shared_item(&carol.auth, &cstore, &sid)
            .await
            .unwrap_err();
        assert_eq!(code(&e).0, "peer_key_changed");
        // An unpinned sender still opens automatically (the swapped key just fails to decrypt, it is not a pin error).
        assert!(
            !matches!(open_shared_item(&carol.auth, &PeerStore::new(), &sid).await, Err(ref e) if peers::code_of(e).is_some())
        );
    });
}

#[test]
fn an_id_only_pin_does_not_vouch_for_a_new_typed_address() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let bob = user(&server, 2, "bob@x.eu");
    let vault = Uuid::new_v4();
    let a = Uuid::new_v4();
    let mut cache = MemoryCache::new();
    cache
        .put_item(
            &vault,
            &a,
            CachedItem {
                revision: 1,
                item: login_item("One"),
            },
        )
        .unwrap();
    let mut client = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
    client.set_item_key(vault, a, ItemKey::generate());
    let mut store = PeerStore::new();
    block_on(async {
        let info = safety(&alice.auth, &bob.id.to_string()).await.unwrap();
        // Bob is pinned by id only (as an item-share sender would be), compared.
        repin(
            &alice.auth,
            &mut store,
            "",
            &bob.id.to_string(),
            true,
            &info.key_fp,
        )
        .await
        .unwrap();
        let e = share_item(
            &alice.auth,
            &mut client,
            &mut store,
            &vault,
            &a,
            "bob@x.eu",
            Role::Viewer,
            false,
            "",
        )
        .await
        .unwrap_err();
        assert_eq!(code(&e).0, "compare_required");
        assert!(
            server.borrow().shares.iter().all(|s| s.wrapped.is_none()),
            "no key handed over"
        );
    });
}

#[test]
fn accept_pins_the_inviters_address_and_decline_removes_the_invite() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let bob = user(&server, 2, "bob@x.eu");
    let vault = Uuid::new_v4();
    server
        .borrow_mut()
        .members
        .push((vault, alice.id, "owner".into()));
    let mut bstore = PeerStore::new();
    block_on(async {
        invite(&alice.auth, &vault, "bob@x.eu", Role::Viewer)
            .await
            .unwrap();
        let inv = invites(&bob.auth, &bstore).await.unwrap();
        assert_eq!(inv[0].inviter_email, "alice@x.eu");
        accept_invite(&bob.auth, &mut bstore, &inv[0].id)
            .await
            .unwrap();
        let pin = bstore.by_user_id(&alice.id.to_string()).unwrap();
        assert_eq!(pin.email, "alice@x.eu");
        assert!(!pin.compared);
        // Decline: the invite is gone on the server and the accepted record with it.
        decline_invite(&bob.auth, &mut bstore, &inv[0].id)
            .await
            .unwrap();
        assert!(invites(&bob.auth, &bstore).await.unwrap().is_empty());
        assert!(bstore.accepted_invite(&inv[0].id).is_none());
    });
}

#[test]
fn item_share_to_an_unknown_address_is_refused_and_leaves_no_share() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let vault = Uuid::new_v4();
    let a = Uuid::new_v4();
    let mut cache = MemoryCache::new();
    cache
        .put_item(
            &vault,
            &a,
            CachedItem {
                revision: 1,
                item: login_item("One"),
            },
        )
        .unwrap();
    let mut client = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
    client.add_vault_key(vault, VaultKey::generate());
    client.set_item_key(vault, a, ItemKey::generate());
    let mut store = PeerStore::new();
    block_on(async {
        let e = share_item(
            &alice.auth,
            &mut client,
            &mut store,
            &vault,
            &a,
            "nobody@x.eu",
            Role::Viewer,
            false,
            "",
        )
        .await
        .unwrap_err();
        assert_eq!(
            peers::code_of(&e).map(|c| c.0),
            Some(peers::UNKNOWN_RECIPIENT)
        );
    });
    assert!(server.borrow().shares.is_empty(), "no share may remain");
}

#[test]
fn an_invite_never_replaces_a_compared_pin_that_holds_the_same_address() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let bob = user(&server, 2, "bob@x.eu");
    let vault = Uuid::new_v4();
    server
        .borrow_mut()
        .members
        .push((vault, alice.id, "owner".into()));
    block_on(async {
        // Bob already holds a COMPARED pin for "alice@x.eu" that belongs to another account (id and key).
        let mut bstore = PeerStore::new();
        let stranger = user(&server, 9, "stranger@x.eu");
        let fp = safety(&bob.auth, &stranger.id.to_string())
            .await
            .unwrap()
            .key_fp;
        repin(
            &bob.auth,
            &mut bstore,
            "alice@x.eu",
            &stranger.id.to_string(),
            true,
            &fp,
        )
        .await
        .unwrap();
        let other = stranger.id;
        invite(&alice.auth, &vault, "bob@x.eu", Role::Viewer)
            .await
            .unwrap();
        let inv = invites(&bob.auth, &bstore).await.unwrap();
        accept_invite(&bob.auth, &mut bstore, &inv[0].id)
            .await
            .unwrap();
        let old = bstore.by_email("alice@x.eu").unwrap();
        assert_eq!(old.user_id, other.to_string());
        assert!(old.compared, "the compared pin survives");
        assert_eq!(bstore.by_user_id(&alice.id.to_string()).unwrap().email, "");
    });
}

#[test]
fn owner_cancel_removes_a_pending_invite_and_a_plain_member_is_forbidden() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let bob = user(&server, 2, "bob@x.eu");
    let carol = user(&server, 3, "carol@x.eu");
    let vault = Uuid::new_v4();
    {
        let mut s = server.borrow_mut();
        s.members.push((vault, alice.id, "owner".into()));
        s.members.push((vault, carol.id, "viewer".into()));
    }
    block_on(async {
        invite(&alice.auth, &vault, "bob@x.eu", Role::Viewer)
            .await
            .unwrap();
        let iid = vault_invites(&alice.auth, &vault).await.unwrap()[0]
            .id
            .clone();
        // A plain member may not cancel; the invite stays.
        let e = cancel_invite(&carol.auth, &vault, &iid).await.unwrap_err();
        assert!(matches!(
            e,
            PassError::Transport(TransportError::Http { status: 403, .. })
        ));
        assert_eq!(vault_invites(&alice.auth, &vault).await.unwrap().len(), 1);
        // An id of another vault is refused client-side.
        assert!(
            cancel_invite(&alice.auth, &Uuid::new_v4(), &iid)
                .await
                .is_err()
        );
        // The owner cancels.
        cancel_invite(&alice.auth, &vault, &iid).await.unwrap();
        assert!(vault_invites(&alice.auth, &vault).await.unwrap().is_empty());
        assert!(
            invites(&bob.auth, &PeerStore::new())
                .await
                .unwrap()
                .is_empty()
        );
    });
}

#[test]
fn an_owner_sees_and_ends_what_a_manager_shared() {
    let server = Rc::new(RefCell::new(Server::vault_shares_on()));
    let alice = user(&server, 1, "alice@x.eu");
    let bob = user(&server, 2, "bob@x.eu");
    let carol = user(&server, 3, "carol@x.eu");
    let vault = Uuid::new_v4();
    let item = Uuid::new_v4();
    let share_id = Uuid::new_v4();
    {
        let mut s = server.borrow_mut();
        s.members.push((vault, alice.id, "owner".into()));
        s.members.push((vault, bob.id, "manager".into()));
        s.vault_shares.push(json!({
            "share_id": share_id, "vault_id": vault, "item_id": item, "shared_by": bob.id,
            "recipient_id": carol.id, "role": "viewer", "status": "active"
        }));
    }
    let mut astore = PeerStore::new();
    block_on(async {
        let fp = safety(&alice.auth, &carol.id.to_string()).await.unwrap().key_fp;
        repin(
            &alice.auth,
            &mut astore,
            "carol@x.eu",
            &carol.id.to_string(),
            true,
            &fp,
        )
        .await
        .unwrap();
        assert!(my_item_shares(&alice.auth, &astore).await.unwrap().is_empty());
        let all = all_item_shares(&alice.auth, &astore).await.unwrap();
        assert_eq!(
            (
                all.len(),
                all[0].share_id.clone(),
                all[0].vault_id,
                all[0].item_id,
                all[0].shared_by.clone(),
                all[0].recipient_email.clone(),
                all[0].recipient_compared
            ),
            (
                1,
                share_id.to_string(),
                vault,
                item,
                bob.id.to_string(),
                "carol@x.eu".into(),
                true
            )
        );
        let of_member =
            member_item_shares(&alice.auth, &astore, &vault, &carol.id.to_string())
                .await
                .unwrap();
        assert_eq!(of_member.len(), 1);
        assert_eq!(of_member[0].shared_by, bob.id.to_string());
        revoke_item_share(&alice.auth, &share_id.to_string())
            .await
            .unwrap();
        assert!(
            all_item_shares(&alice.auth, &astore)
                .await
                .unwrap()
                .is_empty()
        );
    });
}

#[test]
fn an_answer_without_that_list_works() {
    let server = Rc::new(RefCell::new(Server::default()));
    let alice = user(&server, 1, "alice@x.eu");
    let carol = user(&server, 3, "carol@x.eu");
    let vault = Uuid::new_v4();
    let a = Uuid::new_v4();
    let mut cache = MemoryCache::new();
    cache
        .put_item(
            &vault,
            &a,
            CachedItem {
                revision: 1,
                item: login_item("One"),
            },
        )
        .unwrap();
    let mut client = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
    client.set_item_key(vault, a, ItemKey::generate());
    let mut astore = PeerStore::new();
    block_on(async {
        let fp = safety(&alice.auth, &carol.id.to_string()).await.unwrap().key_fp;
        share_item(
            &alice.auth,
            &mut client,
            &mut astore,
            &vault,
            &a,
            "carol@x.eu",
            Role::Viewer,
            true,
            &fp,
        )
        .await
        .unwrap();
        let all = all_item_shares(&alice.auth, &astore).await.unwrap();
        assert_eq!(all.len(), 1);
        assert!(all[0].shared_by.is_empty());
    });
}

#[test]
fn an_item_with_another_key_reaches_a_compared_person() {
    let server = Rc::new(RefCell::new(Server::vault_shares_on()));
    let alice = user(&server, 1, "alice@x.eu");
    let carol = user(&server, 3, "carol@x.eu");
    let vault = Uuid::new_v4();
    let a = Uuid::new_v4();
    let mut cache = MemoryCache::new();
    cache
        .put_item(
            &vault,
            &a,
            CachedItem {
                revision: 1,
                item: login_item("One"),
            },
        )
        .unwrap();
    let mut client = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
    client.set_item_key(vault, a, ItemKey::generate());
    let mut astore = PeerStore::new();
    let cstore = PeerStore::new();
    block_on(async {
        let fp = safety(&alice.auth, &carol.id.to_string()).await.unwrap().key_fp;
        share_item(
            &alice.auth,
            &mut client,
            &mut astore,
            &vault,
            &a,
            "carol@x.eu",
            Role::Viewer,
            true,
            &fp,
        )
        .await
        .unwrap();
        let sid = my_item_shares(&alice.auth, &astore).await.unwrap()[0]
            .share_id
            .clone();
        // The saved item got a new key: the recipient's copy no longer opens with it.
        client.set_item_key(vault, a, ItemKey::generate());
        let e = push_item_shares(&alice.auth, &client, &vault, &a)
            .await
            .unwrap_err();
        assert_eq!((e.to_string(), server.borrow().puts), ("bad format: share_key_changed".into(), 0));
        let n = push_item_shares_with(&alice.auth, &client, &astore, &vault, &a)
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(server.borrow().puts, 1);
        // The recipient opens the new copy with the key handed over.
        let (_, item) = open_shared_item(&carol.auth, &cstore, &sid).await.unwrap();
        assert_eq!(item.title, "One");
    });
}

#[test]
fn a_changed_person_gets_nothing() {
    let server = Rc::new(RefCell::new(Server::vault_shares_on()));
    let alice = user(&server, 1, "alice@x.eu");
    let carol = user(&server, 3, "carol@x.eu");
    let vault = Uuid::new_v4();
    let a = Uuid::new_v4();
    let mut cache = MemoryCache::new();
    cache
        .put_item(
            &vault,
            &a,
            CachedItem {
                revision: 1,
                item: login_item("One"),
            },
        )
        .unwrap();
    let mut client = SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins);
    client.set_item_key(vault, a, ItemKey::generate());
    let mut astore = PeerStore::new();
    block_on(async {
        let fp = safety(&alice.auth, &carol.id.to_string()).await.unwrap().key_fp;
        share_item(
            &alice.auth,
            &mut client,
            &mut astore,
            &vault,
            &a,
            "carol@x.eu",
            Role::Viewer,
            true,
            &fp,
        )
        .await
        .unwrap();
        let wrapped = server.borrow().shares[0].wrapped.clone();
        client.set_item_key(vault, a, ItemKey::generate());
        // No pin at all: nothing is handed over.
        let e = push_item_shares_with(&alice.auth, &client, &PeerStore::new(), &vault, &a)
            .await
            .unwrap_err();
        assert_eq!(e.to_string(), "bad format: share_key_changed");
        // The pinned person's key changed on the server: nothing is handed over either.
        swap_key(&server, &carol);
        let e = push_item_shares_with(&alice.auth, &client, &astore, &vault, &a)
            .await
            .unwrap_err();
        assert_eq!(e.to_string(), "bad format: share_key_changed");
        let s = server.borrow();
        assert_eq!((s.puts, s.shares[0].wrapped.clone()), (0, wrapped));
    });
}
