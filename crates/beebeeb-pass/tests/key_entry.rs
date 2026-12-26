//! The key entry ("Beebeeb Pass", epic Interfaces "Key entry"): words written only when they open this master key,
//! one entry through Turn on sync, idempotent, and it never leaves through share, Send, CSV, CXF or an invite.

use std::cell::RefCell;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::recovery::generate_recovery_phrase;
use beebeeb_pass::api::{PassTransport, Role, UpdateVault};
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::cache::MemoryCache;
use beebeeb_pass::entry_seal::EntryKeySlot;
use beebeeb_pass::envelope::{open_vault_meta_raw, seal_vault_meta_raw};
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{
    AccountEntry, Field, FieldKind, Item, ItemType, KEY_ENTRY_PROTECTED, KEY_ENTRY_TITLE,
    KeyEntryUpdate, VaultMeta, key_entry_words, normalize_words,
};
use beebeeb_pass::store::{LocalTransport, MemoryBackend};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::upgrade::{self, DuplicateRule, Journal, MASTER_KEY_MISMATCH, Target};
use beebeeb_pass::{PassError, TransportError, export, peers::PeerStore, send, share};
use uuid::Uuid;

type Client = SyncClient<LocalTransport<MemoryBackend>, MemoryCache>;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Records every request; answers 200 `{}`.
#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Vec<(String, String)>>>);

impl HttpDriver for Fake {
    async fn request(
        &self,
        m: &str,
        p: &str,
        _: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.0.borrow_mut().push((m.into(), p.into()));
        Ok((200, "{}".into()))
    }
}

fn auth(master: &MasterKey) -> (AuthSession<Fake>, Fake) {
    let fake = Fake::default();
    let mut a = AuthSession::new(fake.clone());
    a.assume_signed_in();
    a.unlock(master).unwrap();
    (a, fake)
}

fn client(master: &MasterKey) -> Client {
    let t = block_on(LocalTransport::open(MemoryBackend::default())).unwrap();
    SyncClient::new(t, MemoryCache::new(), MergePolicy::LastWriterWins)
        .with_entry_key(EntryKeySlot::of(master))
}

fn vault(c: &mut Client, a: &AuthSession<Fake>, name: &str) -> Uuid {
    let meta = VaultMeta {
        name: name.into(),
        icon: String::new(),
        color: String::new(),
    };
    block_on(c.create_new_vault(a.pass_root().unwrap(), &meta))
        .unwrap()
        .0
}

fn login(title: &str) -> Item {
    let mut it = Item::new(ItemType::Login, title, 1);
    it.fields = vec![
        Field::new("Username", FieldKind::Text, "me@x.io"),
        Field::new("Password", FieldKind::Hidden, "pw"),
    ];
    it
}

/// Live key entries of a vault, opened.
fn entries(c: &Client, v: &Uuid) -> Vec<(Uuid, Item)> {
    let (_, rows) = block_on(c.fetch_since(v, 0)).unwrap();
    rows.into_iter()
        .filter_map(|r| Some((r.id, r.item?)))
        .filter(|(_, i)| i.is_key_entry())
        .collect()
}

fn revision(c: &Client, v: &Uuid) -> u64 {
    block_on(c.fetch_since(v, 0)).unwrap().0
}

fn ensure(
    c: &mut Client,
    vaults: &[Uuid],
    master: &MasterKey,
    sealed: Option<&str>,
    offered: Option<&str>,
    fields: KeyEntryUpdate<'_>,
) -> Result<upgrade::KeyEntryState, PassError> {
    block_on(upgrade::ensure_key_entry(
        c, vaults, master, sealed, offered, fields, 1_000,
    ))
}

fn is_code(r: Result<impl Sized, PassError>, code: &str) -> bool {
    matches!(r, Err(PassError::Auth(c)) if c == code)
}

#[test]
fn words_are_written_only_when_they_open_this_master_key() {
    let (phrase, master) = generate_recovery_phrase().unwrap();
    let (other, _) = generate_recovery_phrase().unwrap();
    let (a, _) = auth(&master);
    let mut c = client(&master);
    let v = vault(&mut c, &a, "Personal");
    let before = revision(&c, &v);
    let none = KeyEntryUpdate::default();
    // Another key's words, or no phrase at all: refused, nothing written.
    assert!(is_code(
        ensure(&mut c, &[v], &master, None, Some(&other), none),
        MASTER_KEY_MISMATCH
    ));
    assert!(is_code(
        ensure(&mut c, &[v], &master, None, Some("not a phrase"), none),
        MASTER_KEY_MISMATCH
    ));
    assert!(entries(&c, &v).is_empty());
    assert_eq!(revision(&c, &v), before);

    // The right words, typed messily: written, normalised.
    let messy = format!("  {}\n", phrase.to_uppercase());
    let s = ensure(&mut c, &[v], &master, None, Some(&messy), none).unwrap();
    assert!(s.written && s.summary.has_words && !s.summary.has_account);
    let got = entries(&c, &v);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].1.title, KEY_ENTRY_TITLE);
    assert_eq!(
        key_entry_words(&got[0].1).unwrap().as_str(),
        normalize_words(&phrase).as_str()
    );

    // A second call, and a call with no words: nothing written, the words stay.
    let rev = revision(&c, &v);
    let again = ensure(&mut c, &[v], &master, None, Some(&phrase), none).unwrap();
    assert!(!again.written && again.summary.has_words);
    let bare = ensure(&mut c, &[v], &master, None, None, none).unwrap();
    assert!(!bare.written && bare.summary.has_words);
    assert_eq!(revision(&c, &v), rev);
    // Wrong words against an entry that has the right ones: refused, the entry untouched.
    assert!(is_code(
        ensure(&mut c, &[v], &master, None, Some(&other), none),
        MASTER_KEY_MISMATCH
    ));
    assert_eq!(revision(&c, &v), rev);
}

#[test]
fn a_c2_entry_is_retitled_not_doubled_and_the_entry_stays_in_its_vault() {
    let (phrase, master) = generate_recovery_phrase().unwrap();
    let (a, _) = auth(&master);
    let mut c = client(&master);
    let first = vault(&mut c, &a, "First");
    let holder = vault(&mut c, &a, "Holder");
    // The c2 shape: titled with the email, account fields, no words.
    let mut old = Item::new(ItemType::Account, "a@example.org", 5);
    old.fields = vec![
        Field::new("Email", FieldKind::Email, "a@example.org"),
        Field::new("API base", FieldKind::Url, "https://api.example.org"),
        Field::new("User ID", FieldKind::Text, "u-1"),
        Field::new("Created", FieldKind::Text, "5"),
    ];
    let id = Uuid::new_v4();
    block_on(c.save_item(&holder, &id, old)).unwrap();
    let s = ensure(
        &mut c,
        &[first, holder],
        &master,
        Some(&phrase),
        None,
        KeyEntryUpdate::default(),
    )
    .unwrap();
    assert_eq!((s.vault, s.id), (holder, id));
    assert!(s.summary.has_words && s.summary.has_account && s.written);
    assert_eq!(s.summary.created_ms, 5);
    assert!(entries(&c, &first).is_empty());
    let got = entries(&c, &holder);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].1.title, KEY_ENTRY_TITLE);
    // Still the account entry c2 readers find.
    let acc = upgrade::find_account_entry([&got[0].1]).unwrap();
    assert_eq!(acc.email, "a@example.org");
    // A local vault's entry (words only) is not an account entry.
    let mut c2 = client(&master);
    let v = vault(&mut c2, &a, "Local");
    ensure(
        &mut c2,
        &[v],
        &master,
        Some(&phrase),
        None,
        KeyEntryUpdate::default(),
    )
    .unwrap();
    assert!(upgrade::find_account_entry(entries(&c2, &v).iter().map(|(_, i)| i)).is_none());
}

fn run_and_verify(
    local: &mut Client,
    local_root: &beebeeb_core::product_keys::ProductKey,
    remote: &mut Client,
    account_root: &beebeeb_core::product_keys::ProductKey,
) {
    let mut j = Journal::default();
    block_on(upgrade::run(
        local,
        local_root,
        remote,
        account_root,
        &Target::Separate,
        DuplicateRule::KeepBoth,
        &mut j,
        &mut |_| Ok(()),
        &mut |_| {},
    ))
    .unwrap();
    let rep = block_on(upgrade::verify(
        local,
        local_root,
        remote,
        account_root,
        &mut j,
    ))
    .unwrap();
    assert!(rep.mismatches.is_empty() && j.verified, "{rep:?}");
    assert_eq!(rep.items_ok, rep.items_total);
}

fn account_entries(
    remote: &mut Client,
    root: &beebeeb_core::product_keys::ProductKey,
) -> Vec<Item> {
    let vaults = block_on(remote.list_vaults(root)).unwrap();
    vaults
        .iter()
        .flat_map(|v| entries(remote, &v.id))
        .map(|(_, i)| i)
        .collect()
}

#[test]
fn create_account_carries_the_words_into_one_entry_in_the_account() {
    let (phrase, master) = generate_recovery_phrase().unwrap();
    let (a, _) = auth(&master);
    let root = a.pass_root().unwrap();
    let mut local = client(&master);
    let v = vault(&mut local, &a, "Personal");
    block_on(local.save_item(&v, &Uuid::new_v4(), login("Mail"))).unwrap();
    // The offline vault's entry (written at unlock), then create_account's write: the same one entry.
    ensure(
        &mut local,
        &[v],
        &master,
        Some(&phrase),
        None,
        KeyEntryUpdate::default(),
    )
    .unwrap();
    let acc = AccountEntry {
        email: "new@beebeeb.io".into(),
        api_base: "https://api.example.org".into(),
        user_id: "u-9".into(),
        created_ms: 2_000,
        password: Some("account pw".into()),
    };
    let s = ensure(
        &mut local,
        &[v],
        &master,
        Some(&phrase),
        None,
        KeyEntryUpdate::account(&acc),
    )
    .unwrap();
    assert!(s.written && s.summary.has_words && s.summary.has_account);
    assert_eq!(entries(&local, &v).len(), 1);

    let mut remote = client(&master);
    run_and_verify(&mut local, root, &mut remote, root);
    let got = account_entries(&mut remote, root);
    assert_eq!(got.len(), 1, "one entry in the account");
    assert_eq!(
        key_entry_words(&got[0]).unwrap().as_str(),
        normalize_words(&phrase).as_str()
    );
    assert_eq!(
        upgrade::find_account_entry([&got[0]])
            .unwrap()
            .password
            .as_deref(),
        Some("account pw")
    );
    // On the account side the entry is found with its words, and a second ensure writes nothing.
    let vaults: Vec<Uuid> = block_on(remote.list_vaults(root))
        .unwrap()
        .iter()
        .filter(|v| v.role == Role::Owner)
        .map(|v| v.id)
        .collect();
    let again = ensure(
        &mut remote,
        &vaults,
        &master,
        None,
        None,
        KeyEntryUpdate::default(),
    )
    .unwrap();
    assert!(again.summary.has_words && !again.written);
}

#[test]
fn upload_into_an_account_with_an_entry_merges_into_it() {
    let (phrase, master) = generate_recovery_phrase().unwrap();
    let (a, _) = auth(&master);
    let root = a.pass_root().unwrap();
    // The account already has an entry without the words (made on another device).
    let mut remote = client(&master);
    let rv = vault(&mut remote, &a, "Account");
    let acc = AccountEntry {
        email: "me@beebeeb.io".into(),
        api_base: "https://api.example.org".into(),
        user_id: "u-1".into(),
        created_ms: 7,
        password: None,
    };
    block_on(remote.save_item(&rv, &Uuid::new_v4(), acc.to_item())).unwrap();
    let mut local = client(&master);
    let lv = vault(&mut local, &a, "Personal");
    block_on(local.save_item(&lv, &Uuid::new_v4(), login("Mail"))).unwrap();
    ensure(
        &mut local,
        &[lv],
        &master,
        Some(&phrase),
        None,
        KeyEntryUpdate::default(),
    )
    .unwrap();

    run_and_verify(&mut local, root, &mut remote, root);
    let got = account_entries(&mut remote, root);
    assert_eq!(got.len(), 1, "merged, not doubled");
    assert_eq!(
        key_entry_words(&got[0]).unwrap().as_str(),
        normalize_words(&phrase).as_str()
    );
    assert_eq!(
        upgrade::find_account_entry([&got[0]]).unwrap().email,
        "me@beebeeb.io"
    );
}

#[test]
fn another_keys_entry_does_not_reach_the_account() {
    let (phrase, local_master) = generate_recovery_phrase().unwrap();
    let (_, account_master) = generate_recovery_phrase().unwrap();
    let (la, _) = auth(&local_master);
    let (aa, _) = auth(&account_master);
    let mut local = client(&local_master);
    let lv = vault(&mut local, &la, "Personal");
    block_on(local.save_item(&lv, &Uuid::new_v4(), login("Mail"))).unwrap();
    ensure(
        &mut local,
        &[lv],
        &local_master,
        Some(&phrase),
        None,
        KeyEntryUpdate::default(),
    )
    .unwrap();
    let mut remote = client(&account_master);
    run_and_verify(
        &mut local,
        la.pass_root().unwrap(),
        &mut remote,
        aa.pass_root().unwrap(),
    );
    // The local words open the local key only: they never become the account's entry.
    assert!(account_entries(&mut remote, aa.pass_root().unwrap()).is_empty());
}

#[test]
fn the_entry_never_leaves_through_share_send_csv_cxf_or_an_invite() {
    let (phrase, master) = generate_recovery_phrase().unwrap();
    let (a, fake) = auth(&master);
    let root = a.pass_root().unwrap();
    let mut c = client(&master);
    let v = vault(&mut c, &a, "Personal");
    let free = vault(&mut c, &a, "Shared later");
    block_on(c.save_item(&v, &Uuid::new_v4(), login("Mail"))).unwrap();
    let s = ensure(
        &mut c,
        &[v],
        &master,
        Some(&phrase),
        None,
        KeyEntryUpdate::default(),
    )
    .unwrap();
    block_on(c.pull(&v)).unwrap();
    let protected = |r: Result<(), PassError>| is_code(r, KEY_ENTRY_PROTECTED);

    let mut store = PeerStore::default();
    assert!(protected(block_on(share::share_item(
        &a,
        &mut c,
        &mut store,
        &v,
        &s.id,
        "friend@beebeeb.io",
        Role::Viewer,
        true,
        "",
    ))));
    assert!(protected(
        block_on(send::send_create(&a, &mut c, &v, &s.id, 3600, None, None)).map(|_| ())
    ));
    assert!(protected(block_on(share::invite_guarded(
        &a,
        &c,
        &v,
        "friend@beebeeb.io",
        Role::Viewer
    ))));
    assert!(fake.0.borrow().is_empty(), "nothing was sent");
    // A vault without the entry can still be shared.
    block_on(share::invite_guarded(
        &a,
        &c,
        &free,
        "friend@beebeeb.io",
        Role::Viewer,
    ))
    .unwrap();
    assert_eq!(fake.0.borrow().len(), 1);

    let words = normalize_words(&phrase);
    let has = |hay: &[u8], needle: &str| hay.windows(needle.len()).any(|w| w == needle.as_bytes());
    let csv = block_on(export::export_csv_local(root, &mut c, &[v], "tok")).unwrap();
    assert!(!has(&csv, &words) && !has(&csv, KEY_ENTRY_TITLE));
    assert!(has(&csv, "Mail"));
    let cxf = block_on(export::export_cxf_local(root, &mut c, &[v], 5_000)).unwrap();
    // (The CXF header names the exporter "Beebeeb Pass", so only the words and the item count are checked.)
    assert!(!has(&cxf, &words));
    let doc: serde_json::Value = serde_json::from_slice(&cxf).unwrap();
    assert_eq!(doc["accounts"][0]["items"].as_array().unwrap().len(), 1);
    // The encrypted export keeps it (a backup that dropped the words would lose the key).
    let pw = "tulip-gravel-ocean-fabric-hazard";
    let file = block_on(export::export_encrypted_local(root, &mut c, &[v], pw)).unwrap();
    let opened = export::open_file(&file, pw).unwrap();
    assert!(has(&opened[0].1, &words));
}

/// Answers the members listing with one open invite: the vault is shared. Travel mode is off.
#[derive(Clone, Default)]
struct Shared;

impl HttpDriver for Shared {
    async fn request(
        &self,
        _: &str,
        path: &str,
        _: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        if path == "/v1/pass/settings" {
            return Ok((200, r#"{"travel_mode":false}"#.into()));
        }
        Ok((200, r#"{"members":[],"invites":[{"id":"i1"}]}"#.into()))
    }
}

#[test]
fn a_merge_upload_never_puts_the_entry_into_a_vault_with_members() {
    let (phrase, master) = generate_recovery_phrase().unwrap();
    let (a, _) = auth(&master);
    let root = a.pass_root().unwrap();
    let mut local = client(&master);
    let v = vault(&mut local, &a, "Local");
    block_on(local.save_item(&v, &Uuid::new_v4(), login("Mail"))).unwrap();
    ensure(
        &mut local,
        &[v],
        &master,
        Some(&phrase),
        None,
        KeyEntryUpdate::default(),
    )
    .unwrap();
    let mut remote = client(&master);
    let into = vault(&mut remote, &a, "Team");
    block_on(remote.list_vaults(root)).unwrap();

    let mut sa = AuthSession::new(Shared);
    sa.assume_signed_in();
    sa.unlock(&master).unwrap();
    let mut j = Journal::default();
    let r = block_on(upgrade::run_guarded(
        &sa,
        &mut local,
        root,
        &mut remote,
        root,
        &Target::Merge { into },
        DuplicateRule::KeepBoth,
        &mut j,
        &mut |_| Ok(()),
        &mut |_| {},
    ));
    assert!(is_code(r, KEY_ENTRY_PROTECTED));
    assert!(entries(&remote, &into).is_empty());
    let (_, rows) = block_on(remote.fetch_since(&into, 0)).unwrap();
    assert!(rows.is_empty(), "nothing was written");
}

#[test]
fn a_new_name_keeps_the_rest_of_the_vault_data() {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let master = MasterKey::from_bytes([7; 32]);
    let (a, _) = auth(&master);
    let root = a.pass_root().unwrap();
    let mut c = client(&master);
    let v = vault(&mut c, &a, "Personal");
    block_on(c.list_vaults(root)).unwrap();
    let stored = |c: &Client| {
        let row = c.vault_rows()[0].clone();
        let sealed = b64.decode(&row.encrypted_meta).unwrap();
        let all = open_vault_meta_raw(c.vault_key(&v).unwrap(), &v, &sealed).unwrap();
        (row.revision, all)
    };
    let (base_revision, mut all) = stored(&c);
    all.insert("later".into(), 1.into());
    let sealed = seal_vault_meta_raw(c.vault_key(&v).unwrap(), &v, &all).unwrap();
    let body = UpdateVault {
        encrypted_meta: b64.encode(sealed),
        base_revision,
    };
    let revision = block_on(c.transport().update_vault(&v, &body)).unwrap();

    // The client still has the older row, so it reads the vault again first.
    let meta = VaultMeta {
        name: "Home".into(),
        icon: String::new(),
        color: String::new(),
    };
    block_on(c.update_vault_meta(&v, &meta, revision)).unwrap();
    // A base that is no longer the server's is a conflict.
    let r = block_on(c.update_vault_meta(&v, &meta, revision));
    assert!(matches!(
        r,
        Err(PassError::Transport(TransportError::Conflict { .. }))
    ));
    block_on(c.list_vaults(root)).unwrap();
    let (_, all) = stored(&c);
    assert_eq!((&all["name"], &all["later"]), (&"Home".into(), &1.into()));
}
