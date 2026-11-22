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
    let _ = snap.save(dir);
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
}
