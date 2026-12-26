//! The on-disk local vault: files under `<data_dir>/local/` (po-08 minimal; po-14 hardens it).
use std::path::{Path, PathBuf};

use beebeeb_pass::error::PassError;
use beebeeb_pass::store::{LocalBackend, StoreLock, file_stamp, lock_folder};

pub const LOCAL_DIR: &str = "local";

pub struct FsBackend {
    root: PathBuf,
}

impl FsBackend {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            root: data_dir.join(LOCAL_DIR),
        }
    }

    fn path(&self, name: &str) -> Result<PathBuf, PassError> {
        check_name(name)?;
        Ok(self.root.join(name))
    }
}

/// Names are `[A-Za-z0-9._/-]`, split by `/` into non-empty parts, none of them `.` or `..`.
fn check_name(name: &str) -> Result<(), PassError> {
    let ok = !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'/' | b'-'))
        && name
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..");
    if ok {
        Ok(())
    } else {
        Err(PassError::Format("bad file name".into()))
    }
}

fn io(e: std::io::Error) -> PassError {
    PassError::Cache(format!("local files: {e}"))
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) -> std::io::Result<()> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for e in rd {
        let e = e?;
        let name = format!("{rel}{}", e.file_name().to_string_lossy());
        if e.file_type()?.is_dir() {
            walk(&e.path(), &format!("{name}/"), out)?;
        } else if !name.ends_with(".tmp") {
            out.push(name);
        }
    }
    Ok(())
}

impl LocalBackend for FsBackend {
    async fn read(&self, name: &str) -> Result<Option<Vec<u8>>, PassError> {
        match std::fs::read(self.path(name)?) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io(e)),
        }
    }
    async fn write(&self, name: &str, bytes: &[u8]) -> Result<(), PassError> {
        crate::keybag::write_atomic(&self.path(name)?, bytes).map_err(io)
    }
    async fn remove(&self, name: &str) -> Result<(), PassError> {
        crate::keybag::wipe_remove(&self.path(name)?).map_err(io)
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, PassError> {
        if !prefix.is_empty() {
            let p = prefix.strip_suffix('/').unwrap_or(prefix);
            // The prefix may end in a partial name; only its folder part is checked.
            check_name(p.trim_end_matches('/'))?;
        }
        let mut all = Vec::new();
        let (dir, rel) = match prefix.rfind('/') {
            Some(i) => (self.root.join(&prefix[..i]), prefix[..=i].to_string()),
            None => (self.root.clone(), String::new()),
        };
        walk(&dir, &rel, &mut all).map_err(io)?;
        all.retain(|n| n.starts_with(prefix));
        all.sort();
        Ok(all)
    }
    async fn lock(&self) -> Result<StoreLock, PassError> {
        lock_folder(&self.root)
    }
    async fn stamp(&self, name: &str) -> Option<String> {
        file_stamp(&self.path(name).ok()?)
    }
}

/// Is there a local vault on this computer?
pub fn has_local(data_dir: &Path) -> bool {
    data_dir
        .join(LOCAL_DIR)
        .join(beebeeb_pass::local::ROOT_FILE)
        .is_file()
}

/// Move the local files, whole, to a folder of their own beside `local/` (`local-unreadable-1`, `-2`, ...): a vault that
/// cannot be read makes room for a backup, and nothing of it is deleted. Returns that folder.
pub fn set_aside(data_dir: &Path) -> std::io::Result<PathBuf> {
    let mut n = 1;
    let to = loop {
        let p = data_dir.join(format!("{LOCAL_DIR}-unreadable-{n}"));
        if !p.exists() {
            break p;
        }
        n += 1;
    };
    std::fs::rename(data_dir.join(LOCAL_DIR), &to)?;
    Ok(to)
}

/// Delete every local file. The trash watch is not one of them: an unused copy goes while the account's vault stays.
pub fn erase_local(data_dir: &Path) {
    let root = data_dir.join(LOCAL_DIR);
    // Wipe every file (including `.tmp` leftovers), then the folders.
    wipe_tree(&root);
    let _ = std::fs::remove_dir_all(&root);
}

fn wipe_tree(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => wipe_tree(&p),
            _ => {
                let _ = crate::keybag::wipe_remove(&p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::block_on;

    fn tmp() -> PathBuf {
        std::env::temp_dir().join(format!("bbpass-local-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn fs_backend_round_trips() {
        let dir = tmp();
        let b = FsBackend::new(&dir);
        assert!(!has_local(&dir));
        block_on(async {
            assert_eq!(b.read("a.json").await.unwrap(), None);
            b.write("a.json", b"one").await.unwrap();
            b.write("a.json", b"two").await.unwrap();
            b.write("att/x/1", b"att").await.unwrap();
            b.write("root.json", b"{}").await.unwrap();
            assert_eq!(b.read("a.json").await.unwrap(), Some(b"two".to_vec()));
            assert_eq!(b.list("att/").await.unwrap(), vec!["att/x/1".to_string()]);
            assert_eq!(b.list("").await.unwrap().len(), 3);
            b.remove("a.json").await.unwrap();
            b.remove("a.json").await.unwrap();
            assert_eq!(b.read("a.json").await.unwrap(), None);
        });
        assert!(has_local(&dir));
        erase_local(&dir);
        assert!(!has_local(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_names_refused() {
        let dir = tmp();
        let b = FsBackend::new(&dir);
        block_on(async {
            for n in [
                "../x",
                "/x",
                "C:x",
                "a/../../b",
                "a\\b",
                "",
                "a//b",
                "./x",
                "x/",
                "a b",
            ] {
                assert!(b.write(n, b"x").await.is_err(), "{n}");
                assert!(b.read(n).await.is_err(), "{n}");
                assert!(b.remove(n).await.is_err(), "{n}");
            }
            assert!(b.list("../").await.is_err());
        });
        assert!(!dir.exists());
    }

    #[test]
    fn erase_leaves_nothing_and_unix_mode_private() {
        let dir = tmp();
        let b = FsBackend::new(&dir);
        block_on(async {
            b.write("root.json", b"{}").await.unwrap();
            b.write("att/a/1", b"x").await.unwrap();
        });
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(dir.join(LOCAL_DIR).join("att/a/1")).unwrap();
            assert_eq!(m.permissions().mode() & 0o777, 0o600);
        }
        std::fs::write(dir.join(LOCAL_DIR).join("att/a/stray.tmp"), b"s").unwrap();
        erase_local(&dir);
        assert!(!dir.join(LOCAL_DIR).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn thousand_attachments_list() {
        let dir = tmp();
        let b = FsBackend::new(&dir);
        block_on(async {
            let mut want = Vec::new();
            for i in 0..1000 {
                let n = format!("att/id{}/{}", i % 50, i);
                b.write(&n, b"x").await.unwrap();
                want.push(n);
            }
            b.write("root.json", b"{}").await.unwrap();
            want.sort();
            assert_eq!(b.list("att/").await.unwrap(), want);
            assert_eq!(b.list("att/id7/").await.unwrap().len(), 20);
        });
        erase_local(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
