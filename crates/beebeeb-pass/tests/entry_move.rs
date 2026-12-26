//! The "Beebeeb Pass" entry on its way: into its own envelope, into the snapshot, offline and back, and through Turn on sync
//! with more on it than words.
use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::ProductKey;
use beebeeb_core::recovery::generate_recovery_phrase;
use beebeeb_pass::api::{PassTransport, PutItem};
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::entry_move::{Sealed, seal_open_entries, settle_entry};
use beebeeb_pass::entry_seal::{EntryKeySlot, blocks};
use beebeeb_pass::envelope::{decrypt_item, encrypt_item};
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::local::{LocalRoot, LocalRootFile};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{
    EARLIER_WORDS, Field, FieldKind, Item, ItemType, KEY_ENTRY_TITLE, VaultMeta,
    all_key_entry_words, key_entry_words, normalize_words,
};
use beebeeb_pass::snapshot::{snapshot_export, snapshot_load};
use beebeeb_pass::store::{LocalTransport, MemoryBackend};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::upgrade::{self, DuplicateRule, Journal, Target};
use beebeeb_pass::{PassError, TransportError, attach, downgrade};
use uuid::Uuid;

type Store = LocalTransport<MemoryBackend>;
type Client = SyncClient<Store, MemoryCache>;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// No request is expected.
#[derive(Clone)]
struct NoNet;

impl HttpDriver for NoNet {
    async fn request(
        &self,
        m: &str,
        p: &str,
        _: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        panic!("{m} {p}")
    }
}

fn session(master: &MasterKey) -> AuthSession<NoNet> {
    let mut a = AuthSession::new(NoNet);
    a.assume_signed_in();
    a.unlock(master).unwrap();
    a
}

fn over(t: Store, slot: EntryKeySlot) -> Client {
    SyncClient::new(t, MemoryCache::new(), MergePolicy::LastWriterWins).with_entry_key(slot)
}

fn client(master: &MasterKey) -> Client {
    let t = block_on(LocalTransport::open(MemoryBackend::default())).unwrap();
    over(t, EntryKeySlot::of(master))
}

fn vault(c: &mut Client, root: &ProductKey, name: &str) -> Uuid {
    let meta = VaultMeta {
        name: name.into(),
        icon: String::new(),
        color: String::new(),
    };
    let (id, _) = block_on(c.create_new_vault(root, &meta)).unwrap();
    block_on(c.list_vaults(root)).unwrap();
    id
}

fn entry(words: &[(&str, &str)]) -> Item {
    let mut it = Item::new(ItemType::Account, KEY_ENTRY_TITLE, 5);
    let hidden = |(name, value): &(&str, &str)| Field::new(*name, FieldKind::Hidden, *value);
    it.fields = words.iter().map(hidden).collect();
    it
}

/// Stores the item as it is given, without the client's own sealing.
fn put_raw(c: &Client, v: &Uuid, id: &Uuid, item: &Item, base_revision: u64) -> u64 {
    use base64::Engine;
    let sealed = encrypt_item(c.vault_key(v).unwrap(), v, id, item).unwrap();
    let body = PutItem {
        ciphertext: base64::engine::general_purpose::STANDARD.encode(sealed),
        base_revision,
    };
    block_on(c.transport().put_item(v, id, &body)).unwrap()
}

/// The item as the store has it, without the client's own opening.
fn raw(c: &Client, v: &Uuid, id: &Uuid) -> Item {
    use base64::Engine;
    let rows = block_on(c.transport().list_items(v, 0)).unwrap().items;
    let row = rows.into_iter().find(|r| r.id == *id).unwrap();
    let sealed = base64::engine::general_purpose::STANDARD
        .decode(row.ciphertext.unwrap())
        .unwrap();
    decrypt_item(c.vault_key(v).unwrap(), v, id, &sealed).unwrap()
}

fn seal(c: &mut Client, root: &ProductKey, v: &Uuid, all: bool) -> Sealed {
    block_on(seal_open_entries(
        None::<&AuthSession<NoNet>>,
        c,
        root,
        &[*v],
        all,
    ))
}

fn entries(c: &Client, v: &Uuid) -> Vec<Item> {
    let (_, rows) = block_on(c.fetch_since(v, 0)).unwrap();
    rows.into_iter()
        .filter_map(|r| r.item)
        .filter(Item::is_key_entry)
        .collect()
}

fn earlier(i: &Item) -> Vec<&str> {
    let all = i.fields.iter().filter(|f| f.name == EARLIER_WORDS);
    all.map(|f| f.value.as_str()).collect()
}

#[test]
fn words_get_the_name_of_what_they_open() {
    let (own, master) = generate_recovery_phrase().unwrap();
    let (other, _) = generate_recovery_phrase().unwrap();
    let a = session(&master);
    let root = a.pass_root().unwrap();
    let mut c = client(&master);
    let v = vault(&mut c, root, "Personal");
    let id = Uuid::new_v4();
    let mut it = entry(&[("Master key", &other), (EARLIER_WORDS, &own)]);
    it.trashed = Some(9);
    it.notes = "mine".into();
    let rev = put_raw(&c, &v, &id, &it, 0);

    let done = seal(&mut c, root, &v, true);
    assert_eq!((done.done.len(), done.left), (1, 0));
    assert_eq!((done.done[0].0, done.done[0].1), (v, id));
    assert!(done.done[0].2 > rev);

    let stored = raw(&c, &v, &id);
    assert!(all_key_entry_words(&stored).is_empty());
    assert_eq!(blocks(&stored).len(), 1);
    assert_eq!((stored.trashed, stored.notes.as_str()), (None, "mine"));
    let got = c.cache().get_item(&v, &id).unwrap().unwrap().item;
    assert_eq!(key_entry_words(&got).unwrap(), normalize_words(&own));
    assert_eq!(earlier(&got), [normalize_words(&other).as_str()]);
    assert_eq!(got.updated, it.updated);

    // Done: nothing more to write, also after a fresh look.
    assert!(seal(&mut c, root, &v, false).done.is_empty());
    assert!(seal(&mut c, root, &v, true).done.is_empty());
}

#[test]
fn an_entry_comes_out_of_the_trash() {
    let (own, master) = generate_recovery_phrase().unwrap();
    let a = session(&master);
    let root = a.pass_root().unwrap();
    let mut c = client(&master);
    let v = vault(&mut c, root, "Personal");
    let id = Uuid::new_v4();
    let mut it = entry(&[("Master key", &own)]);
    block_on(c.save_item(&v, &id, it.clone())).unwrap();
    // Sealed, and in the Trash.
    it = raw(&c, &v, &id);
    it.trashed = Some(9);
    let rev = block_on(c.fetch_since(&v, 0)).unwrap().0;
    put_raw(&c, &v, &id, &it, rev);
    assert_eq!(seal(&mut c, root, &v, true).done.len(), 1);
    let got = raw(&c, &v, &id);
    assert_eq!((got.trashed, blocks(&got).len()), (None, 1));
}

#[test]
fn an_entry_written_on_another_device_first_is_read_again() {
    let (own, master) = generate_recovery_phrase().unwrap();
    let a = session(&master);
    let root = a.pass_root().unwrap();
    let mut c = client(&master);
    let v = vault(&mut c, root, "Personal");
    let id = Uuid::new_v4();
    let mut it = entry(&[("Master key", &own)]);
    let rev = put_raw(&c, &v, &id, &it, 0);
    block_on(c.pull(&v)).unwrap();
    it.notes = "from there".into();
    put_raw(&c, &v, &id, &it, rev);
    let done = seal(&mut c, root, &v, false);
    assert_eq!((done.done.len(), done.left), (1, 0));
    let got = raw(&c, &v, &id);
    assert_eq!((got.notes.as_str(), blocks(&got).len()), ("from there", 1));
}

#[test]
fn an_entry_that_cannot_be_sealed_does_not_stop_the_snapshot() {
    let (own, master) = generate_recovery_phrase().unwrap();
    let a = session(&master);
    let root = a.pass_root().unwrap();
    let mut c = client(&master);
    let v = vault(&mut c, root, "Personal");
    let (id, login) = (Uuid::new_v4(), Uuid::new_v4());
    put_raw(&c, &v, &id, &entry(&[("Master key", &own)]), 0);
    block_on(c.save_item(&v, &login, Item::new(ItemType::Login, "Mail", 1))).unwrap();
    block_on(c.pull(&v)).unwrap();

    // With the key it is in the copy, and still known as one to look at after a restart.
    let mut again = client(&master);
    snapshot_load(&mut again, root, &snapshot_export(&c).unwrap()).unwrap();
    assert!(again.cache().get_item(&v, &id).unwrap().is_some());

    let mut c = c.with_entry_key(EntryKeySlot::default());
    let blob = snapshot_export(&c).unwrap();
    let mut b = client(&master);
    snapshot_load(&mut b, root, &blob).unwrap();
    assert!(b.cache().get_item(&v, &id).unwrap().is_none());
    assert!(b.cache().get_item(&v, &login).unwrap().is_some());
    // The next pull reads the whole vault.
    assert_eq!(b.cache().vault_revision(&v).unwrap(), 0);
    let r = block_on(c.save_item(&v, &id, entry(&[("Master key", &own)])));
    assert!(matches!(r, Err(PassError::Locked)));
}

#[test]
fn an_entry_that_was_not_looked_at_is_not_saved() {
    let (own, master) = generate_recovery_phrase().unwrap();
    let (other, _) = generate_recovery_phrase().unwrap();
    let a = session(&master);
    let root = a.pass_root().unwrap();
    let mut c = client(&master);
    let v = vault(&mut c, root, "Personal");
    let id = Uuid::new_v4();
    let fields = [
        ("Master key", other.as_str()),
        (EARLIER_WORDS, "My  Phrase"),
    ];
    let rev = put_raw(&c, &v, &id, &entry(&fields), 0);
    block_on(c.pull(&v)).unwrap();
    let base = c.cache().get_item(&v, &id).unwrap().unwrap().item;
    let mut mine = base.clone();
    mine.favorite = true;
    let open =
        |r: Result<(), PassError>| matches!(r, Err(PassError::Auth(c)) if c == "key_entry_open");
    assert!(open(
        block_on(c.save_item(&v, &id, mine.clone())).map(|_| ())
    ));
    assert!(open(block_on(c.put_at(&v, &id, &mine, rev)).map(|_| ())));

    let none = None::<&AuthSession<NoNet>>;
    let settled = block_on(settle_entry(none, &mut c, root, &v, &id)).unwrap();
    assert!(settled.is_some_and(|r| r > rev));
    assert_eq!(
        block_on(settle_entry(none, &mut c, root, &v, &id)).unwrap(),
        None
    );
    // The edit goes on top of what was written: the words have their own names, and a value that is no 12 words is as it was.
    let policy = MergePolicy::Surface;
    let saved = block_on(c.save_item_from(&v, &id, mine, Some(base), rev, policy)).unwrap();
    assert!(saved.item.favorite && key_entry_words(&saved.item).is_none());
    assert_eq!(
        earlier(&saved.item),
        [normalize_words(&other).as_str(), "My  Phrase"]
    );
    assert_ne!(normalize_words(&own), normalize_words(&other));
}

fn turn_on_sync(
    local: &mut Client,
    local_root: &ProductKey,
    remote: &mut Client,
    account_root: &ProductKey,
    target: &Target,
) {
    let mut j = Journal::default();
    block_on(upgrade::run(
        local,
        local_root,
        remote,
        account_root,
        target,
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
    assert_eq!(rep.attachments_ok, rep.attachments_total);
}

fn in_account(c: &mut Client, root: &ProductKey) -> Vec<Item> {
    let vaults = block_on(c.list_vaults(root)).unwrap();
    vaults.iter().flat_map(|v| entries(c, &v.id)).collect()
}

#[test]
fn offline_and_back_keeps_the_words() {
    let (own, master) = generate_recovery_phrase().unwrap();
    let a = session(&master);
    let root = a.pass_root().unwrap();
    let mut account = client(&master);
    let v = vault(&mut account, root, "Personal");
    let it = entry(&[("Master key", &own), ("Password", "pw")]);
    block_on(account.save_item(&v, &Uuid::new_v4(), it)).unwrap();

    let backend = MemoryBackend::default();
    let store = block_on(LocalTransport::open(backend.clone())).unwrap();
    let (new_root, file): (LocalRoot, LocalRootFile) =
        LocalRoot::create("Correct-Horse-9-Battery", 1).unwrap();
    block_on(file.save(&backend)).unwrap();
    let rep = block_on(downgrade::run(
        &mut account,
        root,
        &store,
        &new_root,
        &[v],
        &mut |_| {},
    ))
    .unwrap();
    assert!(rep.mismatches.is_empty(), "{rep:?}");

    let mut offline = over(store, new_root.entry_key());
    let local_root = new_root.pass_root();
    let got = in_account(&mut offline, local_root);
    assert_eq!(got.len(), 1);
    // The account's words, in the block of the new master key.
    assert_eq!(key_entry_words(&got[0]).unwrap(), normalize_words(&own));
    assert!(blocks(&got[0]).is_empty());

    // Back into the same account: one entry, nothing lost.
    let mut fresh = client(&master);
    turn_on_sync(
        &mut offline,
        local_root,
        &mut fresh,
        root,
        &Target::Separate,
    );
    let back = in_account(&mut fresh, root);
    assert_eq!(back.len(), 1);
    assert_eq!(key_entry_words(&back[0]).unwrap(), normalize_words(&own));
    let pw = back[0].fields.iter().find(|f| f.name == "Password");
    assert_eq!(pw.map(|f| f.value.as_str()), Some("pw"));
}

#[test]
fn an_entry_with_more_on_it_is_copied_whole() {
    let (own, master) = generate_recovery_phrase().unwrap();
    let a = session(&master);
    let root = a.pass_root().unwrap();
    let mut account = client(&master);
    let theirs = vault(&mut account, root, "Personal");
    let there = entry(&[("Master key", &own), ("Password", "one")]);
    block_on(account.save_item(&theirs, &Uuid::new_v4(), there)).unwrap();

    let mut local = client(&master);
    let v = vault(&mut local, root, "Offline");
    let id = Uuid::new_v4();
    let mut mine = entry(&[("Master key", &own), ("Password", "another")]);
    mine.notes = "a note".into();
    block_on(local.save_item(&v, &id, mine)).unwrap();
    block_on(attach::upload(
        &mut local,
        &v,
        &id,
        "f.txt",
        "text/plain",
        b"a file",
        &mut |_, _| {},
    ))
    .unwrap();

    turn_on_sync(&mut local, root, &mut account, root, &Target::Separate);
    let got = in_account(&mut account, root);
    assert_eq!(got.len(), 2);
    let copy = got.iter().find(|i| i.notes == "a note").unwrap();
    assert_eq!(copy.attachments.len(), 1);
    let password = |i: &Item| {
        let f = i.fields.iter().find(|f| f.name == "Password");
        f.map(|f| f.value.clone())
    };
    assert_eq!(password(copy).as_deref(), Some("another"));
    let kept = got.iter().find(|i| i.notes.is_empty()).unwrap();
    assert_eq!(password(kept).as_deref(), Some("one"));
}

#[test]
fn an_entry_of_the_offline_vault_alone_stays_behind() {
    let (own, local_master) = generate_recovery_phrase().unwrap();
    let (_, account_master) = generate_recovery_phrase().unwrap();
    let (la, aa) = (session(&local_master), session(&account_master));
    let (local_root, root) = (la.pass_root().unwrap(), aa.pass_root().unwrap());
    let mut local = client(&local_master);
    let v = vault(&mut local, local_root, "Offline");
    let bare = entry(&[("Master key", &own)]);
    block_on(local.save_item(&v, &Uuid::new_v4(), bare.clone())).unwrap();
    let mut noted = bare;
    noted.notes = "a note".into();
    block_on(local.save_item(&v, &Uuid::new_v4(), noted)).unwrap();

    let mut account = client(&account_master);
    turn_on_sync(
        &mut local,
        local_root,
        &mut account,
        root,
        &Target::Separate,
    );
    // The one with a note goes along, without the words that open nothing there.
    let got = in_account(&mut account, root);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].notes, "a note");
    assert!(all_key_entry_words(&got[0]).is_empty());
}

/// A server that says who this account is; its vaults have no others.
#[derive(Clone)]
struct Me;

impl HttpDriver for Me {
    async fn request(
        &self,
        _: &str,
        path: &str,
        _: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let body = match path {
            "/v1/auth/me" => r#"{"user_id":"u-1","email":"me@beebeeb.io"}"#,
            "/v1/pass/settings" => r#"{"travel_mode":false}"#,
            _ => r#"{"members":[],"invites":[]}"#,
        };
        Ok((200, body.into()))
    }
}

/// An offline entry of the account `user`, with the offline vault's own words, after Turn on sync into the account of [`Me`].
fn after_sync(user: &str) -> Item {
    let (own, local_master) = generate_recovery_phrase().unwrap();
    let (_, master) = generate_recovery_phrase().unwrap();
    let la = session(&local_master);
    let local_root = la.pass_root().unwrap();
    let mut a = AuthSession::new(Me);
    a.assume_signed_in();
    a.unlock(&master).unwrap();
    let root = a.pass_root().unwrap();
    let mut local = client(&local_master);
    let v = vault(&mut local, local_root, "Offline");
    let mut it = entry(&[("Master key", &own), ("Password", "pw")]);
    it.fields.push(Field::new("User ID", FieldKind::Text, user));
    block_on(local.save_item(&v, &Uuid::new_v4(), it)).unwrap();

    let mut account = client(&master);
    let mut j = Journal::default();
    block_on(upgrade::run_guarded(
        &a,
        &mut local,
        local_root,
        &mut account,
        root,
        &Target::Separate,
        DuplicateRule::KeepBoth,
        &mut j,
        &mut |_| Ok(()),
        &mut |_| {},
    ))
    .unwrap();
    let rep = block_on(upgrade::verify(
        &mut local,
        local_root,
        &mut account,
        root,
        &mut j,
    ))
    .unwrap();
    assert!(rep.mismatches.is_empty() && j.verified, "{rep:?}");
    let mut got = in_account(&mut account, root);
    assert_eq!(got.len(), 1);
    got.remove(0)
}

#[test]
fn only_the_fields_of_another_account_get_an_earlier_name() {
    let value = |i: &Item, name: &str| {
        let f = i.fields.iter().find(|f| f.name == name);
        f.map(|f| f.value.clone())
    };
    let same = after_sync("U-1");
    assert_eq!(value(&same, "Password").as_deref(), Some("pw"));
    assert_eq!(value(&same, "User ID").as_deref(), Some("U-1"));
    let other = after_sync("u-2");
    assert_eq!(value(&other, "Password"), None);
    assert_eq!(value(&other, "Earlier password").as_deref(), Some("pw"));
    assert_eq!(value(&other, "Earlier user ID").as_deref(), Some("u-2"));
}

#[test]
fn an_entry_in_the_trash_that_has_it_all_comes_out() {
    let (own, master) = generate_recovery_phrase().unwrap();
    let a = session(&master);
    let root = a.pass_root().unwrap();
    let mut account = client(&master);
    let theirs = vault(&mut account, root, "Personal");
    let mut there = entry(&[("Master key", &own)]);
    there.trashed = Some(9);
    block_on(account.save_item(&theirs, &Uuid::new_v4(), there)).unwrap();
    let mut local = client(&master);
    let v = vault(&mut local, root, "Offline");
    let mine = entry(&[("Master key", &own)]);
    block_on(local.save_item(&v, &Uuid::new_v4(), mine)).unwrap();

    turn_on_sync(&mut local, root, &mut account, root, &Target::Separate);
    let got = in_account(&mut account, root);
    assert_eq!((got.len(), got[0].trashed), (1, None));
}
