//! Export against an in-memory server: encrypted file -> open with the password -> same items;
//! wrong password fails; CSV escaping and formula injection.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Cursor;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::PassError;
use beebeeb_pass::TransportError;
use beebeeb_pass::api::*;
use beebeeb_pass::attach;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::export;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, VaultMeta};
use beebeeb_pass::sync::SyncClient;
use uuid::Uuid;

/// Passes the strength gate.
const STRONG: &str = "tulip-gravel-ocean-fabric-hazard";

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
    vaults: Vec<VaultRow>,
    /// vault -> item -> (revision, ciphertext)
    items: BTreeMap<Uuid, BTreeMap<Uuid, (u64, String)>>,
    blobs: BTreeMap<String, BTreeMap<u32, Vec<u8>>>,
}

impl PassTransport for Server {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        Ok(VaultList {
            vaults: self.0.borrow().vaults.clone(),
        })
    }
    async fn create_vault(&self, b: &CreateVault) -> Result<u64, TransportError> {
        let mut s = self.0.borrow_mut();
        s.vaults.push(VaultRow {
            id: b.id,
            role: Role::Owner,
            wrapped_key: b.wrapped_key.clone(),
            encrypted_meta: b.encrypted_meta.clone(),
            revision: 1,
            created_at: None,
            travel_safe: None,
        });
        Ok(1)
    }
    async fn update_vault(&self, _: &Uuid, _: &UpdateVault) -> Result<u64, TransportError> {
        unimplemented!()
    }
    async fn list_items(&self, v: &Uuid, since: u64) -> Result<ItemsResponse, TransportError> {
        let s = self.0.borrow();
        let items = s.items.get(v).map(|m| {
            m.iter()
                .filter(|(_, (r, _))| *r > since)
                .map(|(id, (r, c))| ItemRow {
                    id: *id,
                    revision: *r,
                    deleted: false,
                    ciphertext: Some(c.clone()),
                })
                .collect::<Vec<_>>()
        });
        let items = items.unwrap_or_default();
        let revision = items.iter().map(|i| i.revision).max().unwrap_or(since);
        Ok(ItemsResponse { items, revision })
    }
    async fn put_item(&self, v: &Uuid, item: &Uuid, b: &PutItem) -> Result<u64, TransportError> {
        let mut s = self.0.borrow_mut();
        let m = s.items.entry(*v).or_default();
        let cur = m.get(item).map(|x| x.0).unwrap_or(0);
        if cur != b.base_revision {
            return Err(TransportError::Conflict {
                current_revision: cur,
            });
        }
        m.insert(*item, (cur + 1, b.ciphertext.clone()));
        Ok(cur + 1)
    }
    async fn delete_item(&self, _: &Uuid, _: &Uuid, _: u64) -> Result<u64, TransportError> {
        unimplemented!()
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
            ("POST", [.., "complete"]) => Ok((200, "{}".into())),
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
            _ => Ok(match s.blobs.get(*aid).and_then(|b| b.get(&n)) {
                Some(c) => (200, c.clone()),
                None => (404, vec![]),
            }),
        }
    }
}

struct Env {
    server: Server,
    auth: AuthSession<Server>,
    writer: SyncClient<Server, MemoryCache>,
    vault: Uuid,
    /// (id, item) as saved.
    items: Vec<(Uuid, Item)>,
}

fn login(title: &str, user: &str, pass: &str, notes: &str) -> Item {
    let mut it = Item::new(ItemType::Login, title, 1_000);
    it.fields = vec![
        Field::new("Username", FieldKind::Text, user),
        Field::new("Password", FieldKind::Hidden, pass),
    ];
    it.urls = vec!["https://example.com".into()];
    it.notes = notes.into();
    it.tags = vec!["a".into(), "b".into()];
    it
}

fn env(items: Vec<Item>) -> Env {
    let server = Server::default();
    let mut auth = AuthSession::new(server.clone());
    auth.assume_signed_in();
    auth.unlock(&MasterKey::from_bytes([9u8; 32])).unwrap();
    let mut writer = SyncClient::new(
        server.clone(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    let (vault, _) = block_on(writer.create_new_vault(
        auth.pass_root().unwrap(),
        &VaultMeta {
            name: "Personal".into(),
            icon: "key".into(),
            color: String::new(),
        },
    ))
    .unwrap();
    let mut saved = vec![];
    for it in items {
        let id = Uuid::new_v4();
        let s = block_on(writer.save_item(&vault, &id, it)).unwrap();
        saved.push((id, s.item));
    }
    Env {
        server,
        auth,
        writer,
        vault,
        items: saved,
    }
}

fn fresh(e: &Env) -> SyncClient<Server, MemoryCache> {
    SyncClient::new(
        e.server.clone(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
}

fn enc(e: &Env, ids: &[Uuid], pw: &str) -> Result<Vec<u8>, PassError> {
    block_on(export::export_encrypted(&e.auth, &mut fresh(e), ids, pw))
}

fn csv_of(e: &Env, ids: &[Uuid], tok: &str) -> Result<Vec<u8>, PassError> {
    block_on(export::export_csv(&e.auth, &mut fresh(e), ids, tok))
}

/// Every entry of an encrypted file, by name (one Argon2id run per call).
fn open(file: &[u8], pw: &str) -> Result<BTreeMap<String, Vec<u8>>, PassError> {
    Ok(export::open_file(file, pw)?
        .into_iter()
        .map(|(n, b)| (n, b.to_vec()))
        .collect())
}

fn read_entry(file: &[u8], name: &str, pw: &str) -> Result<Vec<u8>, PassError> {
    open(file, pw)?
        .remove(name)
        .ok_or_else(|| PassError::Format(format!("no entry {name}")))
}

#[test]
fn encrypted_round_trip_with_attachment() {
    let mut e = env(vec![
        login("Mail", "me@x.io", "pw1", "n1"),
        login("Bank", "me", "pw2", "n2"),
    ]);
    let (item_id, _) = e.items[0].clone();
    let bytes: Vec<u8> = (0..70_000u32).map(|i| (i * 7 % 251) as u8).collect();
    block_on(attach::attach_upload(
        &e.auth,
        &mut e.writer,
        &e.vault,
        &item_id,
        "a.bin",
        "application/octet-stream",
        &bytes,
        &mut |_, _| {},
    ))
    .unwrap();
    let expected = e
        .writer
        .cache()
        .get_item(&e.vault, &item_id)
        .unwrap()
        .unwrap()
        .item;
    e.items[0].1 = expected;

    let zip = enc(&e, &[e.vault], STRONG).unwrap();
    let entries = open(&zip, STRONG).unwrap();
    assert_eq!(entries.len(), 2);

    let json: serde_json::Value = serde_json::from_slice(&entries[export::JSON_ENTRY]).unwrap();
    assert_eq!(json["format"], "beebeeb-pass");
    assert_eq!(json["version"], 1);
    let v = &json["vaults"][0];
    assert_eq!(v["id"], e.vault.to_string());
    assert_eq!(v["name"], "Personal");
    let got: BTreeMap<Uuid, Item> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["id"].as_str().unwrap().parse().unwrap(),
                serde_json::from_value(r["item"].clone()).unwrap(),
            )
        })
        .collect();
    let want: BTreeMap<Uuid, Item> = e.items.iter().cloned().collect();
    assert_eq!(got, want);
    assert_eq!(entries[&format!("attachments/{item_id}/0")], bytes);

    // No plaintext in the file; it is the v2 container, not a zip (so no zip tool opens it with the password).
    assert!(
        !zip.windows(4).any(|w| w == b"pw1\0") && !String::from_utf8_lossy(&zip).contains("Bank")
    );
    assert!(export::is_export_file(&zip));
    assert_eq!(&zip[..9], b"BEEBPASS\x02");
    assert!(zip::ZipArchive::new(Cursor::new(&zip[..])).is_err());
}

/// Any changed byte (header, salt, nonce, ciphertext or tag) is refused, never half-read.
#[test]
fn tampered_file_is_refused() {
    let e = env(vec![login("Mail", "u", "p", "")]);
    let file = enc(&e, &[e.vault], STRONG).unwrap();
    // salt, nonce, first ciphertext byte, last tag byte: each fails the AES-GCM tag.
    for at in [12, 26 + 3, 26 + 12, file.len() - 1] {
        let mut bad = file.clone();
        bad[at] ^= 0x01;
        let r = export::open_file(&bad, STRONG);
        assert!(
            matches!(&r, Err(PassError::Auth(m)) if m == "wrong_password_or_damaged"),
            "byte {at}: {:?}",
            r.err()
        );
    }
    // A cut-off file is refused too.
    assert!(export::open_file(&file[..file.len() - 1], STRONG).is_err());
    // Version and kdf id are checked before any work; the magic must match.
    let mut v = file.clone();
    v[8] = 3;
    assert!(
        matches!(export::open_file(&v, STRONG), Err(PassError::Format(m)) if m == "unsupported_export_version")
    );
    let mut k = file.clone();
    k[9] = 9;
    assert!(matches!(
        export::open_file(&k, STRONG),
        Err(PassError::Format(_))
    ));
    let mut magic = file.clone();
    magic[0] = b'X';
    assert!(
        matches!(export::open_file(&magic, STRONG), Err(PassError::Format(m)) if m == "not_export_file")
    );
    // The untouched file still opens.
    assert!(export::open_file(&file, STRONG).is_ok());
}

#[test]
fn wrong_password_fails() {
    let e = env(vec![login("Mail", "u", "p", "")]);
    let zip = enc(&e, &[e.vault], STRONG).unwrap();
    assert!(matches!(
        export::open_file(&zip, "wrong"),
        Err(PassError::Auth(_))
    ));
    assert!(read_entry(&zip, export::JSON_ENTRY, "").is_err());
    // A password differing only by case or a trailing space is another password.
    assert!(read_entry(&zip, export::JSON_ENTRY, &STRONG.to_uppercase()).is_err());
    assert!(read_entry(&zip, export::JSON_ENTRY, &format!("{STRONG} ")).is_err());
    assert!(read_entry(&zip, export::JSON_ENTRY, STRONG).is_ok());
    // An empty export password is refused outright.
    let r = enc(&e, &[e.vault], "");
    assert!(matches!(r, Err(PassError::Format(_))));
}

#[test]
fn unknown_vault_and_no_vault_are_errors() {
    let e = env(vec![]);
    let other = Uuid::new_v4();
    let r = enc(&e, &[other], STRONG);
    assert!(matches!(r, Err(PassError::UnknownVault(v)) if v == other));
    let r = csv_of(&e, &[], "tok");
    assert!(matches!(r, Err(PassError::Format(_))));
}

#[test]
fn csv_needs_token_and_escapes() {
    let mut trashed = login("Gone", "u", "p", "");
    trashed.trashed = Some(5);
    let e = env(vec![
        login("Quote \"q\", comma", "me", "=1+1", "line1\nline2 \"x\""),
        login("+cmd", "-user", "@SUM(A1)", "ok"),
        login("Plain", "alice", "s3cret", ""),
        trashed,
    ]);
    let csv_bytes = |tok: &str| csv_of(&e, &[e.vault], tok);

    assert!(matches!(csv_bytes(""), Err(PassError::Auth(_))));
    assert!(matches!(csv_bytes("  "), Err(PassError::Auth(_))));

    let out = csv_bytes("tok").unwrap();
    let text = String::from_utf8(out.clone()).unwrap();
    assert!(text.starts_with("title,type,username,password,url,totp,notes,tags,vault\n"));
    let mut rd = csv::Reader::from_reader(&out[..]);
    let rows: Vec<csv::StringRecord> = rd.records().map(|r| r.unwrap()).collect();
    assert_eq!(rows.len(), 3, "trashed item is left out");
    let by = |t: &str| {
        rows.iter()
            .find(|r| &r[0] == t || r[0].ends_with(t))
            .unwrap()
            .clone()
    };

    let r = by("comma");
    assert_eq!(&r[0], "Quote \"q\", comma");
    assert_eq!(&r[1], "login");
    assert_eq!(&r[2], "me");
    assert_eq!(&r[3], "=1+1", "a password is never altered");
    assert_eq!(&r[4], "https://example.com");
    assert_eq!(&r[6], "line1\nline2 \"x\"");
    assert_eq!(&r[7], "a;b");
    assert_eq!(&r[8], "Personal");
    // Raw output really quotes and doubles quotes.
    assert!(text.contains("\"Quote \"\"q\"\", comma\""));

    let r = by("cmd");
    assert_eq!((&r[0], &r[2], &r[3]), ("'+cmd", "'-user", "@SUM(A1)"));
    let r = by("Plain");
    assert_eq!((&r[2], &r[3]), ("alice", "s3cret"));
}

#[test]
fn weak_file_password_is_refused() {
    let e = env(vec![login("Mail", "u", "p", "")]);
    for pw in ["password", "123456", "hunter2", "correct horse", "abc12345"] {
        let r = enc(&e, &[e.vault], pw);
        assert!(
            matches!(&r, Err(PassError::Format(m)) if m.contains("weak")),
            "{pw:?} was not refused: {r:?}"
        );
    }
}

#[test]
fn generated_passphrase_is_accepted() {
    use beebeeb_pass::generator::PassphraseOptions;
    let e = env(vec![login("Mail", "u", "p", "")]);
    for _ in 0..20 {
        let pw = PassphraseOptions::default().generate().unwrap();
        export::check_file_password(&pw).unwrap_or_else(|err| panic!("{pw:?} refused: {err}"));
    }
    // One full export with a generated passphrase (each export runs Argon2id once).
    let pw = PassphraseOptions::default().generate().unwrap();
    let zip = enc(&e, &[e.vault], &pw).unwrap();
    assert!(read_entry(&zip, export::JSON_ENTRY, &pw).is_ok());
}

#[test]
fn local_export_includes_attachments_and_cxf_works() {
    use beebeeb_pass::store::{LocalTransport, MemoryBackend};
    let mut auth = AuthSession::new(Server::default());
    auth.assume_signed_in();
    auth.unlock(&MasterKey::from_bytes([5u8; 32])).unwrap();
    let root = auth.pass_root().unwrap();
    let transport = block_on(LocalTransport::open(MemoryBackend::default())).unwrap();
    let mut c = SyncClient::new(transport, MemoryCache::new(), MergePolicy::LastWriterWins);
    let (vault, _) = block_on(c.create_new_vault(
        root,
        &VaultMeta {
            name: "Personal".into(),
            icon: "key".into(),
            color: String::new(),
        },
    ))
    .unwrap();
    let item_id = Uuid::new_v4();
    block_on(c.save_item(&vault, &item_id, login("Mail", "me@x.io", "pw1", "n1"))).unwrap();
    let bytes: Vec<u8> = (0..70_000u32).map(|i| (i * 13 % 251) as u8).collect();
    block_on(attach::upload(
        &mut c,
        &vault,
        &item_id,
        "a.bin",
        "application/octet-stream",
        &bytes,
        &mut |_, _| {},
    ))
    .unwrap();

    let zip = block_on(export::export_encrypted_local(
        root,
        &mut c,
        &[vault],
        STRONG,
    ))
    .unwrap();
    let entries = open(&zip, STRONG).unwrap();
    assert_eq!(entries[&format!("attachments/{item_id}/0")], bytes);
    let json: serde_json::Value = serde_json::from_slice(&entries[export::JSON_ENTRY]).unwrap();
    assert_eq!(
        json["vaults"][0]["items"][0]["item"]["attachments"][0]["name"],
        "a.bin"
    );

    let cxf = block_on(export::export_cxf_local(root, &mut c, &[vault], 5_000)).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&cxf).unwrap();
    assert_eq!(v["accounts"][0]["items"].as_array().unwrap().len(), 1);
}
