//! Backup: write, peek, restore. Few Argon2 calls (256 MiB each).
use std::io::Write;

use beebeeb_pass::api::PassTransport;
use beebeeb_pass::attach;
use beebeeb_pass::backup::{backup_peek, backup_restore, backup_write};
use beebeeb_pass::cache::MemoryCache;
use beebeeb_pass::envelope::VaultKey;
use beebeeb_pass::local::{LocalRoot, ROOT_FILE};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, ItemType, VaultMeta};
use beebeeb_pass::store::{LocalBackend, LocalTransport, MemoryBackend};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::PassError;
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
const TITLE: &str = "Zebra-Secret-Title-77";

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (n, b) in entries {
        z.start_file(*n, o).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn backup_round_trip() {
    block_on(async {
        let (root, mut file) = LocalRoot::create(PW, 5).unwrap();
        root.add_secret(&mut file, "face-id", &[7u8; 32]).unwrap();
        let src = MemoryBackend::default();
        file.save(&src).await.unwrap();
        let mut c = SyncClient::new(
            LocalTransport::open(src.clone()).await.unwrap(),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        );
        let vid = Uuid::new_v4();
        c.create_vault(
            vid,
            VaultKey::from_bytes([7u8; 32]),
            b"w",
            &VaultMeta {
                name: "Personal".into(),
                icon: String::new(),
                color: String::new(),
            },
        )
        .await
        .unwrap();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        c.save_item(&vid, &a, Item::new(ItemType::Login, TITLE, 1))
            .await
            .unwrap();
        c.save_item(&vid, &b, Item::new(ItemType::Login, "Other", 1))
            .await
            .unwrap();
        let data: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        let att = attach::upload(&mut c, &vid, &a, "f.bin", "x/y", &data, &mut |_, _| {})
            .await
            .unwrap();

        let bytes = backup_write(&src, 99).await.unwrap();
        assert!(!bytes.windows(TITLE.len()).any(|w| w == TITLE.as_bytes()));
        let info = backup_peek(&bytes).unwrap();
        assert_eq!(
            (
                info.created_ms,
                info.store_id,
                info.vaults,
                info.items,
                info.attachments
            ),
            (99, file.store_id, 1, 2, 1)
        );

        let dst = MemoryBackend::default();
        let got = backup_restore(&bytes, &dst).await.unwrap();
        assert!(!got.has_secret("face-id") && !file.without_device_secrets().has_secret("face-id"));
        let loaded = beebeeb_pass::local::LocalRootFile::load(&dst)
            .await
            .unwrap()
            .unwrap();
        assert!(!loaded.has_secret("face-id"));
        let phrase = root.phrase(&file).unwrap();
        let by_pw = LocalRoot::open_password(&got, PW).unwrap();
        let by_ph = LocalRoot::open_phrase(&got, &phrase).unwrap();
        assert_eq!(by_pw.pass_root().as_bytes(), root.pass_root().as_bytes());
        assert_eq!(by_ph.pass_root().as_bytes(), root.pass_root().as_bytes());

        let mut c2 = SyncClient::new(
            LocalTransport::open(dst.clone()).await.unwrap(),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        );
        c2.add_vault_key(vid, VaultKey::from_bytes([7u8; 32]));
        let items = c2.transport().list_items(&vid, 0).await.unwrap();
        assert_eq!(items.items.len(), 2);
        let back = attach::download(&mut c2, &vid, &a, &att.id).await.unwrap();
        assert!(back == data);

        // non-empty backend refuses
        assert!(backup_restore(&bytes, &dst).await.is_err());
        let only_root = MemoryBackend::default();
        only_root.write(ROOT_FILE, b"{}").await.unwrap();
        assert!(backup_restore(&bytes, &only_root).await.is_err());
    });
}

#[test]
fn bad_archives_fail() {
    block_on(async {
        let dst = MemoryBackend::default();
        assert!(backup_restore(b"garbage", &dst).await.is_err());
        assert!(backup_peek(b"garbage").is_err());
        for n in [
            "../x",
            "/abs",
            "att/../x",
            "att/a/../../x",
            "other.json",
            "att/a",
        ] {
            let z = zip_of(&[(n, b"x")]);
            assert!(matches!(
                backup_restore(&z, &dst).await,
                Err(PassError::Format(_))
            ));
        }
        assert!(dst.list("").await.unwrap().is_empty());
    });
}

#[test]
fn restore_with_many_entries_is_fast() {
    // 30,000 unique tiny entries: the duplicate-name check must be linear (HashSet), not quadratic.
    let names: Vec<String> = (0..30_000).map(|i| format!("att/{i}/0")).collect();
    let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).collect();
    let zip = zip_of(&entries);
    let t = std::time::Instant::now();
    let r = block_on(backup_restore(&zip, &MemoryBackend::default()));
    assert!(
        matches!(r, Err(PassError::Format(_)) | Err(_)),
        "no manifest: refused"
    );
    assert!(t.elapsed().as_secs() < 5, "took {:?}", t.elapsed());
}
