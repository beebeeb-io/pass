//! The on-disk local vault: files under `<data_dir>/local/` (po-08 minimal; po-14 hardens it).
use std::path::{Path, PathBuf};

use beebeeb_pass::error::PassError;
use beebeeb_pass::store::LocalBackend;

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
        if name.is_empty()
            || name.starts_with('/')
            || name.contains('\\')
            || name.split('/').any(|p| p == ".." || p == ".")
        {
            return Err(PassError::Format(format!("bad file name: {name}")));
        }
        Ok(self.root.join(name))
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
        match std::fs::remove_file(self.path(name)?) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io(e)),
        }
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, PassError> {
        let mut all = Vec::new();
        walk(&self.root, "", &mut all).map_err(io)?;
        all.retain(|n| n.starts_with(prefix));
        all.sort();
        Ok(all)
    }
}

/// Is there a local vault on this PC?
pub fn has_local(data_dir: &Path) -> bool {
    data_dir
        .join(LOCAL_DIR)
        .join(beebeeb_pass::local::ROOT_FILE)
        .is_file()
}

/// Delete every local file.
pub fn erase_local(data_dir: &Path) {
    let _ = std::fs::remove_dir_all(data_dir.join(LOCAL_DIR));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::block_on;

    #[test]
    fn fs_backend_round_trips() {
        let dir = std::env::temp_dir().join(format!("bbpass-local-{}", uuid::Uuid::new_v4()));
        let b = FsBackend::new(&dir);
        assert!(!has_local(&dir));
        block_on(async {
            assert_eq!(b.read("a.json").await.unwrap(), None);
            b.write("a.json", b"one").await.unwrap();
            b.write("a.json", b"two").await.unwrap();
            b.write("att/x", b"att").await.unwrap();
            b.write("root.json", b"{}").await.unwrap();
            assert_eq!(b.read("a.json").await.unwrap(), Some(b"two".to_vec()));
            assert_eq!(b.list("att/").await.unwrap(), vec!["att/x".to_string()]);
            assert_eq!(b.list("").await.unwrap().len(), 3);
            b.remove("a.json").await.unwrap();
            b.remove("a.json").await.unwrap();
            assert_eq!(b.read("a.json").await.unwrap(), None);
            assert!(b.write("../evil", b"x").await.is_err());
        });
        assert!(has_local(&dir));
        erase_local(&dir);
        assert!(!has_local(&dir));
    }
}
