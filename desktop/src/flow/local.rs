//! Local-vault jobs: create, show the phrase, mark it saved, recover with the phrase.
use std::path::Path;

use beebeeb_pass::local::{LocalCreate, LocalRoot, LocalRootFile};
use beebeeb_pass::store::LocalTransport;
use zeroize::Zeroizing;

use super::*;
use crate::local::FsBackend;
use crate::net::block_on;

/// The credential name of the platform unlock seal in `root.json`.
pub const LOCAL_PLATFORM: &str = "platform-unlock";

/// The local root file on disk, if there is one.
pub fn load_file(dir: &Path) -> Option<LocalRootFile> {
    block_on(LocalRootFile::load(&FsBackend::new(dir)))
        .ok()
        .flatten()
}

/// Files without a saved root (a crash, an unused copy) are wrapped under a lost root: clear them first.
pub(super) fn stray(dir: &Path) {
    if !crate::local::has_local(dir) {
        crate::local::erase_local(dir);
    }
}

fn open(s: &Shared, dir: &Path, root: LocalRoot) -> Result<Opened, Fail> {
    let store = block_on(LocalTransport::open(FsBackend::new(dir))).map_err(|_| Fail::Disk)?;
    let vault = lock(s).open_local(root, store).map_err(|_| Fail::Failed)?;
    Ok(Opened {
        vault,
        keybag: None,
        note: None,
    })
}

/// Make the offline vault: root, optional platform unlock, saved through `FsBackend`, then opened.
/// Nothing is written when the platform unlock was asked for and fails.
#[cfg(test)]
pub fn create(
    s: &Shared,
    dir: &Path,
    password: Zeroizing<String>,
    want_hello: bool,
    now_ms: i64,
) -> Result<Opened, Fail> {
    let secret = if want_hello {
        Some(hello::secret(true).map_err(Fail::Hello)?)
    } else {
        None
    };
    stray(dir);
    let (root, mut file) = LocalRoot::create(&password, now_ms).map_err(|_| Fail::Failed)?;
    if let Some(secret) = &secret {
        root.add_secret(&mut file, LOCAL_PLATFORM, secret)
            .map_err(|_| Fail::Failed)?;
    }
    block_on(file.save(&FsBackend::new(dir))).map_err(|_| Fail::Disk)?;
    open(s, dir, root)
}

/// Master key first: the words were made and confirmed in `create`; this seals them under the password, adds the
/// optional platform unlock, saves through `FsBackend` and opens the vault. Nothing is written when the platform
/// unlock fails; the `LocalCreate` comes back then, so the same words can go on. After `finish` it cannot.
pub fn create_master_first(
    s: &Shared,
    dir: &Path,
    create: LocalCreate,
    password: Zeroizing<String>,
    want_hello: bool,
    now_ms: i64,
) -> Result<Opened, (Fail, Option<LocalCreate>)> {
    let secret = if want_hello {
        match hello::secret(true) {
            Ok(x) => Some(x),
            Err(e) => return Err((Fail::Hello(e), Some(create))),
        }
    } else {
        None
    };
    stray(dir);
    let mut create = create;
    let (root, mut file) = create
        .finish(&password, now_ms)
        .map_err(|_| (Fail::Failed, None))?;
    if let Some(secret) = &secret {
        root.add_secret(&mut file, LOCAL_PLATFORM, secret)
            .map_err(|_| (Fail::Failed, None))?;
    }
    // The words were confirmed before `finish` would run.
    file.phrase_saved = true;
    block_on(file.save(&FsBackend::new(dir))).map_err(|_| (Fail::Disk, None))?;
    open(s, dir, root).map_err(|f| (f, None))
}

/// The 12 words of the open local vault.
pub fn phrase_words(s: &Shared, dir: &Path) -> Result<Zeroizing<Vec<String>>, Fail> {
    let file = load_file(dir).ok_or(Fail::Failed)?;
    let phrase = {
        let sess = lock(s);
        let root = sess.local_root().ok_or(Fail::Failed)?;
        root.phrase(&file).map_err(|_| Fail::Failed)?
    };
    Ok(Zeroizing::new(
        phrase.split_whitespace().map(str::to_string).collect(),
    ))
}

/// The same words, after the vault password is typed again.
pub fn phrase_words_with_password(
    s: &Shared,
    dir: &Path,
    password: &str,
) -> Result<Zeroizing<Vec<String>>, Fail> {
    let file = load_file(dir).ok_or(Fail::Failed)?;
    LocalRoot::open_password(&file, password).map_err(|_| Fail::WrongPassword)?;
    phrase_words(s, dir)
}

pub fn mark_phrase_saved(_s: &Shared, dir: &Path) -> Result<(), Fail> {
    let mut file = load_file(dir).ok_or(Fail::Failed)?;
    file.phrase_saved = true;
    block_on(file.save(&FsBackend::new(dir))).map_err(|_| Fail::Disk)
}

/// Forgot the password: the phrase opens the vault and a new password replaces the old one.
pub fn recover(
    s: &Shared,
    dir: &Path,
    phrase: &str,
    new_password: Zeroizing<String>,
) -> Result<Opened, Fail> {
    let mut file = load_file(dir).ok_or(Fail::Failed)?;
    let root = LocalRoot::open_phrase(&file, phrase.trim()).map_err(|_| Fail::BadPhrase)?;
    root.set_password(&mut file, &new_password)
        .map_err(|_| Fail::Failed)?;
    block_on(file.save(&FsBackend::new(dir))).map_err(|_| Fail::Disk)?;
    open(s, dir, root)
}
