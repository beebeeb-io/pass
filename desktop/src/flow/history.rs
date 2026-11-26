//! The history jobs: open an item's past versions, restore one.

#[allow(unused_imports)]
use super::*;

use beebeeb_pass::history::{self, Revision};

use crate::flow::why;
use crate::net::block_on;

/// The item's past versions, newest first.
pub fn load_history(s: &Shared, vault: Uuid, item: Uuid) -> Result<Vec<Revision>, String> {
    let mut guard = lock(s);
    block_on(history::item_history(&mut guard.sync, &vault, &item)).map_err(|e| why(&e))
}

/// Save an old version as a new one, then show the vault as the server now has it.
pub fn restore(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    item: Uuid,
    revision: u64,
) -> Result<OpenVault, String> {
    let mut guard = lock(s);
    let sess = &mut *guard;
    block_on(history::restore_revision(
        &mut sess.sync,
        &vault,
        &item,
        revision,
    ))
    .map_err(|e| why(&e))?;
    let (vault, snap) = sess.current(true).map_err(|e| why(&e))?;
    if !snap.is_empty() {
        let _ = snap.save(dir);
    }
    Ok(vault)
}

/// What differs between a past version and the live item, as short phrases: "Title", "Password", "Notes".
pub fn changed_parts(old: &Item, live: &Item) -> Vec<String> {
    let mut out = Vec::new();
    if old.title != live.title {
        out.push("Title".to_string());
    }
    for f in &old.fields {
        match live.fields.iter().find(|g| g.id == f.id) {
            None => out.push(format!("{} (removed)", f.name)),
            Some(g) if g.value != f.value || g.name != f.name => out.push(f.name.clone()),
            Some(_) => {}
        }
    }
    for g in &live.fields {
        if !old.fields.iter().any(|f| f.id == g.id) {
            out.push(format!("{} (added)", g.name));
        }
    }
    if old.notes != live.notes {
        out.push("Notes".to_string());
    }
    if old.urls != live.urls {
        out.push("Websites".to_string());
    }
    if old.totp != live.totp {
        out.push("One-time password".to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use beebeeb_pass::model::{Field, FieldKind, ItemType};

    fn field(id: &str, name: &str, v: &str) -> Field {
        Field {
            id: id.into(),
            name: name.into(),
            kind: FieldKind::Text,
            value: v.into(),
            requestable: false,
        }
    }

    #[test]
    fn names_what_changed() {
        let mut old = Item::new(ItemType::Login, "GitHub", 1);
        old.fields = vec![field("a", "Username", "x"), field("b", "Password", "old")];
        let mut live = old.clone();
        assert!(changed_parts(&old, &live).is_empty());
        live.fields[1].value = "new".into();
        live.notes = "hi".into();
        live.fields.push(field("c", "PIN", "1"));
        assert_eq!(
            changed_parts(&old, &live),
            vec!["Password", "PIN (added)", "Notes"]
        );
        live.fields.remove(0);
        assert!(changed_parts(&old, &live).contains(&"Username (removed)".to_string()));
    }

    #[test]
    fn local_history_lists_and_restores() {
        use crate::session::Session;
        use beebeeb_pass::local::LocalRoot;
        use beebeeb_pass::store::LocalTransport;
        let dir = std::env::temp_dir().join(format!("bbpass-hist-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let server = crate::net::fake::Server::default();
        let backend = || crate::local::FsBackend::new(&dir);
        let (root, file) = LocalRoot::create("correct horse battery staple 91!", 0).unwrap();
        block_on(file.save(&backend())).unwrap();
        let store = block_on(LocalTransport::open(backend())).unwrap();
        let mut sess = Session::new(crate::net::Net::new(server.clone()));
        let vault = sess.open_local(root, store).unwrap().vault_id;
        let shared: Shared = Arc::new(Mutex::new(sess));
        let id = Uuid::new_v4();
        for t in ["first", "second", "third"] {
            lock(&shared)
                .put(&vault, id, Item::new(ItemType::Note, t, 1))
                .unwrap();
        }
        let revs = load_history(&shared, vault, id).unwrap();
        assert_eq!(revs.len(), 2, "two past versions");
        let first = revs.iter().find(|r| r.item.title == "first").unwrap();
        let v = restore(&shared, &dir, vault, id, first.revision).unwrap();
        assert_eq!(
            v.items.iter().find(|(i, _)| *i == id).unwrap().1.title,
            "first"
        );
        assert_eq!(server.calls(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
