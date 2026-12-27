//! One-time codes in emergency access against a fake server: the owner's mark in and out, what the contact's view leaves
//! out, and the confirm that locks the Beebeeb Pass entry first.

use std::cell::RefCell;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::opaque::{derive_x25519_private, derive_x25519_public};
use beebeeb_core::product_keys::{Product, derive_product_key};
use beebeeb_pass::api::*;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::emergency::{EmergencyVault, Grant, emergency_open, emergency_safety_number};
use beebeeb_pass::emergency_codes::{META_CODES, confirm_with_codes, list_with_codes, set_codes};
use beebeeb_pass::envelope::{
    VaultKey, encrypt_item, open_vault_meta_raw, seal_vault_meta_raw, unwrap_vault_key,
    wrap_vault_key,
};
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType};
use beebeeb_pass::peers::PeerStore;
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::{PassError, TransportError};
use serde_json::{Map, Value, json};
use uuid::Uuid;

const GRANT: &str = "11111111-1111-4111-8111-111111111111";
const OWNER: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const CONTACT: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

struct Vault {
    row: VaultRow,
    shared: bool,
    items: Vec<ItemRow>,
}

#[derive(Default)]
struct State {
    vaults: Vec<Vault>,
    status: &'static str,
    travel: bool,
    wrapped_root: Option<String>,
    /// So many writes of a vault's data meet another device first.
    conflicts: u32,
    refuse_items: bool,
}

/// The shared state and the user this session is signed in as.
#[derive(Clone)]
struct Server(Rc<RefCell<State>>, &'static str);

type Client = SyncClient<Server, MemoryCache>;

fn master(user: &str) -> MasterKey {
    MasterKey::from_bytes([if user == OWNER { 1 } else { 2 }; 32])
}

impl HttpDriver for Server {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let mut s = self.0.borrow_mut();
        let grant = format!("/v1/pass/emergency/{GRANT}");
        let answer = match (method, path) {
            ("GET", "/v1/pass/emergency") => {
                let row = json!({"id": GRANT, "email": "c@beebeeb.io", "wait_days": 7, "status": s.status,
                    "grantor_id": OWNER, "grantee_id": CONTACT});
                if self.1 == OWNER {
                    json!({"granted": [row], "received": []})
                } else {
                    json!({"granted": [], "received": [row]})
                }
            }
            ("GET", "/v1/pass/settings") => json!({"travel_mode": s.travel}),
            ("GET", "/v1/auth/me") => json!({"user_id": self.1}),
            ("GET", p) if p.starts_with("/v1/auth/public-key/") => {
                let private = derive_x25519_private(&master(&p["/v1/auth/public-key/".len()..]));
                json!({"public_key": b64(&derive_x25519_public(&private))})
            }
            ("GET", p) if p.ends_with("/members") => {
                let v = s.vaults.iter().find(|v| p.contains(&v.row.id.to_string()));
                let mut members = vec![json!({"user_id": OWNER, "email": "", "role": "owner"})];
                if v.unwrap().shared {
                    members.push(json!({"user_id": CONTACT, "email": "", "role": "viewer"}));
                }
                json!({"members": members, "invites": []})
            }
            ("POST", p) if p == format!("{grant}/confirm") => {
                let v: Value = serde_json::from_str(&body.unwrap()).unwrap();
                s.wrapped_root = v["wrapped_root"].as_str().map(str::to_string);
                s.status = "confirmed";
                json!({})
            }
            ("GET", p) if p == format!("{grant}/key") => {
                json!({"wrapped_root": s.wrapped_root, "grantor_id": OWNER})
            }
            ("GET", p) if p == format!("{grant}/vaults") => {
                json!({"vaults": s.vaults.iter().map(|v| &v.row).collect::<Vec<_>>()})
            }
            ("GET", p) if p.ends_with("/items") => {
                let v = s.vaults.iter().find(|v| p.contains(&v.row.id.to_string()));
                json!({"items": v.unwrap().items})
            }
            _ => return Ok((404, "{}".into())),
        };
        Ok((200, answer.to_string()))
    }
}

impl PassTransport for Server {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        let s = self.0.borrow();
        Ok(VaultList {
            vaults: s.vaults.iter().map(|v| v.row.clone()).collect(),
        })
    }
    async fn create_vault(&self, _: &CreateVault) -> Result<u64, TransportError> {
        panic!("no vault is made here")
    }
    async fn update_vault(&self, id: &Uuid, body: &UpdateVault) -> Result<u64, TransportError> {
        let s = &mut *self.0.borrow_mut();
        let row = &mut s.vaults.iter_mut().find(|v| v.row.id == *id).unwrap().row;
        if s.conflicts > 0 {
            s.conflicts -= 1;
            row.revision += 1;
        }
        if body.base_revision != row.revision {
            return Err(TransportError::Conflict {
                current_revision: row.revision,
            });
        }
        row.encrypted_meta = body.encrypted_meta.clone();
        row.revision += 1;
        Ok(row.revision)
    }
    async fn list_items(&self, id: &Uuid, _: u64) -> Result<ItemsResponse, TransportError> {
        let s = self.0.borrow();
        let v = s.vaults.iter().find(|v| v.row.id == *id).unwrap();
        Ok(ItemsResponse {
            items: v.items.clone(),
            revision: v.items.iter().map(|i| i.revision).max().unwrap_or(1),
        })
    }
    async fn put_item(&self, id: &Uuid, item: &Uuid, b: &PutItem) -> Result<u64, TransportError> {
        let mut s = self.0.borrow_mut();
        if s.refuse_items {
            return Err(TransportError::Http {
                status: 500,
                body: "{}".into(),
            });
        }
        let v = s.vaults.iter_mut().find(|v| v.row.id == *id).unwrap();
        let row = v.items.iter_mut().find(|i| i.id == *item).unwrap();
        assert_eq!(row.revision, b.base_revision);
        row.ciphertext = Some(b.ciphertext.clone());
        row.revision += 1;
        Ok(row.revision)
    }
    async fn delete_item(&self, _: &Uuid, _: &Uuid, _: u64) -> Result<u64, TransportError> {
        panic!("nothing is deleted here")
    }
}

/// An own vault with `items`, and a key in its data that this client does not know.
fn vault(srv: &Server, name: &str, shared: bool, items: &[&Item]) -> Vec<Uuid> {
    let root = derive_product_key(&master(OWNER), Product::Pass).unwrap();
    let (id, key) = (Uuid::new_v4(), VaultKey::generate());
    let meta: Map<String, Value> = [("name", name), ("later", "kept")]
        .map(|(k, v)| (k.to_string(), v.into()))
        .into_iter()
        .collect();
    let rows: Vec<ItemRow> = items
        .iter()
        .map(|item| {
            let item_id = Uuid::new_v4();
            ItemRow {
                id: item_id,
                revision: 1,
                deleted: false,
                ciphertext: Some(b64(&encrypt_item(&key, &id, &item_id, item).unwrap())),
            }
        })
        .collect();
    let ids = rows.iter().map(|r| r.id).collect();
    srv.0.borrow_mut().vaults.push(Vault {
        row: VaultRow {
            id,
            role: Role::Owner,
            wrapped_key: b64(&wrap_vault_key(&root, &id, &key).unwrap()),
            encrypted_meta: b64(&seal_vault_meta_raw(&key, &id, &meta).unwrap()),
            revision: 1,
            created_at: None,
            travel_safe: None,
        },
        shared,
        items: rows,
    });
    ids
}

/// The data of vault `n` as it stands on the server.
fn data(srv: &Server, n: usize) -> Map<String, Value> {
    let root = derive_product_key(&master(OWNER), Product::Pass).unwrap();
    let row = srv.0.borrow().vaults[n].row.clone();
    let key = unwrap_vault_key(&root, &row.id, &unb64(&row.wrapped_key).unwrap()).unwrap();
    open_vault_meta_raw(&key, &row.id, &unb64(&row.encrypted_meta).unwrap()).unwrap()
}

fn setup(status: &'static str) -> (Server, AuthSession<Server>, Client) {
    let srv = Server(Rc::default(), OWNER);
    srv.0.borrow_mut().status = status;
    let (auth, client) = sign_in(&srv, OWNER);
    (srv, auth, client)
}

fn sign_in(srv: &Server, user: &'static str) -> (AuthSession<Server>, Client) {
    let srv = Server(srv.0.clone(), user);
    let mut auth = AuthSession::new(srv.clone());
    auth.assume_signed_in();
    auth.unlock(&master(user)).unwrap();
    let client = SyncClient::new(srv, MemoryCache::new(), MergePolicy::LastWriterWins)
        .with_entry_key(auth.entry_key());
    (auth, client)
}

fn grant(auth: &AuthSession<Server>, client: &Client) -> Grant {
    block_on(list_with_codes(auth, client)).unwrap().remove(0)
}

fn confirm(auth: &AuthSession<Server>, client: &mut Client) -> Result<bool, PassError> {
    let shown = block_on(emergency_safety_number(auth, GRANT)).unwrap();
    let mut store = PeerStore::new();
    let fp = &shown.key_fp;
    block_on(confirm_with_codes(
        auth, client, &mut store, GRANT, true, fp,
    ))
}

fn open(srv: &Server) -> Vec<EmergencyVault> {
    let (auth, mut client) = sign_in(srv, CONTACT);
    block_on(emergency_open(&auth, &mut client, &PeerStore::new(), GRANT)).unwrap()
}

#[test]
fn the_mark_goes_in_and_out() {
    let (srv, auth, client) = setup("confirmed");
    vault(&srv, "Family", true, &[]);
    vault(&srv, "Personal", false, &[]);
    assert_eq!(grant(&auth, &client).codes, Some(false));

    // Another device changes the vault in between: read again.
    srv.0.borrow_mut().conflicts = 2;
    block_on(set_codes(&auth, &client, GRANT, true)).unwrap();
    let personal = data(&srv, 1);
    assert_eq!(personal[META_CODES], json!([GRANT]));
    assert_eq!(
        (&personal["name"], &personal["later"]),
        (&json!("Personal"), &json!("kept"))
    );
    assert!(
        !data(&srv, 0).contains_key(META_CODES),
        "not where others read it"
    );
    assert_eq!(grant(&auth, &client).codes, Some(true));

    block_on(set_codes(&auth, &client, GRANT, false)).unwrap();
    assert!(!data(&srv, 1).contains_key(META_CODES));
    assert_eq!(grant(&auth, &client).codes, Some(false));

    // Never through: an error, and nothing is said to be left out.
    block_on(set_codes(&auth, &client, GRANT, true)).unwrap();
    srv.0.borrow_mut().conflicts = 9;
    assert!(block_on(set_codes(&auth, &client, GRANT, false)).is_err());
    assert_eq!(grant(&auth, &client).codes, Some(true));
}

#[test]
fn only_shared_vaults_take_the_mark_in_the_first() {
    let (srv, auth, client) = setup("requested");
    vault(&srv, "Family", true, &[]);
    vault(&srv, "Work", true, &[]);
    block_on(set_codes(&auth, &client, GRANT, true)).unwrap();
    assert!(data(&srv, 0).contains_key(META_CODES) && !data(&srv, 1).contains_key(META_CODES));
}

#[test]
fn nothing_is_said_or_written_when_it_is_not_known() {
    let (srv, auth, client) = setup("confirmed");
    // No vault in the answer: not known, and the list still comes.
    let g = grant(&auth, &client);
    assert_eq!((g.codes, g.travel), (None, false));
    vault(&srv, "Personal", false, &[]);
    srv.0.borrow_mut().travel = true;
    let g = grant(&auth, &client);
    assert_eq!((g.codes, g.travel), (None, true));
    let e = block_on(set_codes(&auth, &client, GRANT, true)).unwrap_err();
    assert!(matches!(e, PassError::Auth(c) if c == "travel_mode"));
    // Not confirmed yet: no question about codes, and no mark.
    srv.0.borrow_mut().travel = false;
    srv.0.borrow_mut().status = "accepted";
    assert_eq!(grant(&auth, &client).codes, None);
    assert!(block_on(set_codes(&auth, &client, GRANT, true)).is_err());
    assert!(!data(&srv, 0).contains_key(META_CODES));
}

fn entry() -> Item {
    let mut it = Item::new(ItemType::Account, "Beebeeb Pass", 1);
    it.fields = vec![
        Field::new("Email", FieldKind::Email, "o@beebeeb.io"),
        Field::new("Password", FieldKind::Hidden, "entry-pw"),
    ];
    it
}

fn login(title: &str, url: &str, totp: bool) -> Item {
    let mut it = Item::new(ItemType::Login, title, 1);
    it.urls.push(url.into());
    it.fields = vec![Field::new("Password", FieldKind::Hidden, "pw")];
    it.totp = totp.then(|| "otpauth://totp/x?secret=GEZDGNBV".into());
    it
}

#[test]
fn the_contact_sees_no_entry_and_codes_only_with_the_mark() {
    let (srv, auth, mut client) = setup("accepted");
    let items = [
        entry(),
        login("Bank", "https://bank.example.com", true),
        login("Beebeeb", "https://app.beebeeb.io", true),
        login("Forum", "https://forum.example.com", false),
    ];
    let ids = vault(&srv, "Personal", false, &items.each_ref());
    vault(&srv, "Second", false, &[]);
    assert!(confirm(&auth, &mut client).unwrap());
    let seen = |v: &EmergencyVault| {
        let of = |n: usize| {
            v.items
                .iter()
                .find(|(id, _)| *id == ids[n])
                .map(|(_, i)| i.clone())
        };
        assert!(of(0).is_none(), "the entry");
        let home = of(2).unwrap();
        assert!(home.fields[0].value.is_empty() && home.totp.is_none());
        assert_eq!(v.account, [ids[2]]);
        assert_eq!(of(3).unwrap(), items[3]);
        let bank = of(1).unwrap();
        assert_eq!(bank.fields[0].value, "pw");
        bank.totp.is_some()
    };

    block_on(set_codes(&auth, &client, GRANT, false)).unwrap();
    let vaults = open(&srv);
    assert!(!seen(&vaults[0]));
    assert_eq!(vaults[0].held, [ids[1]]);

    block_on(set_codes(&auth, &client, GRANT, true)).unwrap();
    // The mark in one vault, here the last, is a yes for all of them.
    let first = srv.0.borrow().vaults[0].row.clone();
    let last = data(&srv, 1);
    assert_eq!(last[META_CODES], json!([GRANT]));
    let root = derive_product_key(&master(OWNER), Product::Pass).unwrap();
    let key = unwrap_vault_key(&root, &first.id, &unb64(&first.wrapped_key).unwrap()).unwrap();
    let mut meta = data(&srv, 0);
    meta.remove(META_CODES);
    srv.0.borrow_mut().vaults[0].row.encrypted_meta =
        b64(&seal_vault_meta_raw(&key, &first.id, &meta).unwrap());
    let vaults = open(&srv);
    assert!(seen(&vaults[0]) && vaults[0].held.is_empty());
}

#[test]
fn in_a_shared_vault_only_the_owners_own_entry_is_written() {
    let (srv, auth, mut client) = setup("accepted");
    let words = "legal winner thank year wave sausage worth useful legal winner thank yellow";
    let mut own = entry();
    own.fields
        .push(Field::new("Master key", FieldKind::Hidden, words));
    let mut theirs = own.clone();
    own.fields
        .push(Field::new("User ID", FieldKind::Text, OWNER));
    theirs
        .fields
        .push(Field::new("User ID", FieldKind::Text, CONTACT));
    let ids = vault(&srv, "Family", true, &[&own, &theirs]);
    let family = srv.0.borrow().vaults[0].row.id;
    assert!(confirm(&auth, &mut client).unwrap());
    let revision = |id: &Uuid| {
        let s = srv.0.borrow();
        let row = s.vaults[0].items.iter().find(|r| r.id == *id);
        row.unwrap().revision
    };
    let before = revision(&ids[1]);
    assert!(revision(&ids[0]) > 1, "the own one");
    theirs.favorite = true;
    let r = block_on(client.save_item(&family, &ids[1], theirs));
    assert!(matches!(r, Err(PassError::Auth(c)) if c == "key_entry_not_yours"));
    assert_eq!(revision(&ids[1]), before);
}

#[test]
fn a_locked_entry_of_another_person_comes_out_of_the_trash_with_its_blocks() {
    let (srv, auth, mut client) = setup("accepted");
    let block = json!(["bbk1.of-another-master-key"]);
    let mut theirs = entry();
    theirs.fields.truncate(1);
    theirs
        .fields
        .push(Field::new("User ID", FieldKind::Text, CONTACT));
    theirs.extra.insert("bb_sealed".into(), block.clone());
    theirs.trashed = Some(9);
    let ids = vault(&srv, "Family", true, &[&theirs]);
    let family = srv.0.borrow().vaults[0].row.id;
    assert!(confirm(&auth, &mut client).unwrap());
    let base = srv.0.borrow().vaults[0].items[0].revision;
    assert_eq!(base, 1, "not written by itself");
    // Not with a password of this account on it.
    let mut more = theirs.clone();
    more.fields
        .push(Field::new("Password", FieldKind::Hidden, "pw"));
    let r = block_on(client.save_item(&family, &ids[0], more));
    assert!(matches!(r, Err(PassError::Auth(c)) if c == "key_entry_not_yours"));

    block_on(client.restore_item(&family, &ids[0], base)).unwrap();
    client.cache_mut().set_vault_revision(&family, 0).unwrap();
    block_on(client.pull(&family)).unwrap();
    let got = client.cache().get_item(&family, &ids[0]).unwrap().unwrap();
    assert_eq!((got.item.trashed, got.revision), (None, 2));
    assert_eq!(got.item.extra["bb_sealed"], block);
}

#[test]
fn confirm_waits_until_the_entry_is_locked() {
    let (srv, auth, mut client) = setup("accepted");
    vault(&srv, "Personal", false, &[&entry()]);
    srv.0.borrow_mut().refuse_items = true;
    assert!(confirm(&auth, &mut client).is_err());
    assert!(srv.0.borrow().wrapped_root.is_none(), "nothing is given");
    assert!(!data(&srv, 0).contains_key(META_CODES));

    srv.0.borrow_mut().refuse_items = false;
    assert!(confirm(&auth, &mut client).unwrap());
    assert!(srv.0.borrow().wrapped_root.is_some());
    assert_eq!(srv.0.borrow().vaults[0].items[0].revision, 2);
    assert_eq!(grant(&auth, &client).codes, Some(true));
}
