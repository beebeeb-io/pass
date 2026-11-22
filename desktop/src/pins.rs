//! The pin store on disk: who this account has pinned and compared (crypto-review H1.4/H1.5), sealed under the master
//! key next to the account file (`peers.json`, base64 of core's `PeerStore::seal`). Only ciphertext is written.
//!
//! A missing, unreadable or foreign file is an empty store, so the worst case is one more compare, never a pin that is
//! trusted without having been compared.

use std::path::Path;

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::peers::PeerStore;

const FILE: &str = "peers.json";

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The store in `dir`, opened with `master`; empty when there is none or it does not open. The clock is set.
pub fn load_in(dir: &Path, master: &MasterKey) -> PeerStore {
    let mut store = std::fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|blob| PeerStore::open(master, &blob).ok())
        .unwrap_or_default();
    store.set_now(now_ms());
    store
}

/// Seals and writes the store when it changed. An error is not fatal: the next change tries again.
pub fn save_in(dir: &Path, master: &MasterKey, store: &mut PeerStore) -> bool {
    if !store.is_dirty() {
        return true;
    }
    match store.seal(master) {
        Ok(blob) => crate::keybag::write_atomic(&dir.join(FILE), blob.as_bytes()).is_ok(),
        Err(_) => false,
    }
}

/// Deletes the pin store in `dir` (sign-out, account change): the next share compares again.
pub fn erase_in(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(FILE));
}

/// Deletes the pin store when the account in `dir` is not `email` (nothing there counts as another account).
pub fn erase_unless_account(dir: &Path, email: &str) {
    if crate::keybag::Keybag::load(dir).is_none_or(|b| !b.email.eq_ignore_ascii_case(email)) {
        erase_in(dir);
    }
}

pub fn load(master: &MasterKey) -> PeerStore {
    load_in(&crate::keybag::data_dir(), master)
}

pub fn save(master: &MasterKey, store: &mut PeerStore) -> bool {
    save_in(&crate::keybag::data_dir(), master, store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use beebeeb_core::kdf::derive_master_key;

    fn master(p: &str) -> MasterKey {
        derive_master_key(p, &[7u8; 16]).expect("key")
    }

    #[test]
    fn a_missing_or_foreign_file_is_an_empty_store_and_a_clean_store_writes_nothing() {
        let dir = std::env::temp_dir().join(format!("bbpass-pins-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let m = master("one");
        assert!(load_in(&dir, &m).peers().is_empty());
        let mut s = load_in(&dir, &m);
        assert!(save_in(&dir, &m, &mut s));
        assert!(!dir.join(FILE).exists(), "nothing changed, nothing written");
        std::fs::write(dir.join(FILE), "not a blob").unwrap();
        assert!(load_in(&dir, &m).peers().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn erase_removes_the_pin_file_and_an_account_change_does_too() {
        let dir = std::env::temp_dir().join(format!("bbpass-pins-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let m = master("one");
        let pin = |dir: &Path| {
            let blob = PeerStore::new().seal(&m).unwrap();
            std::fs::write(dir.join(FILE), blob).unwrap();
        };
        pin(&dir);
        erase_in(&dir);
        assert!(!dir.join(FILE).exists());
        // Same account signing in again keeps its pins; another account (or none) loses them.
        crate::keybag::Keybag::create("a", "a@b.c", &m, "t", "pw", None)
            .unwrap()
            .save(&dir)
            .unwrap();
        pin(&dir);
        erase_unless_account(&dir, "A@b.c");
        assert!(dir.join(FILE).exists());
        erase_unless_account(&dir, "other@b.c");
        assert!(!dir.join(FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
