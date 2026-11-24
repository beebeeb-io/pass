//! The import jobs.

#[allow(unused_imports)]
use super::*;
use crate::net::block_on;

/// How an import ended.
pub struct Imported {
    pub added: usize,
    /// Items that did not reach the server (rate limit that outlasted the retries, offline, rejected).
    pub failed: usize,
    pub vault: Result<OpenVault, Fail>,
}

/// An id that is the same for the same item in the same vault, so importing a file again (or retrying after a
/// lost answer) rewrites the item it made before instead of adding a copy. Timestamps are left out of it.
fn import_id(vault: &Uuid, item: &Item) -> Uuid {
    let mut plain = item.clone();
    plain.created = 0;
    plain.updated = 0;
    let mut data = vault.as_bytes().to_vec();
    data.extend(serde_json::to_vec(&plain).unwrap_or_default());
    let digest = beebeeb_core::hash::sha256(&data);
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    b[6] = (b[6] & 0x0f) | 0x50;
    b[8] = (b[8] & 0x3f) | 0x80;
    Uuid::from_bytes(b)
}

fn put_with_backoff(
    sess: &mut Session,
    vault: &Uuid,
    id: Uuid,
    item: &Item,
    wait: &dyn Fn(u64),
) -> Result<(), PassError> {
    let policy = RetryPolicy::DEFAULT;
    let mut attempts = 0;
    loop {
        attempts += 1;
        let e = match sess.put(vault, id, item.clone()) {
            Ok(()) => return Ok(()),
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

/// Save many items. A 429 is retried with core's backoff; nothing is skipped silently: the result counts what
/// went through and what did not. Ids are stable per item, so a second import adds no duplicates.
pub fn import(s: &Shared, dir: &Path, vault: Uuid, items: Vec<Item>) -> Imported {
    import_with(s, dir, vault, items, &|ms| {
        std::thread::sleep(std::time::Duration::from_millis(ms))
    })
}

fn import_with(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    items: Vec<Item>,
    wait: &dyn Fn(u64),
) -> Imported {
    let mut sess = lock(s);
    let (mut added, mut failed) = (0, 0);
    let mut offline = false;
    // A local vault is written once for the whole import, not once per item.
    let batched = sess.with_parts(|_, c| match c.transport().local() {
        Some(l) => l.begin_batch().is_ok(),
        None => false,
    });
    for item in items {
        if offline {
            failed += 1;
            continue;
        }
        match put_with_backoff(&mut sess, &vault, import_id(&vault, &item), &item, wait) {
            Ok(()) => added += 1,
            Err(e) => {
                offline = is_offline(&e);
                failed += 1;
            }
        }
    }
    if batched {
        let flushed = sess.with_parts(|_, c| match c.transport().local() {
            Some(l) => block_on(l.commit_batch()).is_ok(),
            None => true,
        });
        if !flushed {
            // The write rolled back: nothing of this import is on disk.
            failed += added;
            added = 0;
        }
    }
    Imported {
        added,
        failed,
        vault: persist(dir, sess.current(true)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beebeeb_pass::model::ItemType;

    fn item(title: &str, at: i64) -> Item {
        Item::new(ItemType::Note, title, at)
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
}
