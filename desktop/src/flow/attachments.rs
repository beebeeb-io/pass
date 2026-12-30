//! The attachments jobs: upload, download, delete, and the storage meter. Errors here are sentences for the
//! person (the area has its own, since "couldn't open the vault" is the wrong thing to say about a file).

#[allow(unused_imports)]
use super::*;

use std::path::PathBuf;

use beebeeb_pass::attach::{self, MAX_FILE_SIZE};
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::envelope::ItemKey;
use beebeeb_pass::error::TransportError as Te;

use crate::net::block_on;
use crate::session::Client;

/// What went wrong with a file, in words.
pub fn why(e: &PassError) -> String {
    match e {
        _ if is_offline(e) => "Beebeeb can't be reached. Check your connection.".into(),
        _ if is_unauthorized(e) => Fail::Expired.words().into(),
        _ if e.plan_refusal().is_some() => Fail::PlanEnded.words().into(),
        PassError::Limit(words) => words.clone(),
        PassError::Transport(Te::Http { status: 413, .. }) => {
            "Your storage is full. Free some space or pick a smaller file.".into()
        }
        PassError::Decrypt => "That file couldn't be opened. It may be damaged.".into(),
        _ => "Beebeeb couldn't finish that. Nothing was changed.".into(),
    }
}

/// A MIME type from the file's extension; anything unknown is plain bytes.
pub fn mime_for(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "txt" | "md" => "text/plain",
        "csv" => "text/csv",
        "json" => "application/json",
        "zip" => "application/zip",
        "doc" | "docx" => "application/msword",
        "xls" | "xlsx" => "application/vnd.ms-excel",
        _ => "application/octet-stream",
    }
}

/// A file name that is safe to write into a folder: no path parts, no characters Windows refuses.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        "attachment".into()
    } else {
        cleaned
    }
}

/// `dir/name`, or `dir/name (2).ext` and so on when that is taken: a download never overwrites a file.
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let name = safe_name(name);
    let first = dir.join(&name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Where downloads go: the person's Downloads folder, else the home folder, else the working folder.
pub fn downloads_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    match home {
        Some(h) if h.join("Downloads").is_dir() => h.join("Downloads"),
        Some(h) => h,
        None => PathBuf::from("."),
    }
}

/// The storage meter: `(used, quota)` in bytes.
pub fn usage(s: &Shared) -> Result<(u64, u64), String> {
    let sess = lock(s);
    if sess.is_local() {
        // On this computer: what the attachments of every vault here add up to, no quota.
        let mut used = 0;
        for (vault, _, _) in sess.vaults() {
            let items = sess.full_items(&vault).map_err(|e| why(&e))?;
            let files = items.iter().flat_map(|(_, i)| i.attachments.iter());
            used += files.map(|a| a.size).sum::<u64>();
        }
        return Ok((used, 0));
    }
    block_on(attach::usage(&sess.auth)).map_err(|e| why(&e))
}

/// Keep the offline copy current. Local mode has none (`cache.json` is account-only).
fn save_copy(snap: &Snapshot, dir: &Path) {
    if !snap.is_empty() {
        let _ = snap.save(dir);
    }
}

/// A client for `vault` beside the session, with `item` as the session's cache holds it (and its key and the vault
/// revision), so the file job does not pull the whole vault again. `None` in a local vault (or one whose key is not
/// here): then the job runs under the session. `upload`: a file that a lock cut off can still be taken back.
fn beside(s: &Shared, vault: &Uuid, item: &Uuid, upload: bool) -> Option<Client> {
    let sess = lock(s);
    let mut c = if upload {
        sess.beside_upload(vault)?
    } else {
        sess.beside(vault)?
    };
    if let Some(cached) = sess.sync.cache().get_item(vault, item).ok().flatten() {
        let _ = c.cache_mut().put_item(vault, item, cached);
        if let Ok(rev) = sess.sync.cache().vault_revision(vault) {
            let _ = c.cache_mut().set_vault_revision(vault, rev);
        }
        if let Some(ik) = sess.sync.item_key(vault, item) {
            c.set_item_key(*vault, *item, ItemKey::from_bytes(*ik.as_bytes()));
        }
    }
    Some(c)
}

/// Read the file at `path`, encrypt it and upload it as an attachment of `item`; then show the vault as the
/// server now has it. `progress(done, total)` runs after each 4 MiB chunk.
pub fn upload(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    item: Uuid,
    path: &Path,
    progress: &mut dyn FnMut(u32, u32),
) -> Result<OpenVault, String> {
    let meta = std::fs::metadata(path).map_err(|_| "That file can't be found.".to_string())?;
    if !meta.is_file() {
        return Err("That isn't a file.".into());
    }
    if meta.len() > MAX_FILE_SIZE as u64 {
        return Err(format!(
            "Attachments can be at most {} MB.",
            MAX_FILE_SIZE / (1024 * 1024)
        ));
    }
    let bytes = std::fs::read(path).map_err(|_| "That file can't be read.".to_string())?;
    let name = safe_name(
        &path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    );
    match beside(s, &vault, &item, true) {
        Some(mut c) => {
            // The session is free meanwhile: a lock stops the transfer at its next request.
            block_on(attach::upload(
                &mut c,
                &vault,
                &item,
                &name,
                mime_for(&name),
                &bytes,
                progress,
            ))
            .map_err(|e| why(&e))?;
            let mut sess = lock(s);
            block_on(sess.sync.pull(&vault)).map_err(|e| why(&e))?;
            let (vault, snap) = sess.current_of(&vault, true).map_err(|e| why(&e))?;
            save_copy(&snap, dir);
            Ok(vault)
        }
        None => {
            let mut guard = lock(s);
            let sess = &mut *guard;
            block_on(attach::upload(
                &mut sess.sync,
                &vault,
                &item,
                &name,
                mime_for(&name),
                &bytes,
                progress,
            ))
            .map_err(|e| why(&e))?;
            let (vault, snap) = sess.current_of(&vault, true).map_err(|e| why(&e))?;
            save_copy(&snap, dir);
            Ok(vault)
        }
    }
}

/// Download, decrypt and write the attachment into `into`; returns where it landed.
pub fn download(
    s: &Shared,
    vault: Uuid,
    item: Uuid,
    att: &str,
    name: &str,
    into: &Path,
) -> Result<PathBuf, String> {
    let bytes = match beside(s, &vault, &item, false) {
        Some(mut c) => block_on(attach::download(&mut c, &vault, &item, att)).map_err(|e| why(&e))?,
        None => {
            let mut guard = lock(s);
            block_on(attach::download(&mut guard.sync, &vault, &item, att))
                .map_err(|e| why(&e))?
        }
    };
    let target = free_path(into, name);
    std::fs::write(&target, bytes)
        .map_err(|_| "Beebeeb couldn't save the file to that folder.".to_string())?;
    Ok(target)
}

pub fn delete_attachment(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    item: Uuid,
    att: &str,
) -> Result<OpenVault, String> {
    let mut guard = lock(s);
    let sess = &mut *guard;
    block_on(attach::remove(&mut sess.sync, &vault, &item, att)).map_err(|e| why(&e))?;
    let (vault, snap) = sess.current_of(&vault, true).map_err(|e| why(&e))?;
    save_copy(&snap, dir);
    Ok(vault)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mime_by_extension() {
        assert_eq!(mime_for("Lease agreement.PDF"), "application/pdf");
        assert_eq!(mime_for("floor.png"), "image/png");
        assert_eq!(mime_for("noext"), "application/octet-stream");
    }

    #[test]
    fn names_cannot_escape_the_folder() {
        assert_eq!(safe_name("..\\..\\Windows\\evil.exe"), "evil.exe");
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("a:b?.txt"), "a_b_.txt");
        assert_eq!(safe_name(".."), "attachment");
        assert_eq!(safe_name(""), "attachment");
    }

    #[test]
    fn download_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("bbpass-att-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_path(&dir, "a.pdf"), dir.join("a.pdf"));
        std::fs::write(dir.join("a.pdf"), b"x").unwrap();
        assert_eq!(free_path(&dir, "a.pdf"), dir.join("a (2).pdf"));
        std::fs::write(dir.join("a (2).pdf"), b"x").unwrap();
        assert_eq!(free_path(&dir, "a.pdf"), dir.join("a (3).pdf"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn too_big_is_refused_before_reading() {
        let dir = std::env::temp_dir().join(format!("bbpass-att-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("big.bin");
        let file = std::fs::File::create(&f).unwrap();
        file.set_len(MAX_FILE_SIZE as u64 + 1).unwrap();
        let shared: Shared = Arc::new(Mutex::new(Session::new(crate::net::Net::live(
            "http://127.0.0.1:1",
        ))));
        let r = upload(
            &shared,
            &dir,
            Uuid::new_v4(),
            Uuid::new_v4(),
            &f,
            &mut |_, _| {},
        );
        assert!(r.err().unwrap().contains("at most 100 MB"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn signed_in_attach_saves_its_copy_once() {
        // The copy used to call itself and overflow the stack after an upload.
        let src = std::env::temp_dir().join(format!("bbpass-att-{}", Uuid::new_v4()));
        let dst = std::env::temp_dir().join(format!("bbpass-att-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        let body = br#"{"v":1,"last_synced":0,"vaults":[]}"#;
        std::fs::write(src.join("cache.json"), body).unwrap();
        let snap = Snapshot::load(&src).unwrap();
        save_copy(&snap, &dst);
        assert_eq!(std::fs::read(dst.join("cache.json")).unwrap(), body);
        let _ = std::fs::remove_dir_all(&src);
        let _ = std::fs::remove_dir_all(&dst);
    }

    fn local_shared(dir: &Path, server: &crate::net::fake::Server) -> (Shared, Uuid) {
        use beebeeb_pass::local::LocalRoot;
        use beebeeb_pass::store::LocalTransport;
        let backend = || crate::local::FsBackend::new(dir);
        let (root, file) = LocalRoot::create("correct horse battery staple 91!", 0).unwrap();
        block_on(file.save(&backend())).unwrap();
        let store = block_on(LocalTransport::open(backend())).unwrap();
        let mut sess = Session::new(crate::net::Net::new(server.clone()));
        let v = sess.open_local(root, store).unwrap();
        (Arc::new(Mutex::new(sess)), v.vault_id)
    }

    #[test]
    fn local_mode_attaches_without_a_request() {
        use beebeeb_pass::model::ItemType;
        let dir = std::env::temp_dir().join(format!("bbpass-att-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let server = crate::net::fake::Server::default();
        let (shared, vault) = local_shared(&dir, &server);
        let item = Uuid::new_v4();
        lock(&shared)
            .put(&vault, item, Item::new(ItemType::Note, "n", 1))
            .unwrap();
        let data: Vec<u8> = (0..9 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
        let f = dir.join("nine.bin");
        std::fs::write(&f, &data).unwrap();
        let v = upload(&shared, &dir, vault, item, &f, &mut |_, _| {}).unwrap();
        let att = v
            .items
            .iter()
            .find(|(i, _)| *i == item)
            .unwrap()
            .1
            .attachments[0]
            .clone();
        assert_eq!(att.size, data.len() as u64);
        assert_eq!(usage(&shared).unwrap(), (data.len() as u64, 0));
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let p = download(&shared, vault, item, &att.id, "nine.bin", &out).unwrap();
        assert_eq!(std::fs::read(p).unwrap(), data);
        let v = delete_attachment(&shared, &dir, vault, item, &att.id).unwrap();
        assert!(
            v.items
                .iter()
                .find(|(i, _)| *i == item)
                .unwrap()
                .1
                .attachments
                .is_empty()
        );
        assert_eq!(usage(&shared).unwrap(), (0, 0));
        assert!(!dir.join("cache.json").exists());
        assert_eq!(server.calls(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An online account with its vault loaded: the client, the vault and the data folder.
    fn online_shared(server: &crate::net::fake::Server, phrase: &str) -> (Shared, Uuid, PathBuf) {
        let dir = std::env::temp_dir().join(format!("bbpass-att-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut sess = Session::new(crate::net::Net::new(server.clone()));
        sess.adopt_session("tok-1");
        sess.unlock(&beebeeb_pass::auth::master_from_phrase(phrase).unwrap())
            .unwrap();
        let (vault, snap) = sess.load_online().unwrap();
        save_copy(&snap, &dir);
        (Arc::new(Mutex::new(sess)), vault.vault_id, dir)
    }

    fn seeded() -> (crate::net::fake::Server, String) {
        let server = crate::net::fake::Server::default();
        let (phrase, _) = beebeeb_core::recovery::generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        (server, phrase)
    }

    #[test]
    fn the_session_is_free_during_an_upload() {
        use beebeeb_pass::model::ItemType;
        let (server, phrase) = seeded();
        let (shared, vault, dir) = online_shared(&server, &phrase);
        let item = Uuid::new_v4();
        crate::flow::save(&shared, &dir, vault, item, Item::new(ItemType::Note, "n", 1)).unwrap();
        let f = dir.join("nine.bin");
        std::fs::write(&f, vec![7u8; 9 * 1024 * 1024]).unwrap();
        let mut seen = 0;
        let v = upload(&shared, &dir, vault, item, &f, &mut |done, total| {
            assert!(
                shared.try_lock().is_ok(),
                "the session is free while chunk {done} of {total} goes up"
            );
            seen += 1;
        })
        .unwrap();
        assert!(seen >= 2, "the progress ran {seen} times");
        let att = &v.items.iter().find(|(i, _)| *i == item).unwrap().1.attachments;
        assert_eq!(att.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lock_stops_an_upload_and_the_item_has_no_file() {
        use beebeeb_pass::model::ItemType;
        let (server, phrase) = seeded();
        let (shared, vault, dir) = online_shared(&server, &phrase);
        let item = Uuid::new_v4();
        crate::flow::save(&shared, &dir, vault, item, Item::new(ItemType::Note, "n", 1)).unwrap();
        let f = dir.join("nine.bin");
        std::fs::write(&f, vec![7u8; 9 * 1024 * 1024]).unwrap();
        let (inside, d) = (shared.clone(), dir.clone());
        let r = std::thread::spawn(move || {
            upload(&inside, &d, vault, item, &f, &mut |done, _| {
                if done == 1 {
                    lock(&inside).lock();
                }
            })
        })
        .join()
        .unwrap();
        assert!(r.is_err(), "the upload went on after the lock");
        let mut fresh = Session::new(crate::net::Net::new(server.clone()));
        fresh.adopt_session("tok-1");
        fresh
            .unlock(&beebeeb_pass::auth::master_from_phrase(&phrase).unwrap())
            .unwrap();
        let (v, _) = fresh.load_online().unwrap();
        let atts = &v.items.iter().find(|(i, _)| *i == item).unwrap().1.attachments;
        assert!(atts.is_empty(), "the item got a file after a stopped upload");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
