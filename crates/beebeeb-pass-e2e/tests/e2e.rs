//! Pass sync client against the real localhost dev server (`make dev-native`, built from a server with the
//! Pass routes). Everything is `#[ignore]`: run with
//! `cargo test -p beebeeb-pass-e2e --locked -- --ignored --test-threads=1`.
//!
//! The server mounts Pass at `/api/v1/pass`, so the driver base URL is `<api>/api`. Start the dev API with
//! `BB_SIGNUP_IN_APPS=1` so the throwaway sign-up works.
//!
//! Env: `BB_E2E_API` (from `offline-stack.sh env`, default `http://localhost:3012`, localhost only), `BB_MAILPIT_URL`, or `BB_E2E_TOKEN` to reuse an existing session token.

mod common;

use beebeeb_pass::account::SignUp;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::{Product, ProductKey, derive_product_key};
use beebeeb_pass::api::PassTransport;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::http::{HttpTransport, native::UreqDriver};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, VaultMeta};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::{PassError, TransportError};
use uuid::Uuid;

type Client = SyncClient<HttpTransport<UreqDriver>, MemoryCache>;

/// The native driver is blocking, so its futures resolve on the first poll.
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

fn api() -> String {
    let url = std::env::var("BB_E2E_API").unwrap_or_else(|_| "http://localhost:3012".into());
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or("")
        .split([':', '/'])
        .next()
        .unwrap_or("");
    assert!(
        matches!(host, "localhost" | "127.0.0.1"),
        "e2e tests run against localhost only, got {url}"
    );
    url
}

/// Sign up a throwaway account over OPAQUE and return its session token.
/// One account per test process (the dev server rate-limits signups); each test uses its own vaults.
fn session_token() -> String {
    static TOKEN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TOKEN.get_or_init(sign_up).clone()
}

fn sign_up() -> String {
    if let Ok(t) = std::env::var("BB_E2E_TOKEN") {
        return t;
    }
    // The same flow the apps use (SignUp: code mail from the stack's Mailpit, terms_version from the server).
    let mailpit =
        std::env::var("BB_MAILPIT_URL").expect("BB_MAILPIT_URL not set (offline-stack.sh env)");
    let email = format!("pass-e2e-{}@example.com", Uuid::new_v4().simple());
    block_on(async {
        let mut su = SignUp::start(UreqDriver::new(format!("{}/api", api()), ""), &email)
            .await
            .expect("start");
        let code = common::mail_code(&mailpit, su.code_length() as usize);
        su.verify_email(&code).await.expect("verify");
        su.accept_terms();
        su.set_password("pass-e2e-password-1234")
            .await
            .expect("password");
        let words = su.phrase();
        let answers: Vec<(usize, String)> = su
            .challenge_positions()
            .into_iter()
            .map(|p| (p, words[p - 1].to_uppercase()))
            .collect();
        assert!(su.confirm_words(&answers));
        let session = su.finish("e2e").await.expect("finish");
        session.session_token().expect("session token").to_string()
    })
}

fn root() -> ProductKey {
    derive_product_key(&MasterKey::from_bytes([42u8; 32]), Product::Pass).unwrap()
}

fn client(token: &str, policy: MergePolicy) -> Client {
    SyncClient::new(
        HttpTransport(UreqDriver::new(format!("{}/api", api()), token)),
        MemoryCache::new(),
        policy,
    )
}

fn field(id: &str, name: &str, value: &str) -> Field {
    Field {
        id: id.into(),
        name: name.into(),
        kind: FieldKind::Text,
        value: value.into(),
        requestable: false,
    }
}

fn login(title: &str, now: i64) -> Item {
    let mut it = Item::new(ItemType::Login, title, now);
    it.fields = vec![
        field("f-user", "username", "alice"),
        field("f-pass", "password", "pw-1"),
    ];
    it
}

fn meta(name: &str) -> VaultMeta {
    VaultMeta {
        name: name.into(),
        icon: String::new(),
        color: String::new(),
    }
}

#[test]
#[ignore = "needs the offline stack (offline-stack.sh up)"]
fn vault_item_lifecycle_with_tombstone_recreate() {
    block_on(async {
        let token = session_token();
        let root = root();
        let mut a = client(&token, MergePolicy::LastWriterWins);
        let (vault, rev) = a.create_new_vault(&root, &meta("e2e")).await.unwrap();
        assert!(rev >= 1);

        // A second device (same account, same root key, empty cache) sees the vault and opens its meta.
        let mut b = client(&token, MergePolicy::LastWriterWins);
        let vaults = b.list_vaults(&root).await.unwrap();
        let info = vaults.iter().find(|v| v.id == vault).expect("vault listed");
        assert_eq!(info.name, "e2e");

        // push
        let item_id = Uuid::new_v4();
        let saved = a
            .save_item(&vault, &item_id, login("Example", 1_000))
            .await
            .unwrap();
        assert!(!saved.merged);

        // pull on B
        let report = b.pull(&vault).await.unwrap();
        assert_eq!(report.updated, vec![item_id]);
        assert_eq!(
            b.cache()
                .get_item(&vault, &item_id)
                .unwrap()
                .unwrap()
                .item
                .title,
            "Example"
        );

        // edit on A, pull on B
        let mut edited = saved.item.clone();
        edited.title = "Example 2".into();
        edited.updated = 2_000;
        let r2 = a
            .save_item(&vault, &item_id, edited)
            .await
            .unwrap()
            .revision;
        assert!(r2 > saved.revision);
        b.pull(&vault).await.unwrap();
        assert_eq!(
            b.cache()
                .get_item(&vault, &item_id)
                .unwrap()
                .unwrap()
                .item
                .title,
            "Example 2"
        );

        // delete on A: B sees the tombstone
        a.delete_item(&vault, &item_id).await.unwrap();
        let report = b.pull(&vault).await.unwrap();
        assert_eq!(report.deleted, vec![item_id]);
        assert!(b.cache().get_item(&vault, &item_id).unwrap().is_none());

        // Recreate over the tombstone from a client that has never seen it (full-listing fallback):
        // a plain create at base 0 is a 409, the client must find the tombstone revision.
        let mut fresh = client(&token, MergePolicy::LastWriterWins);
        fresh.list_vaults(&root).await.unwrap();
        let err = fresh
            .put_at(&vault, &item_id, &login("Reborn", 3_000), 0)
            .await
            .unwrap_err();
        assert!(
            matches!(err, PassError::Transport(TransportError::Conflict { .. })),
            "{err:?}"
        );
        let (_, rows) = fresh.fetch_since(&vault, 0).await.unwrap();
        let tomb = rows
            .iter()
            .find(|r| r.id == item_id)
            .expect("tombstone listed");
        assert!(tomb.deleted && tomb.item.is_none());
        fresh
            .put_at(&vault, &item_id, &login("Reborn", 3_000), tomb.revision)
            .await
            .unwrap();

        // The client that deleted it recreates via save_item (it holds the tombstone revision).
        b.pull(&vault).await.unwrap();
        let got = b.cache().get_item(&vault, &item_id).unwrap().unwrap();
        assert_eq!(got.item.title, "Reborn");

        // delete + recreate again through the sync client only
        a.pull(&vault).await.unwrap();
        a.delete_item(&vault, &item_id).await.unwrap();
        a.save_item(&vault, &item_id, login("Reborn again", 4_000))
            .await
            .unwrap();
        b.pull(&vault).await.unwrap();
        assert_eq!(
            b.cache()
                .get_item(&vault, &item_id)
                .unwrap()
                .unwrap()
                .item
                .title,
            "Reborn again"
        );
    });
}

#[test]
#[ignore = "needs the offline stack (offline-stack.sh up)"]
fn stale_base_revision_is_409_with_current_revision() {
    block_on(async {
        let token = session_token();
        let root = root();
        let mut a = client(&token, MergePolicy::LastWriterWins);
        let (vault, _) = a.create_new_vault(&root, &meta("e2e-409")).await.unwrap();
        let id = Uuid::new_v4();
        let r1 = a.put_at(&vault, &id, &login("one", 1), 0).await.unwrap();
        let r2 = a.put_at(&vault, &id, &login("two", 2), r1).await.unwrap();

        // stale put, stale delete, and a create over a live item all conflict
        let e = a
            .put_at(&vault, &id, &login("stale", 3), r1)
            .await
            .unwrap_err();
        match e {
            PassError::Transport(TransportError::Conflict { current_revision }) => {
                assert!(current_revision >= r2)
            }
            other => panic!("expected 409, got {other:?}"),
        }
        let e = a.delete_at(&vault, &id, r1).await.unwrap_err();
        assert!(
            matches!(e, PassError::Transport(TransportError::Conflict { .. })),
            "{e:?}"
        );
        let e = a
            .put_at(&vault, &id, &login("dup", 4), 0)
            .await
            .unwrap_err();
        assert!(
            matches!(e, PassError::Transport(TransportError::Conflict { .. })),
            "{e:?}"
        );

        // stale vault-meta update conflicts too; the right base succeeds
        let e = a
            .update_vault_meta(&vault, &meta("renamed"), 999_999)
            .await
            .unwrap_err();
        assert!(
            matches!(e, PassError::Transport(TransportError::Conflict { .. })),
            "{e:?}"
        );
        let vr = a.transport().list_vaults().await.unwrap();
        let base = vr.vaults.iter().find(|v| v.id == vault).unwrap().revision;
        a.update_vault_meta(&vault, &meta("renamed"), base)
            .await
            .unwrap();
    });
}

#[test]
#[ignore = "needs the offline stack (offline-stack.sh up)"]
fn two_clients_edit_different_fields_and_converge() {
    block_on(async {
        let token = session_token();
        let root = root();
        let mut a = client(&token, MergePolicy::LastWriterWins);
        let (vault, _) = a
            .create_new_vault(&root, &meta("e2e-converge"))
            .await
            .unwrap();
        let mut b = client(&token, MergePolicy::LastWriterWins);
        b.list_vaults(&root).await.unwrap();

        let id = Uuid::new_v4();
        let base = a
            .save_item(&vault, &id, login("Shared", 1_000))
            .await
            .unwrap()
            .item;
        b.pull(&vault).await.unwrap();

        // Both edit offline from the same base: A the title, B the password.
        let mut ea = base.clone();
        ea.title = "Shared (A)".into();
        ea.updated = 2_000;
        let mut eb = base.clone();
        eb.fields[1].value = "pw-B".into();
        eb.updated = 2_500;
        a.save_item(&vault, &id, ea).await.unwrap();
        let saved_b = b.save_item(&vault, &id, eb).await.unwrap(); // stale base: 409 -> pull -> merge -> retry
        assert!(
            saved_b.merged,
            "B's push must have gone through the 409 path"
        );
        assert_eq!(saved_b.item.title, "Shared (A)");
        assert_eq!(saved_b.item.fields[1].value, "pw-B");

        // A pulls and converges on the same item; a third client agrees.
        a.pull(&vault).await.unwrap();
        let on_a = a.cache().get_item(&vault, &id).unwrap().unwrap();
        let mut c = client(&token, MergePolicy::LastWriterWins);
        c.list_vaults(&root).await.unwrap();
        c.pull(&vault).await.unwrap();
        let on_c = c.cache().get_item(&vault, &id).unwrap().unwrap();
        assert_eq!(on_a, on_c);
        assert_eq!(on_a.item.title, "Shared (A)");
        assert_eq!(on_a.item.fields[1].value, "pw-B");
        assert_eq!(on_a.revision, saved_b.revision);
    });
}
