//! Local root: every way in opens the same key; wrong inputs are Auth errors. Few tests: each
//! Argon2 call is 256 MiB.
use beebeeb_pass::api::*;
use beebeeb_pass::auth::master_from_phrase;
use beebeeb_pass::local::{LocalRoot, LocalRootFile, ROOT_FILE};
use beebeeb_pass::store::{LocalBackend, LocalTransport, MemoryBackend, STORE_FILE};
use beebeeb_pass::PassError;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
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

const PW: &str = "Correct-Horse-9-Battery";

fn is_auth(r: Result<LocalRoot, PassError>, code: &str) -> bool {
    matches!(r, Err(PassError::Auth(c)) if c == code)
}

#[test]
fn every_way_in_opens_the_same_root() {
    assert!(matches!(
        LocalRoot::create("short", 1),
        Err(PassError::Limit(_))
    ));
    let (root, mut file) = LocalRoot::create(PW, 42).unwrap();
    let secret = [7u8; 32];
    root.add_secret(&mut file, "face-id", &secret).unwrap();
    assert!(file.has_secret("face-id"));
    let want = root.pass_root().as_bytes().to_vec();

    let phrase = root.phrase(&file).unwrap();
    assert_eq!(phrase.split_whitespace().count(), 12);
    assert_eq!(
        master_from_phrase(&phrase).unwrap().to_bytes(),
        root.master().to_bytes()
    );

    let by_pw = LocalRoot::open_password(&file, PW).unwrap();
    let by_secret = LocalRoot::open_secret(&file, "face-id", &secret).unwrap();
    let by_phrase = LocalRoot::open_phrase(&file, &phrase).unwrap();
    for r in [&by_pw, &by_secret, &by_phrase] {
        assert_eq!(r.pass_root().as_bytes().to_vec(), want);
        assert_eq!(r.store_id(), file.store_id);
    }

    // wrong inputs
    assert!(is_auth(
        LocalRoot::open_password(&file, "Wrong-Horse-9-Battery"),
        "wrong_password"
    ));
    assert!(is_auth(
        LocalRoot::open_secret(&file, "face-id", &[8u8; 32]),
        "wrong_password"
    ));
    // a valid phrase for some other root: derives a master, but the seal does not open
    let other = format!("{} about", "abandon ".repeat(11).trim_end());
    assert!(is_auth(
        LocalRoot::open_phrase(&file, &other),
        "wrong_phrase"
    ));
    assert!(is_auth(
        LocalRoot::open_phrase(&file, "not a phrase"),
        "wrong_phrase"
    ));

    // the file never holds a phrase word, nor the password
    let json = serde_json::to_string(&file).unwrap();
    // (whole tokens: a 5-letter word turns up inside random base64 now and then, which is not a leak)
    let tokens: Vec<&str> = json.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    for w in phrase.split_whitespace().filter(|w| w.len() >= 5) {
        assert!(!tokens.contains(&w), "phrase word in file");
    }
    assert!(!json.contains(PW));
    assert!(!format!("{file:?}").contains("phrase_seal"));

    // tampered seals: an error, not a panic
    let mut bad: serde_json::Value = serde_json::from_str(&json).unwrap();
    bad["phrase_seal"] = "AAAA".into();
    bad["seals"]["face-id"] = "AAAA".into();
    let bad: LocalRootFile = serde_json::from_value(bad).unwrap();
    assert!(LocalRoot::open_secret(&bad, "face-id", &secret).is_err());
    assert!(LocalRoot::open_phrase(&bad, &phrase).is_err());
    assert!(root.phrase(&bad).is_err());

    // backup copy: no device secret, password and phrase still open it
    let stripped = file.without_device_secrets();
    assert!(!stripped.has_secret("face-id"));
    assert!(LocalRoot::open_secret(&stripped, "face-id", &secret).is_err());
    assert_eq!(
        LocalRoot::open_password(&stripped, PW)
            .unwrap()
            .pass_root()
            .as_bytes()
            .to_vec(),
        want
    );
    assert_eq!(
        LocalRoot::open_phrase(&stripped, &phrase)
            .unwrap()
            .pass_root()
            .as_bytes()
            .to_vec(),
        want
    );

    // load/save through a backend
    let b = MemoryBackend::default();
    assert!(block_on(LocalRootFile::load(&b)).unwrap().is_none());
    block_on(file.save(&b)).unwrap();
    assert!(block_on(b.read(ROOT_FILE)).unwrap().is_some());
    let back = block_on(LocalRootFile::load(&b)).unwrap().unwrap();
    assert_eq!(back.store_id, file.store_id);
    assert_eq!(
        LocalRoot::open_password(&back, PW)
            .unwrap()
            .pass_root()
            .as_bytes()
            .to_vec(),
        want
    );

    // remove_secret
    file.remove_secret("face-id");
    assert!(!file.has_secret("face-id"));
}

#[test]
fn set_password_replaces_the_old_one() {
    let (root, mut file) = LocalRoot::create(PW, 1).unwrap();
    root.set_password(&mut file, "Another-Pass-77-Words")
        .unwrap();
    assert!(is_auth(
        LocalRoot::open_password(&file, PW),
        "wrong_password"
    ));
    let r = LocalRoot::open_password(&file, "Another-Pass-77-Words").unwrap();
    assert_eq!(r.pass_root().as_bytes(), root.pass_root().as_bytes());
}

#[test]
fn check_master_key_verifies_without_password_or_write() {
    use beebeeb_pass::local::master_key_word_suggestions;
    let (root, file) = LocalRoot::create(PW, 1).unwrap();
    let phrase = root.phrase(&file).unwrap();
    let before = serde_json::to_string(&file).unwrap();
    LocalRoot::check_master_key(&file, &phrase).unwrap();
    LocalRoot::check_master_key(&file, &phrase.to_uppercase()).unwrap();
    let (_, other) = LocalRoot::create(PW, 1).unwrap();
    let other_phrase = LocalRoot::open_password(&other, PW)
        .unwrap()
        .phrase(&other)
        .unwrap();
    for bad in [other_phrase.as_str(), "not a phrase", ""] {
        assert!(matches!(
            LocalRoot::check_master_key(&file, bad),
            Err(PassError::Auth(c)) if c == "wrong_words"
        ));
    }
    assert_eq!(serde_json::to_string(&file).unwrap(), before);

    assert_eq!(master_key_word_suggestions("ABAN", 5), vec!["abandon"]);
    assert_eq!(master_key_word_suggestions("ab", 3).len(), 3);
    assert!(master_key_word_suggestions("", 3).is_empty());
    assert!(master_key_word_suggestions("zzz", 3).is_empty());
}

/// Backend whose store writes can fail, whose reads can error, and whose writes yield once so two
/// writers can interleave.
#[derive(Clone, Default)]
struct Flaky {
    inner: MemoryBackend,
    fail_write: Arc<AtomicBool>,
    fail_read: Arc<AtomicBool>,
    in_flight: Arc<AtomicU32>,
    max_in_flight: Arc<AtomicU32>,
}

struct YieldOnce(bool);
impl std::future::Future for YieldOnce {
    type Output = ();
    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<()> {
        if self.0 {
            std::task::Poll::Ready(())
        } else {
            self.0 = true;
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    }
}

impl LocalBackend for Flaky {
    async fn read(&self, n: &str) -> Result<Option<Vec<u8>>, PassError> {
        if self.fail_read.load(Ordering::SeqCst) {
            return Err(PassError::Cache("sharing violation".into()));
        }
        self.inner.read(n).await
    }
    async fn write(&self, n: &str, b: &[u8]) -> Result<(), PassError> {
        if n == STORE_FILE {
            let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_in_flight.fetch_max(now, Ordering::SeqCst);
            YieldOnce(false).await;
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            if self.fail_write.load(Ordering::SeqCst) {
                return Err(PassError::Cache("locked".into()));
            }
        }
        self.inner.write(n, b).await
    }
    async fn remove(&self, n: &str) -> Result<(), PassError> {
        self.inner.remove(n).await
    }
    async fn list(&self, p: &str) -> Result<Vec<String>, PassError> {
        self.inner.list(p).await
    }
}

fn new_vault(id: Uuid) -> CreateVault {
    CreateVault {
        id,
        wrapped_key: "AAAA".into(),
        encrypted_meta: "AAAA".into(),
    }
}

#[test]
fn read_error_during_reload_keeps_vaults_and_file() {
    block_on(async {
        let b = Flaky::default();
        let t = LocalTransport::open(b.clone()).await.unwrap();
        let v = Uuid::new_v4();
        t.create_vault(&new_vault(v)).await.unwrap();
        let on_disk = b.inner.read(STORE_FILE).await.unwrap().unwrap();

        // The replace fails and the re-read fails too (a locked file).
        b.fail_write.store(true, Ordering::SeqCst);
        b.fail_read.store(true, Ordering::SeqCst);
        assert!(t.create_vault(&new_vault(Uuid::new_v4())).await.is_err());
        assert!(t.vault_ids().contains(&v), "vaults must stay in memory");

        assert_eq!(b.inner.read(STORE_FILE).await.unwrap().unwrap(), on_disk);

        // The write works but the file cannot be read first: still refused, nothing written.
        b.fail_write.store(false, Ordering::SeqCst);
        assert!(t.create_vault(&new_vault(Uuid::new_v4())).await.is_err());
        assert_eq!(b.inner.read(STORE_FILE).await.unwrap().unwrap(), on_disk);

        // Once the disk recovers a write reads the file again and goes on top of it: no write can drop the vault.
        b.fail_read.store(false, Ordering::SeqCst);
        let v2 = Uuid::new_v4();
        t.create_vault(&new_vault(v2)).await.unwrap();
        let t2 = LocalTransport::open(b.clone()).await.unwrap();
        let mut want = vec![v, v2];
        want.sort();
        assert_eq!(t2.vault_ids(), want);
    });
}

#[test]
fn missing_file_on_reload_still_clears() {
    block_on(async {
        let b = Flaky::default();
        let t = LocalTransport::open(b.clone()).await.unwrap();
        t.create_vault(&new_vault(Uuid::new_v4())).await.unwrap();
        b.inner.remove(STORE_FILE).await.unwrap();
        b.fail_write.store(true, Ordering::SeqCst);
        assert!(t.create_vault(&new_vault(Uuid::new_v4())).await.is_err());
        assert!(t.vault_ids().is_empty());
    });
}

#[test]
fn concurrent_writers_never_overlap_and_both_land() {
    let b = Flaky::default();
    let t = block_on(LocalTransport::open(b.clone())).unwrap();
    let (v1, v2) = (Uuid::new_v4(), Uuid::new_v4());
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let (c1, c2) = (new_vault(v1), new_vault(v2));
    let mut f1 = std::pin::pin!(t.create_vault(&c1));
    let mut f2 = std::pin::pin!(t.create_vault(&c2));
    let (mut d1, mut d2) = (false, false);
    while !(d1 && d2) {
        if !d1 && f1.as_mut().poll(&mut cx).is_ready() {
            d1 = true;
        }
        if !d2 && f2.as_mut().poll(&mut cx).is_ready() {
            d2 = true;
        }
    }
    assert_eq!(b.max_in_flight.load(Ordering::SeqCst), 1);
    let t2 = block_on(LocalTransport::open(b)).unwrap();
    let mut ids = t2.vault_ids();
    ids.sort();
    let mut want = vec![v1, v2];
    want.sort();
    assert_eq!(ids, want);
}
