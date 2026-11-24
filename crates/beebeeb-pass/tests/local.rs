//! Local root: every way in opens the same key; wrong inputs are Auth errors. Few tests: each
//! Argon2 call is 256 MiB.
use beebeeb_pass::auth::master_from_phrase;
use beebeeb_pass::local::{LocalRoot, LocalRootFile, ROOT_FILE};
use beebeeb_pass::store::{LocalBackend, MemoryBackend};
use beebeeb_pass::PassError;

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
    for w in phrase.split_whitespace().filter(|w| w.len() >= 5) {
        assert!(!json.contains(w), "phrase word in file");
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
