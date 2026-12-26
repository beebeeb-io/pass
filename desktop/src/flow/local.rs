//! Local-vault jobs: create, show the master key, mark it saved, recover with it.
use std::path::Path;

use beebeeb_pass::local::{LocalCreate, LocalRoot, LocalRootFile};
use beebeeb_pass::store::{LocalBackend, LocalTransport};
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

/// There is a local root file, and it is damaged or from a newer version. A file the system refused to read just now is not
/// one: it may be fine.
pub fn unreadable(dir: &Path) -> bool {
    match block_on(LocalRootFile::load(&FsBackend::new(dir))) {
        Ok(_) | Err(PassError::Cache(_)) => false,
        Err(_) => true,
    }
}

/// A create in progress. Whatever goes wrong before the vault is on disk, a retry goes on with the same 12 words.
pub enum Create {
    /// The words, before the password step.
    Words(LocalCreate),
    /// Sealed under a password, but not on disk yet.
    Sealed(Box<(LocalRoot, LocalRootFile)>),
}

/// Why a create stopped.
pub enum CreateFail {
    /// Nothing was written; the same words go on.
    Again(Fail, Create),
    /// Nothing was written and the words are spent.
    Spent,
    /// There is a vault here already. It was not touched, and these words are not its words.
    Exists,
    /// The vault is on disk under these words but did not open: the lock screen opens it.
    Unopened(Fail),
}

/// Why a new root was not saved.
pub(super) enum NoRoot {
    Exists,
    Disk,
}

/// Save the root of a NEW vault, never over another one: the check and the write happen under the store's lock, so a
/// second window cannot come in between. `clear` drops files without a root first. A root of the same vault is fine.
pub(super) fn save_new_root(dir: &Path, file: &LocalRootFile, clear: bool) -> Result<(), NoRoot> {
    let b = FsBackend::new(dir);
    let _held = block_on(b.lock()).map_err(|_| NoRoot::Disk)?;
    if crate::local::has_local(dir) {
        let same = load_file(dir).is_some_and(|f| f.store_id == file.store_id);
        return if same { Ok(()) } else { Err(NoRoot::Exists) };
    }
    if clear {
        stray(dir);
        crate::session::forget_trash_watch(dir);
    }
    block_on(file.save(&b)).map_err(|_| NoRoot::Disk)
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

/// Master key first: the words were made in `create` and the person ticked that they are saved. This seals them under
/// the password, adds the optional platform unlock, saves through `FsBackend` and opens the vault. Nothing is written
/// when the platform unlock fails or a vault is here already.
pub fn create_master_first(
    s: &Shared,
    dir: &Path,
    create: Create,
    password: Zeroizing<String>,
    want_hello: bool,
    now_ms: i64,
) -> Result<(Opened, LocalRootFile), CreateFail> {
    // Said before the prompt; `save_new_root` is what guards it.
    if crate::local::has_local(dir) {
        return Err(CreateFail::Exists);
    }
    let secret = if want_hello {
        match hello::secret(true) {
            Ok(x) => Some(x),
            Err(e) => return Err(CreateFail::Again(Fail::Hello(e), create)),
        }
    } else {
        None
    };
    let (root, mut file) = match create {
        Create::Words(mut c) => match c.finish(&password, now_ms) {
            Ok(made) => made,
            // A refused `finish` leaves the words in place; one that broke half way does not.
            Err(_) if c.words().is_empty() => return Err(CreateFail::Spent),
            Err(_) => return Err(CreateFail::Again(Fail::Failed, Create::Words(c))),
        },
        // A retry: the password may be another one by now, and the platform unlock is asked again.
        Create::Sealed(mut made) => {
            let (root, file) = &mut *made;
            if root.set_password(file, &password).is_err() {
                return Err(CreateFail::Again(Fail::Failed, Create::Sealed(made)));
            }
            file.remove_secret(LOCAL_PLATFORM);
            *made
        }
    };
    if let Some(secret) = &secret
        && root.add_secret(&mut file, LOCAL_PLATFORM, secret).is_err()
    {
        let made = Create::Sealed(Box::new((root, file)));
        return Err(CreateFail::Again(Fail::Failed, made));
    }
    // The password step comes only after the "I have saved my master key" tick.
    file.phrase_saved = true;
    match save_new_root(dir, &file, true) {
        Ok(()) => {}
        Err(NoRoot::Exists) => return Err(CreateFail::Exists),
        Err(NoRoot::Disk) => {
            let made = Create::Sealed(Box::new((root, file)));
            return Err(CreateFail::Again(Fail::Disk, made));
        }
    }
    match open(s, dir, root) {
        Ok(o) => Ok((o, file)),
        Err(f) => Err(CreateFail::Unopened(f)),
    }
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

/// Forgot the password: the master key opens the vault and a new password replaces the old one.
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
