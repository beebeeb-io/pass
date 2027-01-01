//! The import jobs.

#[allow(unused_imports)]
use super::*;
use crate::net::block_on;
use crate::session::Brought;
use beebeeb_pass::api::{BulkEntry, BulkRequest, PassTransport, BULK_MAX_BYTES, BULK_MAX_ITEMS};
use beebeeb_pass::attach;
use beebeeb_pass::entry_guard::is_protected;
use beebeeb_pass::patient;
use beebeeb_pass_import::ImportFile;
use std::collections::{HashMap, HashSet};

/// How an import ended.
pub struct Imported {
    pub added: usize,
    /// Items that were already in this vault and stay as they are.
    pub here: usize,
    /// Files that were added to items that were already here or came in now.
    pub files_added: usize,
    /// Files of saved items that could not be added; the same file again tries these once more.
    pub files_failed: usize,
    /// Items that did not reach the server (rate limit that outlasted the retries, offline, rejected).
    pub failed: usize,
    /// Why a key entry in the file was not imported, in a few words ("travel mode is on"); each reason once.
    pub left_out: Vec<&'static str>,
    pub vault: Result<OpenVault, Fail>,
}

/// What an item says, without what a file or a vault makes up for it: times, ids of fields and passkeys, its files, the name of the
/// vault that an export adds as a tag, and the marks that say which file an item came from.
fn content_of(item: &Item, vault_name: &str) -> Vec<u8> {
    let mut plain = item.clone();
    plain.v = 0;
    plain.created = 0;
    plain.updated = 0;
    plain.archived = plain.archived.map(|_| 0);
    plain.trashed = plain.trashed.map(|_| 0);
    for f in &mut plain.fields {
        f.id.clear();
    }
    for section in &mut plain.sections {
        section.id.clear();
        for f in &mut section.fields {
            f.id.clear();
        }
    }
    for p in &mut plain.passkeys {
        p.id.clear();
        p.created = 0;
    }
    plain.attachments.clear();
    for mark in [
        beebeeb_pass_import::IMPORTED_FROM,
        beebeeb_pass_import::SOURCE_ID,
        beebeeb_pass_import::SOURCE_TAGS,
        beebeeb_pass_import::IMPORT_KEY,
        "import_updated",
    ] {
        plain.extra.remove(mark);
    }
    plain.tags.retain(|t| t != vault_name.trim());
    plain.tags.sort();
    beebeeb_core::hash::sha256(&serde_json::to_vec(&plain).unwrap_or_default())
}

/// An id that is the same for the same item in the same vault, so importing a file again (or retrying after a
/// lost answer) rewrites the item it made before instead of adding a copy. Timestamps and the ids of its fields are left out of it.
fn import_id(vault: &Uuid, item: &Item) -> Uuid {
    let mut plain = item.clone();
    plain.created = 0;
    plain.updated = 0;
    // The reader makes these up each time it reads the file: ids of fields and passkeys, and the time where the file has none.
    for f in &mut plain.fields {
        f.id.clear();
    }
    for p in &mut plain.passkeys {
        p.id.clear();
        p.created = 0;
    }
    // Sections too. A backup of Pass has fixed ids in the file: those stay in, so items it brought in before keep their id.
    let from = item
        .extra
        .get(beebeeb_pass_import::IMPORTED_FROM)
        .and_then(|v| v.as_str());
    if from != Some("beebeeb") {
        for s in &mut plain.sections {
            s.id.clear();
            for f in &mut s.fields {
                f.id.clear();
            }
        }
    }
    plain.archived = plain.archived.map(|_| 0);
    plain.trashed = plain.trashed.map(|_| 0);
    let mut data = vault.as_bytes().to_vec();
    data.extend(serde_json::to_vec(&plain).unwrap_or_default());
    let digest = beebeeb_core::hash::sha256(&data);
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    b[6] = (b[6] & 0x0f) | 0x50;
    b[8] = (b[8] & 0x3f) | 0x80;
    Uuid::from_bytes(b)
}

/// The item with the ids that `Item::distinct_ids` numbered put back to the one they came from.
fn with_shared_ids(item: &Item) -> Item {
    fn first(id: &str) -> Option<String> {
        let (a, n) = id.rsplit_once('-')?;
        n.parse::<u32>().ok().map(|_| a.to_string())
    }
    let mut i = item.clone();
    for n in 1..i.sections.len() {
        if let Some(id) = first(&i.sections[n].id)
            && i.sections[..n].iter().any(|s| s.id == id)
        {
            i.sections[n].id = id;
        }
    }
    for s in &mut i.sections {
        for n in 1..s.fields.len() {
            if let Some(id) = first(&s.fields[n].id)
                && s.fields[..n].iter().any(|f| f.id == id)
            {
                s.fields[n].id = id;
            }
        }
    }
    i
}

fn with_backoff<R>(
    wait: &dyn Fn(u64),
    mut job: impl FnMut() -> Result<R, PassError>,
) -> Result<R, PassError> {
    let policy = RetryPolicy::DEFAULT;
    let mut attempts = 0;
    loop {
        attempts += 1;
        let e = match job() {
            Ok(r) => return Ok(r),
            Err(e) => e,
        };
        // Only a 429 is waited out here; offline and the rest surface to the caller as they always did.
        let outcome = match &e {
            PassError::Transport(TransportError::Http { status: 429, .. }) => {
                RetryOutcome::Status(429)
            }
            _ => RetryOutcome::Fatal,
        };
        match policy.decide(attempts, outcome, None) {
            Some(ms) => wait(ms),
            None => return Err(e),
        }
    }
}

/// Which of `ids`, items that say the same, is the one an item of the file with `files` stands for: the one that holds just
/// these files, else the first.
fn best_of(sess: &Session, vault: &Uuid, ids: &[Uuid], files: &[ImportFile]) -> usize {
    let mut want: Vec<(String, u64)> = files
        .iter()
        .map(|f| (safe_name(&f.name), f.bytes.len() as u64))
        .collect();
    want.sort();
    ids.iter()
        .position(|id| {
            let Ok(Some(item)) = sess.full_item(vault, id) else {
                return false;
            };
            let mut has: Vec<(String, u64)> = item
                .attachments
                .iter()
                .map(|a| (safe_name(&a.name), a.size))
                .collect();
            has.sort();
            has == want
        })
        .unwrap_or(0)
}

/// Upload the files of an imported item, leaving out what the item already has (same name, same size). Returns how many
/// were added and how many could not be; one that fails does not stop the others.
fn add_files(
    sess: &mut Session,
    vault: &Uuid,
    id: &Uuid,
    files: Vec<ImportFile>,
    offline: &mut bool,
    wait: &dyn Fn(u64),
) -> (usize, usize) {
    let Ok(Some(item)) = sess.full_item(vault, id) else {
        return (0, files.len());
    };
    let mut has: Vec<(String, u64)> = item
        .attachments
        .iter()
        .map(|a| (safe_name(&a.name), a.size))
        .collect();
    let (mut added, mut failed) = (0, 0);
    for f in files {
        let name = safe_name(&f.name);
        let size = f.bytes.len() as u64;
        // Each one it has stands for one of the file's: an item may hold two files that look the same from outside.
        if let Some(n) = has.iter().position(|(h, s)| *h == name && *s == size) {
            has.swap_remove(n);
            continue;
        }
        if *offline {
            failed += 1;
            continue;
        }
        let mime = if f.mime.is_empty() {
            mime_for(&name)
        } else {
            f.mime.as_str()
        };
        let done = with_backoff(wait, || {
            block_on(attach::upload(
                &mut sess.sync,
                vault,
                id,
                &name,
                mime,
                &f.bytes,
                &mut |_, _| {},
            ))
        });
        match done {
            Ok(_) => added += 1,
            Err(e) => {
                *offline = is_offline(&e) || e.plan_refusal().is_some();
                failed += 1;
            }
        }
    }
    (added, failed)
}

/// What one item of the file is on its way to be, decided from what the vault holds now.
#[allow(clippy::large_enum_variant)]
enum Plan {
    /// The key entry was left out (the reason is in `left_out`).
    LeftOut,
    /// The item is here already and stays as it is; its files still go up.
    Here { id: Uuid },
    /// The item is written now (new, changed, or out of Trash).
    Write { id: Uuid, item: Item },
}

/// How many items are dealt with and how many there are; `waiting` while Pass waits for the server.
type Progress<'a> = &'a (dyn Fn(usize, usize, bool) + Send + Sync);

/// Save many items, then add their files (`files`: one list per item, or none at all). A 429 is retried with core's
/// backoff; nothing is skipped silently: the result counts what went through and what did not. Ids are stable per item,
/// so a second import adds no duplicates.
#[cfg(test)]
pub fn import(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    items: Vec<Item>,
    files: Vec<Vec<ImportFile>>,
) -> Imported {
    import_with(s, dir, vault, items, files, &|ms| {
        std::thread::sleep(std::time::Duration::from_millis(ms))
    }, &|_: usize, _: usize, _: bool| {})
}

/// `import`, telling `progress` after each part and while it waits for the server.
#[allow(clippy::too_many_arguments)]
pub fn import_counted(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    items: Vec<Item>,
    files: Vec<Vec<ImportFile>>,
    wait: &dyn Fn(u64),
    progress: Progress<'_>,
) -> Imported {
    import_with(s, dir, vault, items, files, wait, progress)
}

#[allow(clippy::too_many_arguments)]
fn import_with(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    items: Vec<Item>,
    files: Vec<Vec<ImportFile>>,
    wait: &dyn Fn(u64),
    progress: Progress<'_>,
) -> Imported {
    let mut sess = lock(s);
    let (mut added, mut here, mut failed) = (0, 0, 0);
    // What this import saved, and the items whose files come after it.
    let mut fresh = HashSet::new();
    let mut with_files = Vec::new();
    let mut files = files.into_iter();
    let mut offline = false;
    // Asked before anything is written, and only when the file holds the key entry.
    let entries: Vec<Item> = items.iter().filter(|i| is_protected(i)).cloned().collect();
    let mut kept_out = Vec::new();
    if !entries.is_empty() {
        kept_out = sess
            .keep_entries_out(&vault, &entries)
            .unwrap_or_else(|_| vec![Some("couldn't check your vaults"); entries.len()]);
    }
    let mut kept_out = kept_out.into_iter();
    // An item that was made in Pass has an id of its own, so one from the file is also looked up by what it holds. Lying in
    // Trash is part of that: one in Trash is found only by one that is in the trash of the file too.
    let vault_name = sess
        .vaults_shown()
        .into_iter()
        .find(|v| v.0 == vault)
        .map(|v| v.1)
        .unwrap_or_default();
    // What another device brought in or changed since: known first, or it would come in twice.
    let _ = block_on(sess.sync.pull(&vault));
    let mut known: HashMap<Vec<u8>, Vec<Uuid>> = HashMap::new();
    for (id, item) in sess.full_items(&vault).unwrap_or_default() {
        // An item this version can't read is no match for a file's item: it is neither counted as here nor written.
        if !is_protected(&item) && !sess.is_unread(&vault, &id) {
            known
                .entry(content_of(&item, &vault_name))
                .or_default()
                .push(id);
        }
    }
    for ids in known.values_mut() {
        ids.sort();
    }
    let mut left_out = Vec::new();
    // A local vault is written once for the whole import, not once per item; an account vault goes up in bulk parts.
    let batched = sess.with_parts(|_, c| match c.transport().local() {
        Some(l) => l.begin_batch().is_ok(),
        None => false,
    });
    let account = sess.with_parts(|_, c| c.transport().local().is_none());

    // Step 1, with the session: where each item goes, by the rules of `put_imported`. Nothing is sent here yet.
    let mut steps: Vec<(Plan, Vec<ImportFile>)> = Vec::with_capacity(items.len());
    // What a step before this one writes already.
    let mut planned: HashSet<Uuid> = HashSet::new();
    for item in items {
        let its_files = files.next().unwrap_or_default();
        if is_protected(&item)
            && let Some(why) = kept_out.next().flatten()
        {
            if !left_out.contains(&why) {
                left_out.push(why);
            }
            steps.push((Plan::LeftOut, its_files));
            continue;
        }
        let mut own = import_id(&vault, &item);
        // Before 0.2.1 the ids of sections went in as the file has them, also twice the same one.
        let before = import_id(&vault, &with_shared_ids(&item));
        if before != own
            && matches!(sess.full_item(&vault, &own), Ok(None))
            && matches!(sess.full_item(&vault, &before), Ok(Some(_)))
        {
            own = before;
        }
        // A held item that this version can't read is not this one: writing it would be refused, and nothing may
        // stand in its place. A new id makes the import a new item beside it.
        if sess.is_unread(&vault, &own) || sess.is_unread(&vault, &before) {
            own = Uuid::new_v4();
        }
        let says = content_of(&item, &vault_name);
        let by_own = is_protected(&item)
            || fresh.contains(&own)
            || planned.contains(&own)
            || match sess.full_item(&vault, &own) {
                // In Trash, while the vault holds another that says the same: that one is it, and this stays in Trash.
                Ok(Some(o)) => {
                    o.trashed.is_none() || item.trashed.is_some() || !known.contains_key(&says)
                }
                _ => false,
            };
        let id = if by_own {
            own
        } else {
            match known.get_mut(&says) {
                // The last one stays: the same item once more in the file finds it again.
                Some(ids) if ids.len() > 1 => {
                    let n = best_of(&sess, &vault, ids, &its_files);
                    ids.remove(n)
                }
                Some(ids) => ids[0],
                None => own,
            }
        };
        // The file names it twice: the second is no item that was here before, and it is not sent again.
        if fresh.contains(&id) || planned.contains(&id) {
            added += 1;
            steps.push((Plan::Here { id }, its_files));
            continue;
        }
        // Here and not in Trash: it stays as it is. In Trash: it comes back, with what it had.
        let mut item = item;
        match sess.full_item(&vault, &id) {
            Ok(Some(here_item))
                if is_protected(&here_item)
                    || here_item.trashed.is_none()
                    || item.trashed.is_some() =>
            {
                here += 1;
                steps.push((Plan::Here { id }, its_files));
                continue;
            }
            Ok(Some(here_item)) => {
                let mut back = here_item;
                back.trashed = None;
                back.updated = item.updated;
                item = back;
            }
            _ => {}
        }
        planned.insert(id);
        steps.push((Plan::Write { id, item }, its_files));
    }

    if account {
        // It takes the session itself, part by part.
        drop(sess);
        import_account(
            s,
            &vault,
            &vault_name,
            steps,
            &mut added,
            &mut here,
            &mut failed,
            &mut fresh,
            &mut with_files,
            &mut offline,
            wait,
            progress,
        );
        sess = lock(s);
    } else {
        for (plan, its_files) in steps {
            let (id, item) = match plan {
                Plan::Write { id, item } => (id, item),
                Plan::Here { id } => {
                    if !its_files.is_empty() {
                        with_files.push((id, its_files));
                    }
                    continue;
                }
                Plan::LeftOut => continue,
            };
            let wrote = write_one(
                &mut sess,
                &vault,
                id,
                &item,
                &mut fresh,
                &mut added,
                &mut here,
                &mut failed,
                &mut offline,
                wait,
            );
            if wrote && !its_files.is_empty() {
                with_files.push((id, its_files));
            }
        }
    }
    if batched {
        let flushed = sess.with_parts(|_, c| match c.transport().local() {
            Some(l) => block_on(l.commit_batch()).is_ok(),
            None => true,
        });
        if !flushed {
            // The write rolled back: nothing of this import is on disk. The cache goes back to what is, or a second import
            // would find every item "here" and write none of them.
            let _ = sess.with_parts(|_, c| {
                block_on(async {
                    let (revision, rows) = c.fetch_live(&vault, 0).await?;
                    c.record_full_fetch(&vault, revision, &rows)
                })
            });
            failed += added;
            added = 0;
            with_files.retain(|(id, _)| !fresh.contains(id));
        }
    }
    let (mut files_added, mut files_failed) = (0, 0);
    if !with_files.is_empty() && !offline {
        // Another device may have added files since: what is there now decides which ones still have to go up.
        offline = block_on(sess.sync.pull(&vault)).is_err_and(|e| is_offline(&e));
    }
    for (id, its_files) in with_files {
        // Let go between two items, so that a lock does not wait for every file.
        drop(sess);
        sess = lock(s);
        let (up, missed) = add_files(&mut sess, &vault, &id, its_files, &mut offline, wait);
        files_added += up;
        files_failed += missed;
    }
    Imported {
        added,
        here,
        files_added,
        files_failed,
        failed,
        left_out,
        vault: persist(dir, sess.current(true)),
    }
}

/// Whether the server has no bulk route: not there (404), not on POST (405), or not at all (501).
fn no_bulk_route(e: &TransportError) -> bool {
    matches!(e, TransportError::Http { status: 404 | 405 | 501, .. })
}

/// One item written on its own: `put_imported`, a 429 waited out. True when its files may go up too.
#[allow(clippy::too_many_arguments)]
fn write_one(
    sess: &mut Session,
    vault: &Uuid,
    id: Uuid,
    item: &Item,
    fresh: &mut HashSet<Uuid>,
    added: &mut usize,
    here: &mut usize,
    failed: &mut usize,
    offline: &mut bool,
    wait: &dyn Fn(u64),
) -> bool {
    if *offline {
        *failed += 1;
        return false;
    }
    match with_backoff(wait, || sess.put_imported(vault, id, item.clone())) {
        // The file names it twice: the second is no item that was here before.
        Ok(Brought::Here) if !fresh.contains(&id) => {
            *here += 1;
            true
        }
        Ok(_) => {
            fresh.insert(id);
            *added += 1;
            true
        }
        Err(e) => {
            *offline = is_offline(&e) || e.plan_refusal().is_some();
            *failed += 1;
            false
        }
    }
}

/// An account vault: parts of at most `BULK_MAX_ITEMS` and `BULK_MAX_BYTES`, each sent as one `items/bulk` request.
#[allow(clippy::too_many_arguments)]
fn import_account(
    s: &Shared,
    vault: &Uuid,
    vault_name: &str,
    steps: Vec<(Plan, Vec<ImportFile>)>,
    added: &mut usize,
    here: &mut usize,
    failed: &mut usize,
    fresh: &mut HashSet<Uuid>,
    with_files: &mut Vec<(Uuid, Vec<ImportFile>)>,
    offline: &mut bool,
    wait: &dyn Fn(u64),
    progress: Progress<'_>,
) {
    let total = steps.len();
    let mut queue: Vec<(Uuid, Item, Vec<ImportFile>)> = Vec::new();
    for (plan, its_files) in steps {
        match plan {
            Plan::LeftOut => {}
            Plan::Here { id } => {
                if !its_files.is_empty() {
                    with_files.push((id, its_files));
                }
            }
            Plan::Write { id, item } => queue.push((id, item, its_files)),
        }
    }
    if queue.is_empty() {
        return;
    }
    let mut sess = lock(s);
    let mut at = 0usize;
    let mut one_by_one = false;
    let mut refusals = 0u32;
    // Whichever way it goes, the session is let go after each part and while it waits.
    let done = |added: usize, here: usize, failed: usize| added + here + failed;
    'parts: while at < queue.len() {
        if !sess.is_unlocked() {
            *failed += queue.len() - at;
            break;
        }
        if one_by_one {
            let (id, item, its_files) = queue[at].clone();
            let wrote = write_one(
                &mut sess,
                vault,
                id,
                &item,
                fresh,
                added,
                here,
                failed,
                offline,
                wait,
            );
            at += 1;
            if wrote && !its_files.is_empty() {
                with_files.push((id, its_files));
            }
            drop(sess);
            progress(done(*added, *here, *failed), total, false);
            sess = lock(s);
            continue;
        }
        // Build one part with the session.
        let mut part: Vec<BulkEntry> = Vec::new();
        // The queue indexes whose entry is in `part`.
        let mut sent: Vec<usize> = Vec::new();
        let mut size = 16usize;
        let mut halted = false;
        while at < queue.len() {
            let (id, item, _) = &queue[at];
            match sess.with_parts(|_, c| c.bulk_entry(vault, id, item)) {
                Ok(entry) => {
                    let n = entry.ciphertext.len() + 96;
                    if !part.is_empty()
                        && (size + n > BULK_MAX_BYTES || part.len() >= BULK_MAX_ITEMS)
                    {
                        break;
                    }
                    size += n;
                    part.push(entry);
                    sent.push(at);
                    at += 1;
                }
                Err(PassError::Locked) => {
                    halted = true;
                    break;
                }
                Err(_) => {
                    *failed += 1;
                    at += 1;
                }
            }
        }
        if halted {
            *failed += sent.len() + queue.len() - at;
            break;
        }
        if part.is_empty() {
            continue;
        }
        // Send the part.
        loop {
            if !sess.is_unlocked() {
                *failed += sent.len() + queue.len() - at;
                break 'parts;
            }
            let req = BulkRequest {
                items: part.clone(),
            };
            let answer = sess.with_parts(|_, c| block_on(c.transport().put_items_bulk(vault, &req)));
            match answer {
                Ok(resp) => {
                    refusals = 0;
                    let mut locked = false;
                    for (n, &idx) in sent.iter().enumerate() {
                        let (id, item, its_files) = queue[idx].clone();
                        let mut saved = false;
                        let mut conflict = false;
                        if let Some(r) = resp.results.iter().find(|r| r.id == id) {
                            match r.status.as_str() {
                                "created" | "updated" | "unchanged" => {
                                    let rev = r.revision.unwrap_or(resp.revision);
                                    match sess.with_parts(|_, c| {
                                        c.bulk_saved(vault, &id, item.clone(), rev)
                                    }) {
                                        Ok(()) => saved = true,
                                        Err(PassError::Locked) => locked = true,
                                        Err(_) => {}
                                    }
                                }
                                _ => {}
                            }
                            conflict = r.error.as_deref() == Some("revision_conflict");
                        }
                        if !saved && !locked && conflict {
                            // One item the server would not take on top of what it has: saved on its own,
                            // which asks the server first what is there.
                            let one = with_backoff(wait, || {
                                sess.with_parts(|_, c| {
                                    block_on(c.save_item(vault, &id, item.clone()))
                                })
                            });
                            match one {
                                Ok(_) => saved = true,
                                Err(PassError::Locked) => locked = true,
                                Err(_) => {}
                            }
                        }
                        if saved {
                            fresh.insert(id);
                            *added += 1;
                            if !its_files.is_empty() {
                                with_files.push((id, its_files));
                            }
                        } else if locked || !sess.is_unlocked() {
                            // Locked meanwhile: this one and the rest count as not added.
                            *failed += sent.len() - n + queue.len() - at;
                            drop(sess);
                            progress(done(*added, *here, *failed), total, false);
                            return;
                        } else {
                            *failed += 1;
                        }
                    }
                    if locked {
                        *failed += queue.len() - at;
                        break 'parts;
                    }
                    break;
                }
                Err(e) => {
                    if matches!(e, TransportError::Network(_)) {
                        *offline = true;
                        *failed += sent.len() + queue.len() - at;
                        break 'parts;
                    }
                    if no_bulk_route(&e) {
                        // No bulk route: this part and the rest go one by one, as before.
                        one_by_one = true;
                        for (n, &idx) in sent.iter().enumerate() {
                            let (id, item, its_files) = queue[idx].clone();
                            let wrote = write_one(
                                &mut sess,
                                vault,
                                id,
                                &item,
                                fresh,
                                added,
                                here,
                                failed,
                                offline,
                                wait,
                            );
                            if wrote && !its_files.is_empty() {
                                with_files.push((id, its_files));
                            }
                            if *offline {
                                *failed += sent.len() - n - 1 + queue.len() - at;
                                at = queue.len();
                                break;
                            }
                        }
                        drop(sess);
                        progress(done(*added, *here, *failed), total, false);
                        sess = lock(s);
                        break;
                    }
                    let (status, body) = match &e {
                        TransportError::Http { status, body } => (*status, body.clone()),
                        _ => (0, String::new()),
                    };
                    if status == 429 || (500..=599).contains(&status) {
                        refusals += 1;
                        if refusals >= 6 {
                            *failed += sent.len() + queue.len() - at;
                            break 'parts;
                        }
                        let ms = if status == 429 {
                            patient::retry_after(&body) * 1000
                        } else {
                            5000
                        };
                        drop(sess);
                        progress(done(*added, *here, *failed), total, true);
                        wait(ms);
                        sess = lock(s);
                        if !sess.is_unlocked() {
                            *failed += sent.len() + queue.len() - at;
                            break 'parts;
                        }
                        // Ask first what is there, then compare: never send an item twice after an unclear answer.
                        let _ = sess.with_parts(|_, c| block_on(c.pull(vault)));
                        let mut rebuilt: Vec<BulkEntry> = Vec::new();
                        let mut still: Vec<usize> = Vec::new();
                        let mut halted = false;
                        for (n, &idx) in sent.iter().enumerate() {
                            let (id, item, its_files) = queue[idx].clone();
                            match sess.full_item(vault, &id) {
                                Ok(Some(now))
                                    if content_of(&now, vault_name)
                                        == content_of(&item, vault_name) =>
                                {
                                    fresh.insert(id);
                                    *added += 1;
                                    if !its_files.is_empty() {
                                        with_files.push((id, its_files));
                                    }
                                }
                                _ => match sess.with_parts(|_, c| c.bulk_entry(vault, &id, &item)) {
                                    Ok(entry) => {
                                        rebuilt.push(entry);
                                        still.push(idx);
                                    }
                                    Err(PassError::Locked) => {
                                        *failed += still.len() + sent.len() - n;
                                        halted = true;
                                        break;
                                    }
                                    Err(_) => *failed += 1,
                                },
                            }
                        }
                        if halted {
                            *failed += queue.len() - at;
                            break 'parts;
                        }
                        if rebuilt.is_empty() {
                            drop(sess);
                            progress(done(*added, *here, *failed), total, false);
                            sess = lock(s);
                            break;
                        }
                        part = rebuilt;
                        sent = still;
                        continue;
                    }
                    // Another refusal of the whole part: that part goes one by one.
                    for (n, &idx) in sent.iter().enumerate() {
                        let (id, item, its_files) = queue[idx].clone();
                        let wrote = write_one(
                            &mut sess,
                            vault,
                            id,
                            &item,
                            fresh,
                            added,
                            here,
                            failed,
                            offline,
                            wait,
                        );
                        if wrote && !its_files.is_empty() {
                            with_files.push((id, its_files));
                        }
                        if *offline {
                            *failed += sent.len() - n - 1 + queue.len() - at;
                            at = queue.len();
                            break;
                        }
                    }
                    drop(sess);
                    progress(done(*added, *here, *failed), total, false);
                    sess = lock(s);
                    break;
                }
            }
        }
        drop(sess);
        progress(done(*added, *here, *failed), total, false);
        sess = lock(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beebeeb_pass::api::{BulkResponse, BulkResult};
    use beebeeb_pass::model::ItemType;
    use crate::net::fake::Server;
    use crate::net::{Backend, Net};
    use beebeeb_core::recovery::{generate_recovery_phrase, recover_from_phrase};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    fn item(title: &str, at: i64) -> Item {
        Item::new(ItemType::Note, title, at)
    }

    /// The fake server with a bulk route: each entry forwards to the single-item PUT of the same fake, so the
    /// stored rows and the counts stay the fake's own.
    #[derive(Clone, Default)]
    struct BulkServer {
        inner: Server,
        bulk_calls: Arc<AtomicUsize>,
        entries_sent: Arc<AtomicUsize>,
        /// Single-item PUTs the client sent itself; `inner.puts()` also counts the entries of a bulk request.
        single_puts: Arc<AtomicUsize>,
        conflicts: Arc<AtomicUsize>,
        no_bulk: Arc<AtomicBool>,
        conflict_once: Arc<AtomicBool>,
    }

    impl Backend for BulkServer {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            if method == "POST" && path.ends_with("/items/bulk") {
                if self.no_bulk.load(Ordering::SeqCst) {
                    return Ok((404, "{}".into()));
                }
                self.bulk_calls.fetch_add(1, Ordering::SeqCst);
                let req: BulkRequest = serde_json::from_str(body.as_deref().unwrap_or("{}"))
                    .unwrap_or(BulkRequest { items: vec![] });
                self.entries_sent.fetch_add(req.items.len(), Ordering::SeqCst);
                let seg: Vec<&str> = path.split('/').collect();
                let vid = seg[4];
                let mut results = Vec::new();
                let mut revision = 1u64;
                for e in &req.items {
                    let put_path = format!("/v1/pass/vaults/{vid}/items/{}", e.id);
                    // One item the server already holds at another revision: the bulk refuses that one.
                    if self.conflict_once.swap(false, Ordering::SeqCst) {
                        self.conflicts.fetch_add(1, Ordering::SeqCst);
                        results.push(BulkResult {
                            id: e.id,
                            status: "rejected".into(),
                            revision: None,
                            error: Some("revision_conflict".into()),
                            current_revision: Some(1),
                        });
                        continue;
                    }
                    let put = serde_json::json!({
                        "ciphertext": e.ciphertext,
                        "base_revision": e.base_revision,
                    })
                    .to_string();
                    let (status, text) = self.inner.call("PUT", &put_path, Some(put))?;
                    let v: serde_json::Value =
                        serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
                    let rev = v.get("revision").and_then(|x| x.as_u64());
                    if let Some(r) = rev {
                        revision = r;
                    }
                    let result = match status {
                        200 => {
                            let status = if e.base_revision == 0 {
                                "created"
                            } else {
                                "updated"
                            };
                            BulkResult {
                                id: e.id,
                                status: status.into(),
                                revision: rev,
                                error: None,
                                current_revision: None,
                            }
                        }
                        409 => BulkResult {
                            id: e.id,
                            status: "rejected".into(),
                            revision: None,
                            error: Some("revision_conflict".into()),
                            current_revision: v.get("current_revision").and_then(|x| x.as_u64()),
                        },
                        _ => BulkResult {
                            id: e.id,
                            status: "rejected".into(),
                            revision: None,
                            error: Some("refused".into()),
                            current_revision: None,
                        },
                    };
                    results.push(result);
                }
                let resp = BulkResponse { revision, results };
                return Ok((
                    200,
                    serde_json::to_string(&resp).unwrap_or_else(|_| "{}".into()),
                ));
            }
            if method == "PUT" && path.contains("/items/") {
                self.single_puts.fetch_add(1, Ordering::SeqCst);
            }
            self.inner.call(method, path, body)
        }
        fn set_token(&self, t: Option<&str>) {
            self.inner.set_token(t);
        }
    }

    fn account(server: BulkServer) -> (Shared, Uuid, std::path::PathBuf) {
        let mut sess = Session::new(Net::new(server));
        sess.adopt_session("tok-1");
        let (phrase, _) = generate_recovery_phrase().unwrap();
        sess.unlock(&recover_from_phrase(&phrase).unwrap()).unwrap();
        let (vault, snap) = sess.load_online().unwrap();
        let dir = std::env::temp_dir().join(format!("bbpass-import-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        snap.save(&dir).unwrap();
        (
            Arc::new(Mutex::new(sess)),
            vault.vault_id,
            dir,
        )
    }

    #[test]
    fn the_same_item_gets_the_same_id_on_a_second_import() {
        let v = Uuid::new_v4();
        assert_eq!(
            import_id(&v, &item("Mail", 1)),
            import_id(&v, &item("Mail", 99))
        );
        assert_ne!(
            import_id(&v, &item("Mail", 1)),
            import_id(&v, &item("Bank", 1))
        );
        assert_ne!(
            import_id(&v, &item("Mail", 1)),
            import_id(&Uuid::new_v4(), &item("Mail", 1))
        );
    }

    /// A login read twice from the same file is one item: the fields get other ids at each reading.
    #[test]
    fn a_login_read_twice_from_a_file_is_the_same_item() {
        let csv = b"folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n,,login,Mail,,,0,https://mail.example,mara,one-two-three,\n,,login,Bank,,,0,https://bank.example,mara,four-five-six,\n";
        let read = |at| {
            beebeeb_pass_import::import(beebeeb_pass_import::Format::BitwardenCsv, csv, at, None)
                .unwrap()
                .items
        };
        let v = Uuid::new_v4();
        let ids = |at| {
            read(at)
                .iter()
                .map(|i| import_id(&v, i))
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(1).len(), 2);
        assert_eq!(ids(1), ids(99));
        assert_ne!(ids(1)[0], ids(1)[1]);
    }

    /// The ids of sections and of the fields in them are made up at each reading too.
    #[test]
    fn an_item_with_a_section_read_twice_is_the_same_item() {
        use beebeeb_pass::model::{Field, FieldKind, Section};
        let read = || {
            let mut i = item("Router", 1);
            i.sections.push(Section {
                id: Uuid::new_v4().to_string(),
                name: "Admin".into(),
                fields: vec![Field::new("PIN", FieldKind::Pin, "4711")],
            });
            i
        };
        let v = Uuid::new_v4();
        assert_eq!(import_id(&v, &read()), import_id(&v, &read()));
        assert_ne!(import_id(&v, &read()), import_id(&v, &item("Router", 1)));
    }

    /// The same file twice: what the item got in Pass in between is not written over.
    #[test]
    fn a_second_import_leaves_the_item_as_it_is_now() {
        let dir = std::env::temp_dir().join(format!("bbpass-import-{}", Uuid::new_v4()));
        let s: Shared = std::sync::Arc::new(std::sync::Mutex::new(crate::session::Session::new(
            crate::net::Net::live("http://127.0.0.1:9"),
        )));
        let pw = Zeroizing::new("correct horse battery staple 42".to_string());
        let v = local::create(&s, &dir, pw, false, 1_000)
            .unwrap()
            .vault
            .vault_id;
        let file = || vec![item("Mail", 1), item("Bank", 1)];
        assert_eq!(import(&s, &dir, v, file(), vec![]).added, 2);

        let id = import_id(&v, &item("Mail", 1));
        let mut mine = lock(&s).full_item(&v, &id).unwrap().unwrap();
        mine.notes = "changed in Pass".into();
        lock(&s).put(&v, id, mine.clone()).unwrap();
        let again = import(&s, &dir, v, file(), vec![]);
        assert_eq!((again.added, again.here, again.failed), (0, 2, 0));
        let now = lock(&s).full_item(&v, &id).unwrap().unwrap();
        assert_eq!(now.notes, "changed in Pass");

        // From Trash it comes back, with what it had.
        mine.trashed = Some(5);
        lock(&s).put(&v, id, mine).unwrap();
        let again = import(&s, &dir, v, file(), vec![]);
        assert_eq!((again.added, again.here), (1, 1));
        let back = lock(&s).full_item(&v, &id).unwrap().unwrap();
        assert!(back.trashed.is_none());
        assert_eq!(back.notes, "changed in Pass");
        assert_eq!(lock(&s).full_items(&v).unwrap().len(), 2);

        // In the trash of the file itself: it goes to Trash, and stays there the second time.
        let gone = || {
            let mut i = item("Old", 1);
            i.trashed = Some(7);
            vec![i]
        };
        import(&s, &dir, v, gone(), vec![]);
        import(&s, &dir, v, gone(), vec![]);
        let old = import_id(&v, &gone()[0]);
        assert!(
            lock(&s)
                .full_item(&v, &old)
                .unwrap()
                .unwrap()
                .trashed
                .is_some()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Items made in Pass have ids of their own; the export of a vault still finds them when it comes back in.
    #[test]
    fn an_own_export_put_back_doubles_nothing() {
        let dir = std::env::temp_dir().join(format!("bbpass-import-{}", Uuid::new_v4()));
        let s: Shared = std::sync::Arc::new(std::sync::Mutex::new(crate::session::Session::new(
            crate::net::Net::live("http://127.0.0.1:9"),
        )));
        let pw = Zeroizing::new("correct horse battery staple 42".to_string());
        let v = local::create(&s, &dir, pw, false, 1_000)
            .unwrap()
            .vault
            .vault_id;
        for title in ["Mail", "Mail", "Bank"] {
            lock(&s).put(&v, Uuid::new_v4(), item(title, 1)).unwrap();
        }
        // An export adds the name of the vault as a tag.
        let name = lock(&s).vaults()[0].1.clone();
        let file = ["Mail", "Mail", "Bank"]
            .map(|title| {
                let mut i = item(title, 9);
                i.tags.push(name.clone());
                i
            })
            .to_vec();
        let r = import(&s, &dir, v, file, vec![]);
        assert_eq!((r.added, r.here), (0, 3));
        assert_eq!(lock(&s).full_items(&v).unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An export holds what lies in Trash too. It doubles nothing there, and brings nothing out of Trash that the vault
    /// still has.
    #[test]
    fn an_own_export_put_back_leaves_trash_as_it_is() {
        let dir = std::env::temp_dir().join(format!("bbpass-import-{}", Uuid::new_v4()));
        let s: Shared = std::sync::Arc::new(std::sync::Mutex::new(crate::session::Session::new(
            crate::net::Net::live("http://127.0.0.1:9"),
        )));
        let pw = Zeroizing::new("correct horse battery staple 42".to_string());
        let v = local::create(&s, &dir, pw, false, 1_000)
            .unwrap()
            .vault
            .vault_id;
        let gone = |title: &str, at: i64| {
            let mut i = item(title, at);
            i.trashed = Some(at);
            i
        };
        // "Old" is in Trash; of "Mail" the copy that an earlier import made is in Trash, and the one made in Pass is not.
        let copy = import_id(&v, &item("Mail", 1));
        lock(&s).put(&v, Uuid::new_v4(), gone("Old", 1)).unwrap();
        lock(&s).put(&v, copy, gone("Mail", 1)).unwrap();
        lock(&s).put(&v, Uuid::new_v4(), item("Mail", 1)).unwrap();
        let file = vec![gone("Old", 9), item("Mail", 9)];
        let r = import(&s, &dir, v, file, vec![]);
        assert_eq!((r.added, r.here), (0, 2));
        let now = lock(&s).full_items(&v).unwrap();
        assert_eq!(now.len(), 3);
        assert_eq!(now.iter().filter(|(_, i)| i.trashed.is_some()).count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two items that say the same with another file each: each keeps its own file.
    #[test]
    fn two_items_that_say_the_same_keep_their_own_files() {
        let dir = std::env::temp_dir().join(format!("bbpass-import-{}", Uuid::new_v4()));
        let s: Shared = std::sync::Arc::new(std::sync::Mutex::new(crate::session::Session::new(
            crate::net::Net::live("http://127.0.0.1:9"),
        )));
        let pw = Zeroizing::new("correct horse battery staple 42".to_string());
        let v = local::create(&s, &dir, pw, false, 1_000)
            .unwrap()
            .vault
            .vault_id;
        let both = [("a.pdf", "one"), ("b.pdf", "three")];
        for (name, body) in both {
            let id = Uuid::new_v4();
            lock(&s).put(&v, id, item("Papers", 1)).unwrap();
            let path = dir.join(name);
            std::fs::write(&path, body).unwrap();
            upload(&s, &dir, v, id, &path, &mut |_, _| {}).unwrap();
        }
        let file = |(name, body): (&str, &str)| {
            vec![ImportFile {
                bytes: Zeroizing::new(body.as_bytes().to_vec()),
                name: name.into(),
                mime: String::new(),
            }]
        };
        // Whatever the order of the file is.
        for order in [[0usize, 1], [1, 0]] {
            let items = vec![item("Papers", 9), item("Papers", 9)];
            let r = import(&s, &dir, v, items, order.map(|n| file(both[n])).to_vec());
            assert_eq!((r.added, r.here, r.files_added), (0, 2, 0));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Our own export brings the files along, and the same file again adds none a second time.
    #[test]
    fn the_same_export_twice_leaves_one_copy_of_each_file() {
        let dir = std::env::temp_dir().join(format!("bbpass-import-{}", Uuid::new_v4()));
        let s: Shared = std::sync::Arc::new(std::sync::Mutex::new(crate::session::Session::new(
            crate::net::Net::live("http://127.0.0.1:9"),
        )));
        let pw = Zeroizing::new("correct horse battery staple 42".to_string());
        let v = local::create(&s, &dir, pw, false, 1_000)
            .unwrap()
            .vault
            .vault_id;
        let first = Uuid::new_v4();
        lock(&s).put(&v, first, item("Papers", 1)).unwrap();
        for (name, body) in [("a.pdf", "one"), ("b.txt", "three")] {
            let path = dir.join(name);
            std::fs::write(&path, body).unwrap();
            upload(&s, &dir, v, first, &path, &mut |_, _| {}).unwrap();
        }
        let secret = "a long file password 77?";
        let out = dir.join("out.beebeeb");
        let kind = crate::app::ExportKind::Encrypted;
        let done = export(&s, &dir, v, kind, secret, &out, None, None);
        assert!(out.is_file(), "{}", done.note);

        let read = || {
            let path = out.to_string_lossy();
            crate::importer::read_and_parse(
                beebeeb_pass_import::Format::Beebeeb,
                &path,
                Some(secret),
            )
            .unwrap()
        };
        let file = read();
        assert!(
            file.preview.skipped.is_empty(),
            "every file comes along, so no line says that one stays out"
        );
        let id = first;
        let r = import(&s, &dir, v, file.items, file.item_files);
        assert_eq!((r.added, r.here, r.files_failed), (0, 1, 0));
        let has = |n: usize| {
            let i = lock(&s).full_item(&v, &id).unwrap().unwrap();
            let mut names: Vec<_> = i.attachments.iter().map(|a| a.name.clone()).collect();
            names.sort();
            assert_eq!(names, ["a.pdf", "b.txt"], "after import {n}");
            i.attachments
        };
        let file = read();
        let r = import(&s, &dir, v, file.items, file.item_files);
        assert_eq!((r.added, r.here, r.files_failed), (0, 1, 0));
        let atts = has(2);
        // One file taken out since: only that one goes up again.
        delete_attachment(&s, &dir, v, id, &atts[0].id).unwrap();
        let file = read();
        import(&s, &dir, v, file.items, file.item_files);
        for a in has(3) {
            let path = download(&s, v, id, &a.id, &a.name, &dir).unwrap();
            let want = if a.name == "a.pdf" { "one" } else { "three" };
            assert_eq!(std::fs::read(path).unwrap(), want.as_bytes());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The vault file could not be written: nothing came in, and the same file again really saves it.
    #[cfg(unix)]
    #[test]
    fn an_import_after_a_failed_write_saves_every_item() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("bbpass-import-{}", Uuid::new_v4()));
        let s: Shared = std::sync::Arc::new(std::sync::Mutex::new(crate::session::Session::new(
            crate::net::Net::live("http://127.0.0.1:9"),
        )));
        let pw = Zeroizing::new("correct horse battery staple 42".to_string());
        let v = local::create(&s, &dir, pw, false, 1_000)
            .unwrap()
            .vault
            .vault_id;
        let may_write = |yes: bool| {
            let mode = if yes { 0o700 } else { 0o500 };
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        let file = || vec![item("Mail", 1), item("Bank", 1)];
        may_write(false);
        let first = import(&s, &dir, v, file(), vec![]);
        may_write(true);
        if first.failed == 0 {
            return; // run as root: the folder can't be closed
        }
        assert_eq!((first.added, first.failed), (0, 2));
        assert_eq!(lock(&s).full_items(&v).unwrap().len(), 0);
        assert_eq!(import(&s, &dir, v, file(), vec![]).added, 2);
        let on_disk = lock(&s)
            .with_parts(|_, c| block_on(c.fetch_live(&v, 0)))
            .unwrap();
        assert_eq!(on_disk.1.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 1,500 items go up in parts of at most 200: 8 bulk requests instead of 1,500 single writes.
    #[test]
    fn an_import_goes_in_parts() {
        let server = BulkServer::default();
        let (s, vault, dir) = account(server.clone());
        let items: Vec<Item> = (0..1_500).map(|n| item(&format!("Item {n}"), 1)).collect();
        let r = import(&s, &dir, vault, items, vec![]);
        assert_eq!((r.added, r.here, r.failed), (1_500, 0, 0));
        assert_eq!(server.bulk_calls.load(Ordering::SeqCst), 8);
        assert_eq!(server.entries_sent.load(Ordering::SeqCst), 1_500);
        assert_eq!(server.single_puts.load(Ordering::SeqCst), 0);
        assert_eq!(server.inner.item_rows(), 1_500);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A server without the bulk route takes the rest one by one, as before.
    #[test]
    fn without_the_bulk_route_it_goes_one_by_one() {
        let server = BulkServer::default();
        server.no_bulk.store(true, Ordering::SeqCst);
        let (s, vault, dir) = account(server.clone());
        let items: Vec<Item> = (0..5).map(|n| item(&format!("Item {n}"), 1)).collect();
        let r = import(&s, &dir, vault, items, vec![]);
        assert_eq!((r.added, r.failed), (5, 0));
        assert_eq!(server.bulk_calls.load(Ordering::SeqCst), 0);
        assert_eq!(server.single_puts.load(Ordering::SeqCst), 5);
        assert_eq!(server.inner.item_rows(), 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The server refuses one entry of a part for a revision conflict: that one is saved on its own.
    #[test]
    fn a_conflict_saves_that_one_item() {
        let server = BulkServer::default();
        server.conflict_once.store(true, Ordering::SeqCst);
        let (s, vault, dir) = account(server.clone());
        let items: Vec<Item> = (0..3).map(|n| item(&format!("Item {n}"), 1)).collect();
        let r = import(&s, &dir, vault, items, vec![]);
        assert_eq!((r.added, r.failed), (3, 0));
        assert_eq!(server.conflicts.load(Ordering::SeqCst), 1);
        assert_eq!(server.inner.item_rows(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same item twice in the file is counted twice and sent once.
    #[test]
    fn the_same_item_twice_is_sent_once() {
        let server = BulkServer::default();
        let (s, vault, dir) = account(server.clone());
        let items = vec![item("Mail", 1), item("Mail", 1)];
        let r = import(&s, &dir, vault, items, vec![]);
        assert_eq!((r.added, r.here, r.failed), (2, 0, 0));
        assert_eq!(server.entries_sent.load(Ordering::SeqCst), 1);
        assert_eq!(server.inner.item_rows(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Pass locks after the first part: the import stops and the rest counts as not added.
    #[test]
    fn a_lock_stops_the_import_and_counts_the_rest() {
        let server = BulkServer::default();
        let (s, vault, dir) = account(server.clone());
        let items: Vec<Item> = (0..450).map(|n| item(&format!("Item {n}"), 1)).collect();
        let x = s.clone();
        let once = AtomicBool::new(true);
        let p = move |done: usize, total: usize, waiting: bool| {
            if done == 200 && total == 450 && !waiting && once.swap(false, Ordering::SeqCst) {
                x.lock().unwrap().lock();
            }
        };
        let r = import_counted(&s, &dir, vault, items, vec![], &|_| {}, &p);
        assert_eq!(r.added, 200);
        assert_eq!(r.failed, 250);
        assert!(r.vault.is_err() || r.vault.as_ref().is_ok_and(|v| v.items.is_empty()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
