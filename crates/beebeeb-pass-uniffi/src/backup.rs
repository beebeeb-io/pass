//! The offline vault's backup file by path, for hosts that keep it as a file (iCloud, Files). No session: all of it
//! works while the vault is locked. The rules are in `beebeeb_pass::backup`; errors are its codes as `Failed`.
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::Arc;

use beebeeb_pass::backup::{
    BackupError, BackupFileInfo, BackupOptions, BackupSecret, backup_check_from, backup_peek_from,
    backup_restore_from, backup_write_file, store_fingerprint,
};
use zeroize::Zeroizing;

use crate::local::{LocalStorage, StorageBackend};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

/// `store_id` and the counts are nil for a words-only file that was not opened with its words yet.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct BackupInfoFfi {
    pub created_ms: i64,
    pub store_id: Option<String>,
    pub vaults: Option<u32>,
    pub items: Option<u32>,
    pub attachments: Option<u32>,
    pub device: Option<String>,
    pub password_opens: bool,
}

/// What opens a backup file.
#[derive(uniffi::Enum)]
pub enum BackupSecretFfi {
    Password { password: String },
    Words { words: String },
}

impl From<BackupSecretFfi> for BackupSecret {
    fn from(s: BackupSecretFfi) -> Self {
        match s {
            BackupSecretFfi::Password { password } => Self::Password(Zeroizing::new(password)),
            BackupSecretFfi::Words { words } => Self::Words(Zeroizing::new(words)),
        }
    }
}

fn out(i: BackupFileInfo) -> BackupInfoFfi {
    let n = |c: Option<usize>| c.map(|c| u32::try_from(c).unwrap_or(u32::MAX));
    BackupInfoFfi {
        created_ms: i.created_ms,
        store_id: i.store_id.map(|s| s.to_string()),
        vaults: n(i.vaults),
        items: n(i.items),
        attachments: n(i.attachments),
        device: i.device,
        password_opens: i.password_opens,
    }
}

fn open(path: &str) -> R<BufReader<File>> {
    let f = File::open(path).map_err(|_| PassFfiError::msg(BackupError::Io))?;
    Ok(BufReader::new(f))
}

/// Writes a backup of the vault in `storage` to `path`, which must not exist (`already_exists`). `words_only` leaves
/// the password out: only the 12 words open it. The result always has the counts. An error leaves no file:
/// `no_local_vault`, `empty_store`, `store_busy` (the vault kept changing), `backup_too_large` (over 4 GB with its
/// attachments: trying again does not help) or `io_failed` (disk full, unreadable).
#[uniffi::export]
pub fn local_backup_write_file(
    storage: Arc<dyn LocalStorage>,
    path: String,
    now_ms: i64,
    device: Option<String>,
    words_only: bool,
) -> R<BackupInfoFfi> {
    let opts = BackupOptions {
        now_ms,
        device,
        words_only,
    };
    let from = StorageBackend(storage);
    block_on(backup_write_file(&from, Path::new(&path), &opts))
        .map(out)
        .map_err(PassFfiError::msg)
}

/// Reads the whole file and checks every entry: `not_a_backup`, `backup_damaged`, `backup_too_new`.
#[uniffi::export]
pub fn local_backup_peek_file(path: String) -> R<BackupInfoFfi> {
    backup_peek_from(open(&path)?)
        .map(out)
        .map_err(PassFfiError::msg)
}

/// The peek, and the secret opens the vault in it: `wrong_password`, `wrong_words`, `password_not_in_backup`.
/// Writes nothing.
#[uniffi::export]
pub fn local_backup_check_file(path: String, secret: BackupSecretFfi) -> R<BackupInfoFfi> {
    let secret = secret.into();
    backup_check_from(open(&path)?, &secret)
        .map(out)
        .map_err(PassFfiError::msg)
}

/// Restores the file into `storage`, which must be empty (`already_exists`). Checks the file and the secret first; a
/// failure leaves `storage` empty. The vault is then locked: open it with the password, or with `local_recover`.
#[uniffi::export]
pub fn local_backup_restore_file(
    storage: Arc<dyn LocalStorage>,
    path: String,
    secret: BackupSecretFfi,
) -> R<BackupInfoFfi> {
    let secret = secret.into();
    let into = StorageBackend(storage);
    block_on(backup_restore_from(open(&path)?, &into, &secret))
        .map(out)
        .map_err(PassFfiError::msg)
}

/// Another value whenever the vault changed, but not when a password was only used; nil without a vault, or when it cannot be read.
#[uniffi::export]
pub fn local_store_fingerprint(storage: Arc<dyn LocalStorage>) -> Option<String> {
    block_on(store_fingerprint(&StorageBackend(storage))).unwrap_or(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    use std::path::PathBuf;

    const PW: &str = "correct horse battery staple";
    const NEW_PW: &str = "another horse battery staple";

    /// A host that must never be called in local mode.
    struct NoNet;
    impl HttpFetch for NoNet {
        fn request(
            &self,
            _: String,
            p: String,
            _: Option<String>,
            _: Option<String>,
        ) -> Result<HttpReply, FetchError> {
            panic!("network used: {p}")
        }
        fn request_with_headers(
            &self,
            _: String,
            p: String,
            _: Option<String>,
            _: Option<String>,
            _: std::collections::HashMap<String, String>,
        ) -> Result<HttpReply, FetchError> {
            panic!("network used: {p}")
        }
        fn request_bytes(
            &self,
            _: String,
            p: String,
            _: Option<Vec<u8>>,
            _: Option<String>,
            _: Option<String>,
        ) -> Result<HttpBytesReply, FetchError> {
            panic!("network used: {p}")
        }
    }
    fn fetch() -> Arc<dyn HttpFetch> {
        Arc::new(NoNet)
    }

    struct Quiet;
    impl AttachProgress for Quiet {
        fn on_progress(&self, _: u32, _: u32) {}
    }

    /// Files in a folder, as the iOS app group store.
    struct Folder(PathBuf);
    impl LocalStorage for Folder {
        fn read(&self, name: String) -> Result<Option<Vec<u8>>, PassFfiError> {
            match std::fs::read(self.0.join(name)) {
                Ok(b) => Ok(Some(b)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(PassFfiError::msg(e)),
            }
        }
        fn write(&self, name: String, bytes: Vec<u8>) -> Result<(), PassFfiError> {
            let p = self.0.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).map_err(PassFfiError::msg)?;
            std::fs::write(p, bytes).map_err(PassFfiError::msg)
        }
        fn remove(&self, name: String) -> Result<(), PassFfiError> {
            match std::fs::remove_file(self.0.join(name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(PassFfiError::msg(e)),
                _ => Ok(()),
            }
        }
        fn list(&self, prefix: String) -> Result<Vec<String>, PassFfiError> {
            let (mut out, mut dirs) = (Vec::new(), vec![self.0.clone()]);
            while let Some(d) = dirs.pop() {
                for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        dirs.push(p);
                    } else {
                        let n = p.strip_prefix(&self.0).unwrap().to_str().unwrap();
                        out.push(n.replace('\\', "/"));
                    }
                }
            }
            out.retain(|n| n.starts_with(&prefix));
            out.sort();
            Ok(out)
        }
        fn folder(&self) -> Option<String> {
            self.0.to_str().map(str::to_string)
        }
    }

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let d = std::env::temp_dir().join(format!("bbpass-ffi-backup-{}", new_id()));
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        fn store(&self, name: &str) -> Arc<dyn LocalStorage> {
            Arc::new(Folder(self.0.join(name)))
        }
        fn path(&self, name: &str) -> String {
            self.0.join(name).to_str().unwrap().into()
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn rows(s: &PassSession) -> (String, Vec<serde_json::Value>) {
        let v: serde_json::Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
        let vid = v[0]["id"].as_str().unwrap().to_string();
        let r: serde_json::Value =
            serde_json::from_str(&s.pull_items(vid.clone(), 0).unwrap()).unwrap();
        (vid, r["items"].as_array().unwrap().clone())
    }

    /// A vault with one login that has `file` attached; its 12 words and the attachment id.
    fn vault(st: Arc<dyn LocalStorage>, file: &[u8]) -> (String, String) {
        let s = PassSession::local_create(st, fetch(), PW.into(), 1).unwrap();
        let (vid, id) = (rows(&s).0, new_id());
        let item = serde_json::json!({"type":"login","title":"Northwind","username":"u","password":"p","urls":[],"notes":"","tags":[],"favorite":false,"created":1,"updated":1});
        s.save_item(vid.clone(), id.clone(), item.to_string(), 0)
            .unwrap();
        s.attach_upload(
            vid,
            id,
            "f.bin".into(),
            "x/y".into(),
            file.to_vec(),
            Arc::new(Quiet),
        )
        .unwrap();
        s.local_add_secret("face-id".into(), vec![7; 32]).unwrap();
        let (_, r) = rows(&s);
        let att = r[0]["item"]["attachments"][0]["id"].as_str().unwrap();
        (s.local_phrase_words().unwrap().join(" "), att.into())
    }

    fn holds(s: &PassSession, att: &str, file: &[u8]) {
        let (vid, r) = rows(s);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0]["item"]["title"], "Northwind");
        let id = r[0]["id"].as_str().unwrap().to_string();
        assert!(s.attach_download(vid, id, att.into()).unwrap() == file);
    }

    fn code<T>(r: R<T>) -> String {
        match r {
            Err(PassFfiError::Failed { message }) => message,
            _ => panic!("no code"),
        }
    }
    fn words(w: &str) -> BackupSecretFfi {
        BackupSecretFfi::Words { words: w.into() }
    }
    fn password(p: &str) -> BackupSecretFfi {
        BackupSecretFfi::Password { password: p.into() }
    }

    #[test]
    fn locked_vault_goes_to_a_file_and_comes_back_whole() {
        let d = Dir::new();
        let live = d.store("live");
        let file: Vec<u8> = (0..5_000_000u32).map(|i| (i % 251) as u8).collect();
        // The session is gone after this line: everything below works on a locked vault.
        let (w, att) = vault(live.clone(), &file);
        assert_eq!(local_store_fingerprint(live.clone()).unwrap().len(), 64);
        assert_eq!(local_store_fingerprint(d.store("none")), None);

        // Words only: the words, then a new password.
        let p = d.path("words.bbpass-backup");
        let info =
            local_backup_write_file(live.clone(), p.clone(), 9, Some("iPhone 17".into()), true)
                .unwrap();
        assert_eq!(
            (info.vaults, info.items, info.attachments),
            (Some(1), Some(1), Some(1))
        );
        let peek = local_backup_peek_file(p.clone()).unwrap();
        assert_eq!(
            (&peek.store_id, peek.vaults, peek.items, peek.attachments),
            (&None, None, None, None)
        );
        assert_eq!(
            (peek.created_ms, peek.device.as_deref(), peek.password_opens),
            (9, Some("iPhone 17"), false)
        );
        assert_eq!(local_backup_check_file(p.clone(), words(&w)).unwrap(), info);
        let st = d.store("from-words");
        assert_eq!(
            code(local_backup_restore_file(
                st.clone(),
                p.clone(),
                password(PW)
            )),
            "password_not_in_backup"
        );
        assert!(!local_exists(st.clone()));
        assert_eq!(
            local_backup_restore_file(st.clone(), p.clone(), words(&w)).unwrap(),
            info
        );
        assert!(PassSession::local_open_password(st.clone(), fetch(), PW.into()).is_err());
        assert!(
            PassSession::local_open_secret(st.clone(), fetch(), "face-id".into(), vec![7; 32])
                .is_err()
        );
        let s = PassSession::local_recover(st.clone(), fetch(), w, NEW_PW.into()).unwrap();
        holds(&s, &att, &file);
        drop(s);
        let s = PassSession::local_open_password(st.clone(), fetch(), NEW_PW.into()).unwrap();
        holds(&s, &att, &file);

        // A normal file: the password.
        let q = d.path("normal.bbpass-backup");
        let info = local_backup_write_file(live.clone(), q.clone(), 9, None, false).unwrap();
        assert_eq!(local_backup_peek_file(q.clone()).unwrap(), info);
        let st2 = d.store("from-password");
        assert_eq!(
            code(local_backup_check_file(q.clone(), password("wrong wrong"))),
            "wrong_password"
        );
        local_backup_restore_file(st2.clone(), q.clone(), password(PW)).unwrap();
        let s = PassSession::local_open_password(st2.clone(), fetch(), PW.into()).unwrap();
        holds(&s, &att, &file);

        // The other codes, as the hosts match them.
        let bad = d.path("bad");
        std::fs::write(&bad, b"no").unwrap();
        assert_eq!(code(local_backup_peek_file(bad)), "not_a_backup");
        assert_eq!(code(local_backup_peek_file(d.path("absent"))), "io_failed");
        let zip = std::fs::read(&q).unwrap();
        let cut = d.path("cut");
        std::fs::write(&cut, &zip[..zip.len() / 2]).unwrap();
        assert_eq!(code(local_backup_peek_file(cut)), "backup_damaged");
        assert_eq!(
            code(local_backup_check_file(q.clone(), words("no such words"))),
            "wrong_words"
        );
        assert_eq!(
            code(local_backup_restore_file(st2, q.clone(), password(PW))),
            "already_exists"
        );
        assert_eq!(
            code(local_backup_write_file(live, q, 9, None, false)),
            "already_exists"
        );
        assert_eq!(
            code(local_backup_write_file(
                d.store("none"),
                d.path("n"),
                9,
                None,
                true
            )),
            "no_local_vault"
        );
    }

    /// Peak memory of this process since `reset`, in MB.
    #[cfg(target_os = "linux")]
    fn peak(reset: bool) -> u64 {
        if reset {
            std::fs::write("/proc/self/clear_refs", "5").unwrap();
        }
        let s = std::fs::read_to_string("/proc/self/status").unwrap();
        let l = s.lines().find(|l| l.starts_with("VmHWM:")).unwrap();
        l.split_whitespace().nth(1).unwrap().parse::<u64>().unwrap() / 1024
    }

    /// Starts the peak again at the first write: what a restore needs once the secret is proved.
    #[cfg(target_os = "linux")]
    struct PeakFromFirstWrite(Arc<dyn LocalStorage>, std::sync::Once);
    #[cfg(target_os = "linux")]
    impl LocalStorage for PeakFromFirstWrite {
        fn read(&self, name: String) -> Result<Option<Vec<u8>>, PassFfiError> {
            self.0.read(name)
        }
        fn write(&self, name: String, bytes: Vec<u8>) -> Result<(), PassFfiError> {
            self.1.call_once(|| {
                peak(true);
            });
            self.0.write(name, bytes)
        }
        fn remove(&self, name: String) -> Result<(), PassFfiError> {
            self.0.remove(name)
        }
        fn list(&self, prefix: String) -> Result<Vec<String>, PassFfiError> {
            self.0.list(prefix)
        }
        fn folder(&self) -> Option<String> {
            self.0.folder()
        }
    }

    /// Slow, and the peak is the whole process's, so alone:
    /// `cargo test -p beebeeb-pass-uniffi --lib f16 -- --ignored --nocapture` (needs 1 GB in TMPDIR).
    ///
    /// Writing, reading and restoring 300 MB stay under 200 MB. Proving the secret does not: core's Argon2 takes 256 MiB
    /// for the words and for the password, as every unlock does. So there the big file is held to a small one's peak.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "300 MB; run alone"]
    fn f16_300_mb_of_attachments_are_never_in_memory() {
        let d = Dir::new();
        let live = d.store("live");
        let (w, _) = vault(live.clone(), b"small");
        let small = d.path("small.bbpass-backup");
        local_backup_write_file(live.clone(), small.clone(), 9, None, true).unwrap();
        const FRAME: usize = 4 * 1024 * 1024 + 28;
        for a in 0..3u8 {
            for i in 0..25u8 {
                let bytes = (0..FRAME)
                    .map(|n| (n as u32).wrapping_mul(2_654_435_761).to_be_bytes()[0] ^ a ^ i)
                    .collect();
                live.write(format!("att/big{a}/{i}"), bytes).unwrap();
            }
        }
        let p = d.path("big.bbpass-backup");

        let start = peak(true);
        let info = local_backup_write_file(live.clone(), p.clone(), 9, None, true).unwrap();
        let write = peak(false);
        assert_eq!(info.attachments, Some(4));
        assert!(std::fs::metadata(&p).unwrap().len() > 300_000_000);

        peak(true);
        local_backup_peek_file(p.clone()).unwrap();
        let read = peak(false);

        peak(true);
        local_backup_check_file(small, words(&w)).unwrap();
        let check_small = peak(false);
        peak(true);
        local_backup_check_file(p.clone(), words(&w)).unwrap();
        let check_big = peak(false);

        let st = d.store("back");
        let into = Arc::new(PeakFromFirstWrite(st.clone(), std::sync::Once::new()));
        local_backup_restore_file(into, p, words(&w)).unwrap();
        let restore = peak(false);
        eprintln!(
            "F16 peak MB: before {start}, write {write}, read back {read}, restore after the secret {restore}, \
             secret check: big file {check_big}, small file {check_small}"
        );

        let names = live.list("att/".into()).unwrap();
        assert_eq!(st.list("att/".into()).unwrap(), names);
        for n in names {
            assert!(st.read(n.clone()).unwrap() == live.read(n).unwrap());
        }
        assert!(write < 200 && read < 200 && restore < 200);
        assert!(check_big < check_small + 20);
    }
}
