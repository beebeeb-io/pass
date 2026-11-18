//! Emergency access and travel mode against a fake server. The fake releases the grantor's wrapped
//! `pass_root` only after the wait/approval, and the grantee can read nothing before that.

use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use beebeeb_core::kdf::MasterKey;
use beebeeb_core::opaque::{derive_x25519_private, derive_x25519_public};
use beebeeb_core::product_keys::{Product, derive_product_key};
use beebeeb_pass::TransportError;
use beebeeb_pass::api::*;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::cache::MemoryCache;
use beebeeb_pass::emergency;
use beebeeb_pass::envelope::{VaultKey, encrypt_item, encrypt_vault_meta, wrap_vault_key};
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, ItemType, VaultMeta};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::travel;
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

const GRANT: &str = "11111111-1111-4111-8111-111111111111";
const GRANT2: &str = "22222222-2222-4222-8222-222222222222";
const GRANTOR: &str = "user-grantor";
const GRANTEE: &str = "user-grantee";

#[derive(Default)]
struct State {
    calls: Vec<(String, String, Option<String>)>,
    released: bool,
    wrapped_root: Option<String>,
    vault: Option<(Uuid, String, String, Uuid, String)>, // vault, wrapped_key, meta, item, ciphertext
    travel: bool,
}

#[derive(Clone, Default)]
struct Server(Rc<RefCell<State>>);

fn pubkey(master: &MasterKey) -> String {
    STANDARD.encode(derive_x25519_public(&derive_x25519_private(master)))
}

impl HttpDriver for Server {
    async fn request(&self, m: &str, p: &str, b: Option<String>) -> Result<(u16, String), TransportError> {
        let mut s = self.0.borrow_mut();
        s.calls.push((m.into(), p.into(), b.clone()));
        let ok = |t: String| Ok((200, t));
        match (m, p) {
            ("GET", "/v1/pass/emergency") => ok(format!(
                r#"{{"granted":[{{"id":"{GRANT}","wait_days":7,"status":"accepted","created_at":0,"requested_at":1,"release_at":604801,"released":false,"grantee_id":"{GRANTEE}"}}],"received":[{{"id":"{GRANT2}","wait_days":3,"status":"approved","created_at":0,"requested_at":null,"release_at":null,"released":true,"grantor_id":"{GRANTOR}"}}]}}"#
            )),
            ("GET", "/v1/auth/public-key/user-grantor") => ok(format!(r#"{{"user_id":"{GRANTOR}","public_key":"{}"}}"#, pubkey(&grantor_master()))),
            ("GET", "/v1/auth/public-key/user-grantee") => ok(format!(r#"{{"user_id":"{GRANTEE}","public_key":"{}"}}"#, pubkey(&grantee_master()))),
            ("POST", p) if p == format!("/v1/pass/emergency/{GRANT}/confirm") => {
                let v: serde_json::Value = serde_json::from_str(&b.unwrap()).unwrap();
                s.wrapped_root = Some(v["wrapped_root"].as_str().unwrap().into());
                ok("{}".into())
            }
            ("POST", p) if p.ends_with("/request") || p.ends_with("/decide") => {
                s.released = true;
                ok("{}".into())
            }
            ("GET", p) if p == format!("/v1/pass/emergency/{GRANT}/key") => {
                if !s.released {
                    return Ok((403, r#"{"error":"not_released"}"#.into()));
                }
                ok(format!(r#"{{"wrapped_root":"{}","grantor_id":"{GRANTOR}"}}"#, s.wrapped_root.clone().unwrap()))
            }
            ("GET", p) if p == format!("/v1/pass/emergency/{GRANT}/vaults") => {
                assert!(s.released, "vault list requested before release");
                let (v, wk, meta, ..) = s.vault.clone().unwrap();
                ok(format!(r#"{{"vaults":[{{"id":"{v}","wrapped_key":"{wk}","encrypted_meta":"{meta}","revision":1}}]}}"#))
            }
            ("GET", p) if p.contains("/vaults/") && p.ends_with("/items") => {
                assert!(s.released, "items requested before release");
                let (_, _, _, i, ct) = s.vault.clone().unwrap();
                ok(format!(r#"{{"items":[{{"id":"{i}","revision":1,"deleted":false,"ciphertext":"{ct}"}}],"revision":1}}"#))
            }
            ("GET", "/v1/pass/settings") => ok(format!(r#"{{"travel_mode":{}}}"#, s.travel)),
            ("PUT", "/v1/pass/settings/travel") | ("PUT", _) => ok("{}".into()),
            _ => Ok((404, "nope".into())),
        }
    }
}

fn grantor_master() -> MasterKey {
    MasterKey::from_bytes([1u8; 32])
}
fn grantee_master() -> MasterKey {
    MasterKey::from_bytes([2u8; 32])
}

fn session(srv: &Server, master: &MasterKey) -> AuthSession<Server> {
    let mut a = AuthSession::new(srv.clone());
    a.assume_signed_in();
    a.unlock(master).unwrap();
    a
}

struct NoTransport;
impl PassTransport for NoTransport {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> { panic!("emergency_open must not touch the sync transport") }
    async fn create_vault(&self, _: &CreateVault) -> Result<u64, TransportError> { panic!("write") }
    async fn update_vault(&self, _: &Uuid, _: &UpdateVault) -> Result<u64, TransportError> { panic!("write") }
    async fn list_items(&self, _: &Uuid, _: u64) -> Result<ItemsResponse, TransportError> { panic!("own sync") }
    async fn put_item(&self, _: &Uuid, _: &Uuid, _: &PutItem) -> Result<u64, TransportError> { panic!("write") }
    async fn delete_item(&self, _: &Uuid, _: &Uuid, _: u64) -> Result<u64, TransportError> { panic!("write") }
}

fn seed(srv: &Server) -> Uuid {
    let root = derive_product_key(&grantor_master(), Product::Pass).unwrap();
    let (vid, iid) = (Uuid::new_v4(), Uuid::new_v4());
    let vk = VaultKey::generate();
    let wrapped = wrap_vault_key(&root, &vid, &vk).unwrap();
    let meta = encrypt_vault_meta(&vk, &vid, &VaultMeta { name: "Family".into(), icon: String::new(), color: String::new() }).unwrap();
    let item = encrypt_item(&vk, &vid, &iid, &Item::new(ItemType::Login, "Bank", 1)).unwrap();
    srv.0.borrow_mut().vault = Some((vid, STANDARD.encode(wrapped), STANDARD.encode(meta), iid, STANDARD.encode(item)));
    vid
}

fn client() -> SyncClient<NoTransport, MemoryCache> {
    SyncClient::new(NoTransport, MemoryCache::new(), MergePolicy::LastWriterWins)
}

#[test]
fn grantee_reads_only_after_the_server_releases_the_key() {
    let srv = Server::default();
    let vid = seed(&srv);
    let grantor = session(&srv, &grantor_master());
    let grantee = session(&srv, &grantee_master());

    let grants = block_on(emergency::emergency_list(&grantor)).unwrap();
    assert_eq!((grants[0].mine, grants[0].wait_days, grants[0].status.as_str()), (true, 7, "accepted"));
    assert_eq!(grants[0].requested_at, Some(1000));
    assert_eq!((grants[1].id.as_str(), grants[1].mine, grants[1].status.as_str(), grants[1].requested_at), (GRANT2, false, "released", None));

    block_on(emergency::emergency_confirm(&grantor, GRANT)).unwrap();
    // The wrapped root is opaque to the server: it is not the raw pass_root.
    let root = derive_product_key(&grantor_master(), Product::Pass).unwrap();
    assert!(!STANDARD.decode(srv.0.borrow().wrapped_root.clone().unwrap()).unwrap().windows(32).any(|w| w == root.as_bytes()));

    // Not released: the key call is refused and nothing else is fetched.
    srv.0.borrow_mut().calls.clear();
    let mut c = client();
    let err = block_on(emergency::emergency_open(&grantee, &mut c, GRANT)).unwrap_err();
    assert!(matches!(err, beebeeb_pass::PassError::Transport(TransportError::Http { status: 403, .. })));
    assert!(srv.0.borrow().calls.iter().all(|(_, p, _)| p.ends_with("/key")), "only the key was asked for");

    // Released (wait over or approved): the grantee opens the grantor's vault.
    block_on(emergency::emergency_request(&grantee, GRANT)).unwrap();
    let vaults = block_on(emergency::emergency_open(&grantee, &mut c, GRANT)).unwrap();
    assert_eq!(vaults.len(), 1);
    assert_eq!((vaults[0].vault_id, vaults[0].name.as_str()), (vid, "Family"));
    assert_eq!(vaults[0].items[0].1.title, "Bank");
    // read-only: no write method after the release
    assert!(srv.0.borrow().calls.iter().filter(|(m, ..)| m != "GET").all(|(_, p, _)| p.ends_with("/request")));

    // A third account cannot open the same grant with the wrapped key.
    let other = session(&srv, &MasterKey::from_bytes([3u8; 32]));
    assert!(block_on(emergency::emergency_open(&other, &mut c, GRANT)).is_err());
}

#[test]
fn accept_posts_to_the_grant() {
    let srv = Server::default();
    let a = session(&srv, &grantee_master());
    let _ = block_on(emergency::emergency_accept(&a, GRANT)); // the stub answers 404; only the call matters
    let c = srv.0.borrow().calls.last().cloned().unwrap();
    assert_eq!((c.0.as_str(), c.1.as_str(), c.2), ("POST", format!("/v1/pass/emergency/{GRANT}/accept").as_str(), None));
}

#[test]
fn decide_and_bad_ids() {
    let srv = Server::default();
    let a = session(&srv, &grantor_master());
    block_on(emergency::emergency_decide(&a, GRANT, true)).unwrap();
    let c = srv.0.borrow().calls.last().cloned().unwrap();
    assert_eq!(c.1, format!("/v1/pass/emergency/{GRANT}/decide"));
    assert_eq!(c.2.as_deref(), Some(r#"{"approve":true}"#));
    assert!(block_on(emergency::emergency_decide(&a, "../x", true)).is_err());
    assert!(block_on(emergency::emergency_invite(&a, "nope", 7)).is_err());
}

#[test]
fn travel_calls_carry_the_token() {
    let srv = Server::default();
    let a = session(&srv, &grantor_master());
    assert!(!block_on(travel::travel_state(&a)).unwrap());
    block_on(travel::travel_set(&a, false, Some("tok123"))).unwrap();
    block_on(travel::travel_set(&a, true, None)).unwrap();
    // off without a token never leaves the device
    let n = srv.0.borrow().calls.len();
    assert!(block_on(travel::travel_set(&a, false, None)).is_err());
    assert_eq!(srv.0.borrow().calls.len(), n);
    let vid = Uuid::new_v4();
    block_on(travel::vault_travel_safe(&a, &vid, true)).unwrap();
    let s = srv.0.borrow();
    assert_eq!(s.calls[1].2.as_deref(), Some(r#"{"confirm_token":"tok123","on":false}"#));
    assert_eq!(s.calls[2].2.as_deref(), Some(r#"{"on":true}"#));
    assert_eq!((s.calls[3].0.as_str(), s.calls[3].1.as_str()), ("PUT", format!("/v1/pass/vaults/{vid}/travel").as_str()));
    assert_eq!(s.calls[3].2.as_deref(), Some(r#"{"safe":true}"#));
}
