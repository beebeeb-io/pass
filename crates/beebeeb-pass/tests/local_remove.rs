//! Removing a local vault from the device: the words are checked first; nothing else is touched.
use beebeeb_pass::PassError;
use beebeeb_pass::local::{LocalRoot, LocalRootFile};
use beebeeb_pass::store::{LocalBackend, MemoryBackend};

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

fn vault(b: &MemoryBackend) -> (LocalRootFile, String) {
    let (root, mut file) = LocalRoot::create(PW, 1).unwrap();
    root.add_secret(&mut file, "face-id", &[7u8; 32]).unwrap();
    let words = root.phrase(&file).unwrap().to_string();
    block_on(async {
        file.save(b).await.unwrap();
        b.write("store.json", b"s").await.unwrap();
        b.write("att/a1", b"x").await.unwrap();
        b.write("snapshot.bin", b"y").await.unwrap();
    });
    (file, words)
}

#[test]
fn wrong_key_keeps_everything_right_key_removes_only_that_vault() {
    let (a, b) = (MemoryBackend::default(), MemoryBackend::default());
    let (fa, wa) = vault(&a);
    let (fb, wb) = vault(&b);

    // the other vault's words do not open this one
    let r = block_on(LocalRoot::remove_from_device(&fa, &wb, &a));
    assert!(matches!(r, Err(PassError::Auth(c)) if c == "wrong_words"));
    let r = block_on(LocalRoot::remove_from_device(&fa, "nonsense", &a));
    assert!(matches!(r, Err(PassError::Auth(_))));
    assert_eq!(block_on(a.list("")).unwrap().len(), 4);

    block_on(LocalRoot::remove_from_device(&fa, &wa, &a)).unwrap();
    assert!(block_on(a.list("")).unwrap().is_empty());
    assert!(block_on(LocalRootFile::load(&a)).unwrap().is_none());

    // the second vault survives and still opens
    assert_eq!(block_on(b.list("")).unwrap().len(), 4);
    let f = block_on(LocalRootFile::load(&b)).unwrap().unwrap();
    assert!(f.has_secret("face-id"));
    LocalRoot::check_master_key(&fb, &wb).unwrap();
}
