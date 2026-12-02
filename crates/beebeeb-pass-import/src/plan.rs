//! Re-importing into a vault that already holds items: which imported item updates which existing one.
//!
//! Pure functions, no I/O. Matching, in order: the stored `import_source_id` (the source app's own item id,
//! namespaced by exporter), else a fingerprint of (type, normalised title, normalised username, first url
//! host + path). Each existing item is used at most once per import, so a vault holding two items with the
//! same fingerprint pairs them with two imported ones, in order. Trashed items never match: a re-import
//! after a clean-up brings the items back as new ones.

use std::collections::{HashMap, HashSet};

use beebeeb_pass::model::Item;
use serde_json::Value;
use uuid::Uuid;

use crate::{Import, SOURCE_ID, SOURCE_TAGS};

/// What to do with one imported item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Add(Item),
    Update {
        id: Uuid,
        item: Item,
    },
    /// Matched and identical in content: nothing is written.
    Unchanged(Uuid),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub actions: Vec<Action>,
    pub updated: usize,
    pub added: usize,
    pub unchanged: usize,
    /// Existing items that matched an imported item but were not the one updated (left as they are).
    pub duplicates_found: usize,
    /// Imported items dropped because an identical one is earlier in the same import.
    pub identical_in_file: usize,
}

fn norm(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// `host/path` of a url without scheme, `www.`, query, fragment or trailing slash; lowercased.
fn host_path(url: &str) -> String {
    let u = url.trim();
    let u = u.split_once("://").map_or(u, |(_, r)| r);
    let u = u.split(['?', '#']).next().unwrap_or("");
    let u = u.trim_end_matches('/').to_lowercase();
    u.strip_prefix("www.").map(str::to_string).unwrap_or(u)
}

/// The stable key of an item for matching when no source id is stored.
pub fn fingerprint(it: &Item) -> String {
    let user = it
        .fields
        .iter()
        .find(|f| {
            let n = f.name.to_lowercase();
            (n == "username" || n == "email") && !f.value.trim().is_empty()
        })
        .map(|f| norm(&f.value))
        .unwrap_or_default();
    let url = it.urls.first().map(|u| host_path(u)).unwrap_or_default();
    format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}",
        it.item_type.name(),
        norm(&it.title),
        user,
        url
    )
}

/// The import source id stored on an item, if any.
pub fn source_id(it: &Item) -> Option<&str> {
    it.extra
        .get(SOURCE_ID)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// Was this item written by an import (a source id or the marker is present)?
pub fn is_imported(it: &Item) -> bool {
    it.extra.contains_key(SOURCE_ID) || it.extra.contains_key(crate::IMPORTED_FROM)
}

/// Content as a comparable string: no timestamps, no random ids, no import bookkeeping.
fn content_key(it: &Item) -> String {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("id");
                m.remove("created");
                m.remove("updated");
                for k in m.values_mut() {
                    strip(k);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(it).unwrap_or(Value::Null);
    strip(&mut v);
    v.to_string()
}

/// The existing item as an import with `new` replaces it: the new content, the old identity.
fn merged(old: &Item, new: &Item, now_ms: i64) -> Item {
    let mut m = new.clone();
    m.created = old.created;
    m.updated = now_ms;
    // Tags the earlier import applied are replaced; tags added since (by the user) stay. An item with no
    // record of its import tags counts all its tags as imported.
    let was: HashSet<String> = match old.extra.get(SOURCE_TAGS).and_then(Value::as_array) {
        Some(a) => a
            .iter()
            .filter_map(|t| t.as_str().map(str::to_string))
            .collect(),
        None => old.tags.iter().cloned().collect(),
    };
    for t in &old.tags {
        if !was.contains(t) && !m.tags.contains(t) {
            m.tags.push(t.clone());
        }
    }
    m.favorite = new.favorite || old.favorite;
    m.pinned = old.pinned;
    m.archived = old.archived;
    m.trashed = None;
    m.attachments = old.attachments.clone();
    if new.passkeys.is_empty() {
        m.passkeys = old.passkeys.clone();
    }
    if m.expires.is_none() {
        m.expires = old.expires.clone();
    }
    // Same field in the same place keeps its id, so a later merge with another device stays clean.
    for (i, f) in m.fields.iter_mut().enumerate() {
        if let Some(o) = old.fields.get(i).filter(|o| o.name == f.name) {
            f.id = o.id.clone();
        }
    }
    // Other keys of the old item survive; the import's own keys win.
    let mut extra = old.extra.clone();
    for (k, v) in &new.extra {
        extra.insert(k.clone(), v.clone());
    }
    m.extra = extra;
    m
}

/// Plans `import` against the vault's `existing` live items. With `update` false every item is added.
pub fn plan(existing: &[(Uuid, Item)], import: &Import, update: bool, now_ms: i64) -> Plan {
    let mut p = Plan::default();
    if !update {
        for it in &import.items {
            p.actions.push(Action::Add(it.clone()));
        }
        p.added = p.actions.len();
        return p;
    }
    let live: Vec<&(Uuid, Item)> = existing
        .iter()
        .filter(|(_, i)| i.trashed.is_none())
        .collect();
    let mut by_source: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut by_fp: HashMap<String, Vec<usize>> = HashMap::new();
    for (n, (_, it)) in live.iter().enumerate() {
        if let Some(s) = source_id(it) {
            by_source.entry(s).or_default().push(n);
        }
        by_fp.entry(fingerprint(it)).or_default().push(n);
    }
    let old_keys: Vec<String> = live.iter().map(|(_, i)| content_key(i)).collect();
    let mut taken = vec![false; live.len()];
    let mut matched_any: HashSet<usize> = HashSet::new();
    let mut seen_incoming: HashSet<String> = HashSet::new();

    for it in &import.items {
        // Two identical items in one import are one item.
        if !seen_incoming.insert(content_key(it)) {
            p.identical_in_file += 1;
            continue;
        }
        let bucket: &[usize] = source_id(it)
            .and_then(|s| by_source.get(s))
            .filter(|b| !b.is_empty())
            .or_else(|| by_fp.get(&fingerprint(it)))
            .map_or(&[], Vec::as_slice);
        matched_any.extend(bucket.iter().copied());
        let free = || bucket.iter().copied().filter(|n| !taken[*n]);
        // The candidate whose content already equals the import wins, else the first free one.
        let pick = free()
            .find(|n| content_key(&merged(&live[*n].1, it, live[*n].1.updated)) == old_keys[*n])
            .or_else(|| free().next());
        let Some(n) = pick else {
            p.actions.push(Action::Add(it.clone()));
            p.added += 1;
            continue;
        };
        taken[n] = true;
        let (id, old) = (live[n].0, &live[n].1);
        let mut next = merged(old, it, old.updated);
        if content_key(&next) == old_keys[n] {
            p.actions.push(Action::Unchanged(id));
            p.unchanged += 1;
        } else {
            next.updated = now_ms;
            p.actions.push(Action::Update { id, item: next });
            p.updated += 1;
        }
    }
    p.duplicates_found = matched_any.iter().filter(|n| !taken[**n]).count();
    p
}

/// Items an import wrote, for the clean-up: those carrying the import marker, and (as a best guess for
/// builds that left no marker) unedited items sharing one creation instant with at least `min_batch - 1`
/// others, which is what one import commit produced. Trashed items are ignored.
pub fn cleanup_candidates(items: &[(Uuid, Item)], min_batch: usize) -> (Vec<Uuid>, Vec<Uuid>) {
    let live: Vec<&(Uuid, Item)> = items.iter().filter(|(_, i)| i.trashed.is_none()).collect();
    let marked: Vec<Uuid> = live
        .iter()
        .filter(|(_, i)| is_imported(i))
        .map(|(id, _)| *id)
        .collect();
    let mut by_created: HashMap<i64, usize> = HashMap::new();
    for (_, i) in live.iter().filter(|(_, i)| !is_imported(i)) {
        *by_created.entry(i.created).or_default() += 1;
    }
    let legacy = live
        .iter()
        .filter(|(_, i)| {
            !is_imported(i)
                && i.updated == i.created
                && by_created.get(&i.created).copied().unwrap_or(0) >= min_batch
        })
        .map(|(id, _)| *id)
        .collect();
    (marked, legacy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{import, Format};
    use beebeeb_pass::model::{Field, FieldKind, ItemType};
    use serde_json::json;

    fn login(i: usize) -> Value {
        json!({"id": format!("L{i}"), "creationAt": 1_600_000_000, "modifiedAt": 1_650_000_000,
            "title": format!("Site {i}"),
            "scope": {"urls": [format!("https://site{i}.example.org/login")]},
            "credentials": [{"type": "basic-auth",
                "username": {"fieldType": "string", "value": format!("user{i}@example.org")},
                "password": {"fieldType": "concealed-string", "value": format!("pw-{i}")}}]})
    }

    fn doc(items: Vec<Value>) -> Import {
        let bytes = serde_json::to_vec(&json!({"version": {"major": 1, "minor": 0},
            "exporterDisplayName": "Test App",
            "accounts": [{"id": "A", "username": "u", "email": "u@example.org", "collections": [], "items": items}]}))
        .unwrap();
        import(Format::Cxf, &bytes, 1_000, None).unwrap()
    }

    /// The vault after applying a plan (what the session writes).
    fn apply(vault: &mut Vec<(Uuid, Item)>, p: &Plan) {
        for a in &p.actions {
            match a {
                Action::Add(i) => vault.push((Uuid::new_v4(), i.clone())),
                Action::Update { id, item } => {
                    vault.iter_mut().find(|(v, _)| v == id).unwrap().1 = item.clone()
                }
                Action::Unchanged(_) => {}
            }
        }
    }

    fn counts(p: &Plan) -> (usize, usize, usize) {
        (p.updated, p.added, p.unchanged)
    }

    #[test]
    fn hundred_items_reimported_with_changes_update_all_and_add_none() {
        let first = doc((0..100).map(login).collect());
        let mut vault = Vec::new();
        let p = plan(&vault, &first, true, 2_000);
        assert_eq!(counts(&p), (0, 100, 0));
        apply(&mut vault, &p);
        let ids: Vec<Uuid> = vault.iter().map(|(i, _)| *i).collect();

        let again = doc((0..100).map(login).collect());
        let p = plan(&vault, &again, true, 3_000);
        assert_eq!(counts(&p), (0, 0, 100), "same file twice changes nothing");

        let changed = doc((0..100)
            .map(|i| {
                let mut l = login(i);
                l["credentials"][0]["password"]["value"] = json!(format!("new-{i}"));
                l
            })
            .collect());
        let p = plan(&vault, &changed, true, 3_000);
        assert_eq!(counts(&p), (100, 0, 0));
        apply(&mut vault, &p);
        assert_eq!(vault.len(), 100);
        assert_eq!(vault.iter().map(|(i, _)| *i).collect::<Vec<_>>(), ids);
        assert!(vault.iter().all(|(_, i)| i.updated == 3_000));
        assert!(vault[5].1.fields.iter().any(|f| f.value == "new-5"));
    }

    #[test]
    fn partial_overlap_updates_adds_and_leaves_the_rest() {
        let mut vault = Vec::new();
        let p = plan(&vault, &doc((0..10).map(login).collect()), true, 2_000);
        apply(&mut vault, &p);
        let next = doc((5..15)
            .map(|i| {
                let mut l = login(i);
                if i < 8 {
                    l["title"] = json!(format!("Site {i} renamed"));
                }
                l
            })
            .collect());
        let p = plan(&vault, &next, true, 3_000);
        assert_eq!(counts(&p), (3, 5, 2));
        apply(&mut vault, &p);
        assert_eq!(vault.len(), 15, "items 0..5 are not in the file and stay");
    }

    #[test]
    fn fingerprint_matches_when_the_source_id_is_missing() {
        let mut vault = Vec::new();
        let p = plan(&vault, &doc((0..20).map(login).collect()), true, 2_000);
        apply(&mut vault, &p);
        // What an older build wrote: no source id, no marker, tags as imported.
        for (_, i) in vault.iter_mut() {
            i.extra.clear();
        }
        let mut again = doc((0..20).map(login).collect());
        for i in again.items.iter_mut() {
            i.extra.remove(SOURCE_ID);
        }
        let p = plan(&vault, &again, true, 3_000);
        assert_eq!(p.added, 0);
        assert_eq!(p.updated + p.unchanged, 20);
        // Title case, spacing, scheme, www and the trailing slash do not break the match.
        let mut a = vault[0].1.clone();
        a.title = "  SITE   0 ".into();
        a.urls = vec!["http://WWW.site0.example.org/login/".into()];
        assert_eq!(fingerprint(&a), fingerprint(&vault[0].1));
    }

    #[test]
    fn same_fingerprint_twice_in_one_import_keeps_both_unless_identical() {
        let mut a = login(1);
        let mut b = login(2);
        b["title"] = a["title"].clone();
        b["scope"] = a["scope"].clone();
        b["credentials"][0]["username"] = a["credentials"][0]["username"].clone();
        a["id"] = json!("X1");
        b["id"] = json!("X2");
        let mut c = b.clone();
        c["id"] = json!("X2");
        let imp = doc(vec![a, b, c]);
        let mut vault = Vec::new();
        let p = plan(&vault, &imp, true, 2_000);
        assert_eq!((p.added, p.identical_in_file), (2, 1));
        apply(&mut vault, &p);
        let p = plan(&vault, &imp, true, 3_000);
        assert_eq!(counts(&p), (0, 0, 2), "each pairs with its own twin");
    }

    #[test]
    fn several_existing_matches_update_the_first_and_report_the_rest() {
        let mut vault = Vec::new();
        let p = plan(&vault, &doc(vec![login(1)]), false, 2_000);
        apply(&mut vault, &p);
        apply(&mut vault, &p);
        apply(&mut vault, &p);
        assert_eq!(vault.len(), 3);
        let mut changed = login(1);
        changed["credentials"][0]["password"]["value"] = json!("other");
        let p = plan(&vault, &doc(vec![changed]), true, 3_000);
        assert_eq!((p.updated, p.added, p.duplicates_found), (1, 0, 2));
    }

    #[test]
    fn add_everything_adds_everything_and_trashed_items_do_not_match() {
        let imp = doc((0..5).map(login).collect());
        let mut vault = Vec::new();
        let p = plan(&vault, &imp, false, 2_000);
        apply(&mut vault, &p);
        let p = plan(&vault, &imp, false, 3_000);
        assert_eq!(counts(&p), (0, 5, 0));
        for (_, i) in vault.iter_mut() {
            i.trashed = Some(5);
        }
        let p = plan(&vault, &imp, true, 3_000);
        assert_eq!(counts(&p), (0, 5, 0));
    }

    #[test]
    fn update_keeps_created_pinned_attachments_and_user_tags_only() {
        let mut l = login(1);
        l["tags"] = json!(["from-file"]);
        let mut vault = Vec::new();
        let p = plan(&vault, &doc(vec![l.clone()]), true, 2_000);
        apply(&mut vault, &p);
        {
            let i = &mut vault[0].1;
            i.tags.push("mine".into());
            i.pinned = true;
            i.created = 77;
        }
        let mut next = l;
        next["tags"] = json!(["from-file-2"]);
        next["credentials"][0]["password"]["value"] = json!("changed");
        let p = plan(&vault, &doc(vec![next]), true, 3_000);
        apply(&mut vault, &p);
        let i = &vault[0].1;
        assert_eq!((i.created, i.updated, i.pinned), (77, 3_000, true));
        assert!(i.tags.contains(&"mine".to_string()));
        assert!(i.tags.contains(&"from-file-2".to_string()));
        assert!(!i.tags.contains(&"from-file".to_string()));
    }

    #[test]
    fn cleanup_finds_marked_items_and_unedited_batches() {
        let mut items = Vec::new();
        let mut marked = Item::new(ItemType::Login, "m", 5);
        marked.extra.insert(SOURCE_ID.into(), json!("cxf:x:1"));
        items.push((Uuid::new_v4(), marked));
        for n in 0..30 {
            items.push((
                Uuid::new_v4(),
                Item::new(ItemType::Login, format!("old{n}"), 100),
            ));
        }
        let mut edited = Item::new(ItemType::Login, "e", 100);
        edited.updated = 101;
        items.push((Uuid::new_v4(), edited));
        let mut mine = Item::new(ItemType::Login, "mine", 9_999);
        mine.fields
            .push(Field::new("Username", FieldKind::Text, "me"));
        items.push((Uuid::new_v4(), mine));
        let (m, l) = cleanup_candidates(&items, 10);
        assert_eq!((m.len(), l.len()), (1, 30));
    }
}
