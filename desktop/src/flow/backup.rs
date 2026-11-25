//! Backup jobs for the offline vault: write a backup file into a folder, keep the newest 7, decide when one is
//! due, and restore one into an empty data folder. Everything in a backup is already ciphertext.
use std::path::{Path, PathBuf};

use beebeeb_pass::backup::{backup_peek, backup_restore, backup_write, BackupInfo, BACKUP_EXT};
use beebeeb_pass::local::{LocalRoot, LocalRootFile};
use beebeeb_pass::store::MemoryBackend;
use zeroize::Zeroizing;

use super::*;
use crate::local::{FsBackend, LOCAL_DIR};
use crate::net::block_on;

/// What opens a backup being restored.
pub enum Secret {
    Password(Zeroizing<String>),
    Phrase(Zeroizing<String>),
}

/// Backups kept in the folder.
pub const KEEP: usize = 7;
/// Changes that make a backup due even when one was made today.
pub const CHANGES_DUE: usize = 25;
const NAME_PREFIX: &str = "Beebeeb Pass backup ";
const PREFS_FILE: &str = "backup-prefs.json";
const DAY_MS: i64 = 86_400_000;

/// `local/backup-prefs.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BackupPrefs {
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub last_ms: Option<i64>,
}

impl BackupPrefs {
    fn path(dir: &Path) -> PathBuf {
        dir.join(LOCAL_DIR).join(PREFS_FILE)
    }

    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(Self::path(dir))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) {
        if let Ok(json) = serde_json::to_vec(self) {
            let _ = crate::keybag::write_atomic(&Self::path(dir), &json);
        }
    }

    /// The chosen folder, or `Documents/Beebeeb Pass backups` of this person.
    pub fn folder_or_default(&self) -> PathBuf {
        match self
            .folder
            .as_deref()
            .map(str::trim)
            .filter(|f| !f.is_empty())
        {
            Some(f) => PathBuf::from(f),
            None => default_folder(),
        }
    }
}

fn default_folder() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join("Documents").join("Beebeeb Pass backups")
}

/// `YYYY-MM-DD HHMM` in UTC.
fn stamp(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}{:02}",
        rem / 3600,
        rem % 3600 / 60
    )
}

pub fn file_name(now_ms: i64) -> String {
    format!("{NAME_PREFIX}{}.{BACKUP_EXT}", stamp(now_ms))
}

/// Is this one of ours (so pruning never touches anything else)?
fn is_ours(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(NAME_PREFIX) else {
        return false;
    };
    let Some(stamp) = rest.strip_suffix(&format!(".{BACKUP_EXT}")) else {
        return false;
    };
    let b = stamp.as_bytes();
    b.len() == 15
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b' '
        && b.iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 4 | 7 | 10) || c.is_ascii_digit())
}

/// Delete all but the newest `keep` of our files in `folder`. Returns how many went.
pub fn prune(folder: &Path, keep: usize) -> usize {
    let Ok(rd) = std::fs::read_dir(folder) else {
        return 0;
    };
    let mut ours: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            is_ours(&n).then(|| (n, e.path()))
        })
        .collect();
    // The date is in the name, so the name order is the age order.
    ours.sort();
    let extra = ours.len().saturating_sub(keep);
    ours.iter()
        .take(extra)
        .filter(|(_, p)| std::fs::remove_file(p).is_ok())
        .count()
}

/// Back up the offline vault in `dir` into `folder`, then keep the newest 7 there.
pub fn write_now(_s: &Shared, dir: &Path, folder: &Path, now_ms: i64) -> Result<PathBuf, Fail> {
    let bytes = block_on(backup_write(&FsBackend::new(dir), now_ms)).map_err(|_| Fail::Failed)?;
    let path = folder.join(file_name(now_ms));
    crate::keybag::write_atomic(&path, &bytes).map_err(|_| Fail::Disk)?;
    prune(folder, KEEP);
    let mut p = BackupPrefs::load(dir);
    p.last_ms = Some(now_ms);
    p.save(dir);
    Ok(path)
}

/// Due on lock: something changed, and either no backup yet, a new day, or 25 changes.
pub fn due(prefs: &BackupPrefs, now_ms: i64, changes: usize) -> bool {
    if changes >= CHANGES_DUE {
        return true;
    }
    if changes == 0 {
        return false;
    }
    match prefs.last_ms {
        None => true,
        Some(last) => last.div_euclid(DAY_MS) != now_ms.div_euclid(DAY_MS),
    }
}

/// Counts from a backup file, for the screen before anything is restored.
pub fn peek(file: &Path) -> Result<BackupInfo, Fail> {
    let bytes = std::fs::read(file).map_err(|_| Fail::Disk)?;
    backup_peek(&bytes).map_err(|_| Fail::Failed)
}

fn open_secret(file: &LocalRootFile, secret: &Secret) -> Result<LocalRoot, Fail> {
    match secret {
        Secret::Password(p) => LocalRoot::open_password(file, p).map_err(|_| Fail::WrongPassword),
        Secret::Phrase(p) => LocalRoot::open_phrase(file, p.trim()).map_err(|_| Fail::BadPhrase),
    }
}

/// Restore `file` into the (empty) local vault of `dir`; the vault is then locked, as after a restart. The
/// password or phrase is checked on a copy in memory first, so a wrong one leaves nothing on disk. Refused when a
/// local vault exists.
pub fn restore(dir: &Path, file: &Path, secret: Secret) -> Result<LocalRootFile, Fail> {
    if crate::local::has_local(dir) {
        return Err(Fail::Failed);
    }
    super::local::stray(dir);
    let bytes = std::fs::read(file).map_err(|_| Fail::Disk)?;
    let trial = MemoryBackend::default();
    let root_file = block_on(backup_restore(&bytes, &trial)).map_err(|_| Fail::Failed)?;
    open_secret(&root_file, &secret)?;
    block_on(backup_restore(&bytes, &FsBackend::new(dir))).map_err(|_| {
        crate::local::erase_local(dir);
        Fail::Disk
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::Net;
    use crate::session::Session;
    use beebeeb_pass::model::{Item, ItemType};

    const PW: &str = "correct horse battery staple 42";

    fn tmp() -> PathBuf {
        std::env::temp_dir().join(format!("bbpass-backup-{}", Uuid::new_v4()))
    }

    fn shared() -> Shared {
        Arc::new(Mutex::new(Session::new(Net::live("http://127.0.0.1:9"))))
    }

    /// A local vault in `dir` with `n` notes; returns the recovery phrase.
    fn vault(dir: &Path, n: usize) -> (Shared, String) {
        let s = shared();
        let opened = local::create(&s, dir, Zeroizing::new(PW.to_string()), false, 1_000).unwrap();
        for i in 0..n {
            let item = Item::new(ItemType::Note, format!("note {i}"), 1_000 + i as i64);
            lock(&s)
                .put(&opened.vault.vault_id, Uuid::new_v4(), item)
                .unwrap();
        }
        let words = local::phrase_words(&s, dir).unwrap().join(" ");
        (s, words)
    }

    #[test]
    fn write_now_makes_a_file_whose_peek_counts_match() {
        let (dir, out) = (tmp(), tmp());
        let (s, _) = vault(&dir, 3);
        let path = write_now(&s, &dir, &out, 1_700_000_000_000).unwrap();
        assert_eq!(
            path.file_name().unwrap().to_string_lossy(),
            "Beebeeb Pass backup 2023-11-14 2213.bbpass-backup"
        );
        let info = peek(&path).unwrap();
        assert_eq!((info.items, info.attachments, info.vaults), (3, 0, 1));
        assert_eq!(BackupPrefs::load(&dir).last_ms, Some(1_700_000_000_000));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn prune_keeps_seven_and_only_ours() {
        let out = tmp();
        std::fs::create_dir_all(&out).unwrap();
        for d in 1..=10 {
            std::fs::write(out.join(file_name(d * DAY_MS)), b"x").unwrap();
        }
        for other in [
            "notes.txt",
            "Beebeeb Pass backup old.bbpass-backup",
            "photo.bbpass-backup",
        ] {
            std::fs::write(out.join(other), b"x").unwrap();
        }
        assert_eq!(prune(&out, KEEP), 3);
        let mut left: Vec<String> = std::fs::read_dir(&out)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left.len(), 10);
        assert!(!left.contains(&file_name(3 * DAY_MS)));
        assert!(left.contains(&file_name(4 * DAY_MS)));
        assert!(left.contains(&"notes.txt".to_string()));
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn restore_opens_with_password_and_with_phrase() {
        let (dir, out) = (tmp(), tmp());
        let (s, words) = vault(&dir, 2);
        let path = write_now(&s, &dir, &out, 5_000).unwrap();
        for secret in [
            Secret::Password(Zeroizing::new(PW.to_string())),
            Secret::Phrase(Zeroizing::new(words.clone())),
        ] {
            let fresh = tmp();
            assert_eq!(
                restore(
                    &fresh,
                    &path,
                    Secret::Password(Zeroizing::new("wrong wrong wrong 1".into()))
                )
                .unwrap_err(),
                Fail::WrongPassword
            );
            assert!(
                !crate::local::has_local(&fresh),
                "a wrong password writes nothing"
            );
            restore(&fresh, &path, secret).unwrap();
            let s2 = shared();
            let opened =
                unlock_local(&s2, &fresh, How::Password(Zeroizing::new(PW.to_string()))).unwrap();
            assert_eq!(opened.vault.items.len(), 2);
            let _ = std::fs::remove_dir_all(&fresh);
        }
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn restore_over_an_existing_vault_is_refused() {
        let (dir, out) = (tmp(), tmp());
        let (s, _) = vault(&dir, 1);
        let path = write_now(&s, &dir, &out, 5_000).unwrap();
        let before = std::fs::read(dir.join("local").join("store.json")).unwrap();
        assert_eq!(
            restore(
                &dir,
                &path,
                Secret::Password(Zeroizing::new(PW.to_string()))
            )
            .unwrap_err(),
            Fail::Failed
        );
        assert_eq!(
            std::fs::read(dir.join("local").join("store.json")).unwrap(),
            before
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn po90_create_and_restore_clear_stray_local_files() {
        let (dir, out) = (tmp(), tmp());
        let stray = dir.join("local").join("stray.bin");
        std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
        std::fs::write(&stray, b"orphan").unwrap();
        let (s, _) = {
            let s = shared();
            local::create(&s, &dir, Zeroizing::new(PW.to_string()), false, 1_000).unwrap();
            (s, ())
        };
        assert!(!stray.exists(), "create cleared it");
        let path = write_now(&s, &dir, &out, 1_700_000_000_000).unwrap();
        // restore into a fresh dir that holds only strays
        let dir2 = tmp();
        let stray2 = dir2.join("local").join("stray.bin");
        std::fs::create_dir_all(stray2.parent().unwrap()).unwrap();
        std::fs::write(&stray2, b"orphan").unwrap();
        restore(
            &dir2,
            &path,
            Secret::Password(Zeroizing::new(PW.to_string())),
        )
        .unwrap();
        assert!(!stray2.exists() && crate::local::has_local(&dir2));
        for d in [&dir, &dir2, &out] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn due_table() {
        let noon = 100 * DAY_MS + DAY_MS / 2;
        let at = |last: Option<i64>| BackupPrefs {
            folder: None,
            last_ms: last,
        };
        // never backed up: due once something exists
        assert!(due(&at(None), noon, 1));
        assert!(!due(&at(None), noon, 0));
        // same day: not again, however late
        assert!(!due(&at(Some(noon - 1000)), noon + 1000, 24));
        assert!(!due(&at(Some(100 * DAY_MS)), 101 * DAY_MS - 1, 5));
        // next day: due with changes, not without
        assert!(due(&at(Some(noon)), 101 * DAY_MS, 1));
        assert!(!due(&at(Some(noon)), 105 * DAY_MS, 0));
        // 25 changes: due even the same day
        assert!(due(&at(Some(noon - 1000)), noon, 25));
    }
}
