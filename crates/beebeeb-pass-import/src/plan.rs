//! Re-importing into a vault that already holds items: which imported item updates which existing one.
//!
//! Pure functions, no I/O. Matching, in order: the stored `import_source_id` (the source app's own item id,
//! namespaced by exporter), else the stored `import_key` (the line of the file the item came from, kept when the
//! person renames it or changes its user name), else a fingerprint of (type, normalised title, normalised username,
//! first url host + path). Each existing item is used at most once per import, so a vault holding two items with the
//! same fingerprint pairs them with two imported ones, in order. A live imported item never matches a trashed
//! one: a re-import after a clean-up brings the items back as new ones. [`Matcher`] matches across vaults.
//!
//! An update adds and replaces, it never removes (see [`merged`]): what the file lacks stays, an item changed in
//! Pass since its import keeps its values, and where a password differs both are kept, one as "Old password".

use std::collections::{HashMap, HashSet};

use beebeeb_pass::duplicates::{OLD_PASSWORD, OLD_TOTP};
use beebeeb_pass::model::{Field, FieldKind, Item};
use beebeeb_pass::totp::Totp;
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{IMPORTED_FROM, IMPORT_KEY, Import, SOURCE_ID, SOURCE_TAGS};

/// `extra` key: the `updated` stamp an update import wrote, so a later import can tell an edit made in Pass.
const IMPORT_STAMP: &str = "import_updated";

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

/// The line of the file the item came from: the mark stored on it, else a hash of its fingerprint. A hash, so an
/// older title does not travel in the item.
fn import_key(it: &Item) -> String {
    it.extra
        .get(IMPORT_KEY)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let hex = format!("{:x}", Sha256::digest(fingerprint(it).as_bytes()));
            hex[..32].to_string()
        })
}

/// The format an import last brought the item in with, if any.
fn imported_from(it: &Item) -> Option<&str> {
    it.extra.get(IMPORTED_FROM).and_then(Value::as_str)
}

/// Was this item written by an import (a source id or the marker is present)?
pub fn is_imported(it: &Item) -> bool {
    it.extra.contains_key(SOURCE_ID) || it.extra.contains_key(IMPORTED_FROM)
}

/// Content as a comparable string: no timestamps, no random ids, no import bookkeeping.
fn content_key(it: &Item) -> String {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("id");
                m.remove("created");
                m.remove("updated");
                m.remove(IMPORT_KEY);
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

/// Did the person write this item, or change it since an import last wrote it? An add stamps created and updated
/// alike; an update leaves [`IMPORT_STAMP`]. In doubt (an older build's update left no stamp) the answer is yes.
fn edited_in_pass(it: &Item) -> bool {
    !is_imported(it)
        || (it.updated != it.created
            && it.extra.get(IMPORT_STAMP).and_then(Value::as_i64) != Some(it.updated))
}

fn is_secret(k: FieldKind) -> bool {
    matches!(
        k,
        FieldKind::Hidden | FieldKind::Pin | FieldKind::Otp | FieldKind::SshPrivate
    )
}

fn blank(s: &str) -> bool {
    s.trim().is_empty()
}

fn same_code(a: &str, b: &str) -> bool {
    match (Totp::parse(a), Totp::parse(b)) {
        (Ok(a), Ok(b)) => {
            (a.secret, a.algorithm, a.digits, a.period)
                == (b.secret, b.algorithm, b.digits, b.period)
        }
        _ => a.trim() == b.trim(),
    }
}

/// `https://` and a trailing slash do not make another website.
fn url_key(u: &str) -> &str {
    let u = u.trim().trim_end_matches('/');
    u.strip_prefix("https://").unwrap_or(u)
}

/// The field a replaced secret of `name` is kept in.
fn old_name(name: &str) -> String {
    if norm(name) == "password" {
        OLD_PASSWORD.into()
    } else {
        format!("Old {}", name.trim())
    }
}

/// Which side wins where the vault and the file hold different values.
#[derive(Clone, Copy)]
struct Wins {
    /// Titles, user names and other plain values: the file's.
    file: bool,
    /// Passwords, PINs, keys and codes: the file's. The other one is kept as an old one either way.
    file_secrets: bool,
    /// Plain values that differ both stay, as two fields of one name.
    both: bool,
}

/// Folds the file's fields into the stored ones. Fields pair by name, equal values first; the stored order, ids
/// and extra fields stay.
fn merge_fields(into: &mut Vec<Field>, from: &[Field], wins: Wins) {
    let mut paired = vec![false; into.len()];
    let mut rest: Vec<&Field> = Vec::new();
    for f in from.iter().filter(|f| !blank(&f.value)) {
        let same = (0..paired.len()).find(|i| {
            !paired[*i] && norm(&into[*i].name) == norm(&f.name) && into[*i].value == f.value
        });
        match same {
            Some(i) => paired[i] = true,
            None => rest.push(f),
        }
    }
    let holds = |fields: &[Field], name: &str, value: &str| {
        fields
            .iter()
            .any(|g| norm(&g.name) == norm(name) && g.value == value)
    };
    for f in rest {
        let Some(i) =
            (0..paired.len()).find(|i| !paired[*i] && norm(&into[*i].name) == norm(&f.name))
        else {
            into.push(f.clone());
            continue;
        };
        paired[i] = true;
        if blank(&into[i].value) {
            into[i].value = f.value.clone();
            continue;
        }
        if !is_secret(into[i].kind) && !is_secret(f.kind) {
            if wins.both && norm(&into[i].value) != norm(&f.value) {
                into.push(f.clone());
            } else if wins.file {
                into[i].value = f.value.clone();
                into[i].kind = f.kind;
            }
            continue;
        }
        if norm(&f.name).starts_with("old ") {
            // Itself a kept old secret: both stay under the one name.
            into.push(f.clone());
            continue;
        }
        let old = old_name(&into[i].name);
        // The vault already replaced the file's value once: the file is the older one.
        if holds(into, &old, &f.value) {
            continue;
        }
        let mut kept = into[i].clone();
        kept.id = Uuid::new_v4().to_string();
        kept.name = old;
        if wins.file_secrets {
            into[i].value = f.value.clone();
        } else {
            kept.value = f.value.clone();
        }
        if !holds(into, &kept.name, &kept.value) {
            into.push(kept);
        }
    }
}

/// The stored item with the import's `new` folded in. Never removes a value the file lacks. Where both hold a
/// different value the file's wins, except on an item changed in Pass since its import: that keeps its own (its
/// password too, unless the file says it was changed later still). A password, code or other secret that differs is
/// never lost: the one that does not win is kept as "Old password", "Old one-time code", "Old <name>".
/// The first time an item of another app meets the stored one, notes and plain fields that differ both stay: the file's
/// notes go under the stored ones, its field beside the stored one.
fn merged(old: &Item, new: &Item, now_ms: i64) -> Item {
    let mine = edited_in_pass(old);
    // Formats without dates stamp created and updated alike: they never claim to be newer.
    let newer = new.updated != new.created && new.updated > old.updated;
    // A backup of Pass is no other app. Every direct move has the same format: there the item's own id tells the apps apart.
    let first_time = imported_from(new).is_some_and(|s| s != "beebeeb")
        && (imported_from(old) != imported_from(new)
            || source_id(new).is_some_and(|s| source_id(old) != Some(s)));
    let wins = Wins {
        file: !mine,
        file_secrets: !mine || newer,
        both: first_time,
    };
    let mut m = old.clone();
    m.updated = now_ms;
    if (wins.file || blank(&m.title)) && !blank(&new.title) {
        m.title = new.title.clone();
    }
    if wins.file {
        m.item_type = new.item_type;
    }

    // Tags the earlier import applied are replaced; every other tag stays.
    let was: HashSet<&str> = old
        .extra
        .get(SOURCE_TAGS)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    m.tags
        .retain(|t| !was.contains(t.as_str()) || new.tags.contains(t));
    for t in &new.tags {
        if !m.tags.contains(t) {
            m.tags.push(t.clone());
        }
    }
    m.favorite |= new.favorite;
    // A trashed item only ever pairs with a trashed one: it stays in the trash since the first time.
    m.trashed = new.trashed.and(old.trashed.or(new.trashed));
    let (first, second) = if wins.file { (new, old) } else { (old, new) };
    m.expires = first.expires.clone().or_else(|| second.expires.clone());

    // Websites: the winner's first, none dropped, written as they were stored.
    let mut urls: Vec<String> = Vec::new();
    for u in first.urls.iter().chain(&second.urls) {
        if !urls.iter().any(|k| url_key(k) == url_key(u)) {
            let stored = old.urls.iter().find(|o| url_key(o) == url_key(u));
            urls.push(stored.unwrap_or(u).clone());
        }
    }
    m.urls = urls;

    // Other line ends or spaces do not make another text.
    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (on, nn) = (flat(&old.notes), flat(&new.notes));
    if !nn.is_empty() && !on.contains(&nn) {
        m.notes = if nn.contains(&on) || (wins.file && !first_time) {
            new.notes.clone()
        } else if newer || first_time {
            format!("{}\n\n{}", old.notes.trim_end(), new.notes.trim())
        } else {
            old.notes.clone()
        };
    }

    merge_fields(&mut m.fields, &new.fields, wins);
    let mut paired = vec![false; m.sections.len()];
    for s in &new.sections {
        match (0..paired.len()).find(|i| !paired[*i] && norm(&m.sections[*i].name) == norm(&s.name))
        {
            Some(i) => {
                paired[i] = true;
                merge_fields(&mut m.sections[i].fields, &s.fields, wins);
            }
            None => m.sections.push(s.clone()),
        }
    }

    if let Some(code) = new.totp.as_deref().filter(|t| !blank(t)) {
        match old.totp.as_deref().filter(|t| !blank(t)) {
            None => m.totp = Some(code.into()),
            Some(have) if same_code(have, code) => {}
            Some(have) => {
                let kept = |m: &Item, c: &str| {
                    m.fields
                        .iter()
                        .any(|f| f.kind == FieldKind::Otp && same_code(&f.value, c))
                };
                if !kept(&m, code) {
                    let other = if wins.file_secrets { have } else { code };
                    if !kept(&m, other) {
                        m.fields.push(Field::new(OLD_TOTP, FieldKind::Otp, other));
                    }
                    if wins.file_secrets {
                        m.totp = Some(code.into());
                    }
                }
            }
        }
    }

    for p in &new.passkeys {
        if !m
            .passkeys
            .iter()
            .any(|k| k.credential_id == p.credential_id && k.rp_id == p.rp_id)
        {
            m.passkeys.push(p.clone());
        }
    }

    // The import's own keys are renewed; any other key of an item changed in Pass stays as it is.
    // An item made in Pass does not become an imported one by putting a backup of Pass back.
    let backup = imported_from(new) == Some("beebeeb");
    let made_here = backup && !is_imported(old);
    for (k, v) in &new.extra {
        let own = [SOURCE_ID, SOURCE_TAGS, IMPORTED_FROM].contains(&k.as_str());
        if own && made_here {
            continue;
        }
        if own || wins.file || !m.extra.contains_key(k) {
            m.extra.insert(k.clone(), v.clone());
        }
    }
    m.distinct_ids();
    m
}

/// Plans `import` against one vault's `existing` items. With `update` false every item is added.
pub fn plan(existing: &[(Uuid, Item)], import: &Import, update: bool, now_ms: i64) -> Plan {
    let here = Uuid::nil();
    let mut m = Matcher::new(
        existing
            .iter()
            .map(|(id, i)| (here, *id, i.clone()))
            .collect(),
    );
    let mut p = m.plan(&here, &import.items, update, now_ms);
    p.duplicates_found = m.duplicates_found();
    p
}

/// An existing item and where it sits: (vault id, item id, item).
pub type Existing = (Uuid, Uuid, Item);

/// Matches imported items against the existing items of SEVERAL vaults, for imports that write more than
/// one vault (Proton's vaults kept as vaults) and for re-imports whose earlier run put the items in
/// another vault (an earlier build wrote everything into one vault; a later run keeps the source vaults).
///
/// Candidates in the target vault come first, then the other vaults' (an item of an earlier import found
/// in another vault is updated where it sits, never moved: an import deletes nothing). Each existing item
/// is used at most once across every `plan` call of one `Matcher`. A live imported item never matches a
/// trashed one (a re-import after a clean-up brings the items back as new ones); a trashed imported item
/// (sources that export their trash, as Proton does) only matches a trashed one, so a re-import does not
/// add the trash again.
pub struct Matcher {
    pool: Vec<Existing>,
    by_source: HashMap<String, Vec<usize>>,
    by_fp: HashMap<String, Vec<usize>>,
    by_key: HashMap<String, Vec<usize>>,
    old_keys: Vec<String>,
    taken: Vec<bool>,
    matched: HashSet<usize>,
}

impl Matcher {
    /// `pool` in a stable order (oldest first): "the first match" is the first in it.
    pub fn new(pool: Vec<Existing>) -> Self {
        let mut by_source: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_fp: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
        for (n, (_, _, it)) in pool.iter().enumerate() {
            if let Some(s) = source_id(it) {
                by_source.entry(s.to_string()).or_default().push(n);
            }
            by_fp.entry(fingerprint(it)).or_default().push(n);
            if let Some(k) = it.extra.get(IMPORT_KEY).and_then(Value::as_str)
                && !k.is_empty()
            {
                by_key.entry(k.to_string()).or_default().push(n);
            }
        }
        let old_keys = pool.iter().map(|(_, _, i)| content_key(i)).collect();
        let taken = vec![false; pool.len()];
        Self {
            pool,
            by_source,
            by_fp,
            by_key,
            old_keys,
            taken,
            matched: HashSet::new(),
        }
    }

    /// Live existing items in the pool (every vault it holds).
    pub fn live(&self) -> usize {
        self.pool
            .iter()
            .filter(|(_, _, i)| i.trashed.is_none())
            .count()
    }

    /// Existing items that matched an imported one but were not the one updated, over every call so far.
    pub fn duplicates_found(&self) -> usize {
        self.matched.iter().filter(|n| !self.taken[**n]).count()
    }

    /// The vault an `Update` / `Unchanged` id of this matcher's plans sits in.
    pub fn vault_of(&self, id: &Uuid) -> Option<Uuid> {
        self.pool
            .iter()
            .find(|(_, i, _)| i == id)
            .map(|(v, _, _)| *v)
    }

    /// Plans `items` going to `target`. With `update` false every item is added. `duplicates_found` of the
    /// returned plan is left 0: ask [`Matcher::duplicates_found`] once every vault is planned.
    pub fn plan(&mut self, target: &Uuid, items: &[Item], update: bool, now_ms: i64) -> Plan {
        let mut p = Plan::default();
        if !update {
            for it in items {
                let mut it = it.clone();
                if !it.extra.contains_key(IMPORT_KEY) {
                    it.extra
                        .insert(IMPORT_KEY.into(), import_key(&it).into());
                }
                p.actions.push(Action::Add(it));
            }
            p.added = p.actions.len();
            return p;
        }
        let mut seen_incoming: HashSet<String> = HashSet::new();
        for it in items {
            // Two identical items in one import are one item.
            if !seen_incoming.insert(content_key(it)) {
                p.identical_in_file += 1;
                continue;
            }
            let trashed = it.trashed.is_some();
            let fits = |n: &usize| self.pool[*n].2.trashed.is_some() == trashed;
            let by_id = source_id(it)
                .and_then(|s| self.by_source.get(s))
                .filter(|b| !b.is_empty());
            let same_look = self
                .by_fp
                .get(&fingerprint(it))
                .into_iter()
                .flatten()
                .copied();
            let bucket: Vec<usize> = match by_id {
                Some(b) if b.iter().any(fits) => b.iter().copied().filter(fits).collect(),
                // The one with this id is in Trash: one without an id can be it, one with another id is another item.
                Some(_) => same_look
                    .filter(|n| fits(n) && source_id(&self.pool[*n].2).is_none())
                    .collect(),
                None => same_look.filter(fits).collect(),
            };
            self.matched.extend(bucket.iter().copied());
            // A login renamed (or with another user name) since its import: found by the line of the file it came
            // from. Only when the file has no source id of its own, and not counted as a double.
            let renamed: Vec<usize> = if source_id(it).is_none() {
                self.by_key
                    .get(&import_key(it))
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|n| fits(n) && !bucket.contains(n))
                    .collect()
            } else {
                Vec::new()
            };
            let mut candidates = bucket.clone();
            candidates.extend(renamed);
            let pick = {
                let me: &Matcher = self;
                let free = |here: bool| {
                    candidates
                        .iter()
                        .copied()
                        .filter(move |n| !me.taken[*n] && (me.pool[*n].0 == *target) == here)
                };
                let same = |n: &usize| {
                    let old = &me.pool[*n].2;
                    content_key(&merged(old, it, old.updated)) == me.old_keys[*n]
                };
                // In the target vault first, then elsewhere; in each, the candidate whose content already
                // equals the import wins, else the first free one.
                free(true)
                    .find(same)
                    .or_else(|| free(true).next())
                    .or_else(|| free(false).find(same))
                    .or_else(|| free(false).next())
            };
            let Some(n) = pick else {
                let mut it = it.clone();
                let key = import_key(&it);
                it.extra.entry(IMPORT_KEY).or_insert_with(|| key.clone().into());
                p.actions.push(Action::Add(it));
                p.added += 1;
                continue;
            };
            self.taken[n] = true;
            let (id, old) = (self.pool[n].1, &self.pool[n].2);
            let mut next = merged(old, it, old.updated);
            if content_key(&next) == self.old_keys[n] {
                p.actions.push(Action::Unchanged(id));
                p.unchanged += 1;
            } else {
                next.updated = now_ms;
                if edited_in_pass(old) {
                    next.extra.remove(IMPORT_STAMP);
                } else {
                    next.extra.insert(IMPORT_STAMP.into(), now_ms.into());
                }
                if is_imported(&next) && imported_from(it) != Some("beebeeb") {
                    next.extra
                        .entry(IMPORT_KEY)
                        .or_insert_with(|| import_key(it).into());
                }
                p.actions.push(Action::Update { id, item: next });
                p.updated += 1;
            }
        }
        p
    }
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
    use crate::{Format, import};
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

    /// A new item as the session stores it: created and updated are the moment of the import.
    fn added(i: &Item) -> Item {
        Item {
            created: 2_000,
            updated: 2_000,
            ..i.clone()
        }
    }

    /// The vault after applying a plan (what the session writes).
    fn apply(vault: &mut Vec<(Uuid, Item)>, p: &Plan) {
        for a in &p.actions {
            match a {
                Action::Add(i) => vault.push((Uuid::new_v4(), added(i))),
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
    fn a_backup_put_back_does_not_mark_an_item_made_in_pass() {
        let mut old = added(&doc(vec![login(1)]).items[0]);
        for k in [SOURCE_ID, SOURCE_TAGS, IMPORTED_FROM] {
            old.extra.remove(k);
        }
        assert!(!is_imported(&old));
        let mut new = old.clone();
        new.extra.insert(IMPORTED_FROM.into(), "beebeeb".into());
        new.extra.insert(SOURCE_TAGS.into(), json!(["Personal"]));
        new.tags.push("Personal".into());
        let m = merged(&old, &new, 3_000);
        assert!(!is_imported(&m) && m.tags.contains(&"Personal".to_string()));
        new.extra.insert(IMPORTED_FROM.into(), "cxf".into());
        assert!(is_imported(&merged(&old, &new, 3_000)));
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

    /// The pool of several vaults after applying a plan for `target` (what the session writes).
    fn apply_in(pool: &mut Vec<Existing>, target: Uuid, p: &Plan) {
        for a in &p.actions {
            match a {
                Action::Add(i) => pool.push((target, Uuid::new_v4(), added(i))),
                Action::Update { id, item } => {
                    pool.iter_mut().find(|(_, v, _)| v == id).unwrap().2 = item.clone()
                }
                Action::Unchanged(_) => {}
            }
        }
    }

    #[test]
    fn keep_vaults_reimport_adds_nothing_in_any_vault() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let ia = doc((0..30).map(login).collect()).items;
        let ib = doc((30..50).map(login).collect()).items;
        let mut pool: Vec<Existing> = Vec::new();
        let mut m = Matcher::new(pool.clone());
        let pa = m.plan(&a, &ia, true, 2_000);
        let pb = m.plan(&b, &ib, true, 2_000);
        apply_in(&mut pool, a, &pa);
        apply_in(&mut pool, b, &pb);
        assert_eq!(pool.len(), 50);

        let mut m = Matcher::new(pool.clone());
        let pa = m.plan(&a, &ia, true, 3_000);
        let pb = m.plan(&b, &ib, true, 3_000);
        assert_eq!((counts(&pa), counts(&pb)), ((0, 0, 30), (0, 0, 20)));
        assert_eq!(m.duplicates_found(), 0);
    }

    #[test]
    fn items_of_an_earlier_single_vault_import_are_updated_where_they_sit() {
        // The bug (TestFlight 2064): ~974 Proton items imported by an earlier build into the default vault, the
        // vault names as tags; the same file again with "keep vaults" and "Update matching items" on added every
        // item a second time into the new named vaults, because matching only looked in the target vault.
        let (default, work, family) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let mut first = doc((0..40).map(login).collect());
        for (n, it) in first.items.iter_mut().enumerate() {
            it.tags.push(if n < 25 { "Work" } else { "Family" }.into());
            // What the earlier build stored: no import bookkeeping at all.
            it.extra.clear();
        }
        let mut pool: Vec<Existing> = Vec::new();
        let p = Matcher::new(Vec::new()).plan(&default, &first.items, false, 2_000);
        apply_in(&mut pool, default, &p);
        let ids: Vec<Uuid> = pool.iter().map(|(_, i, _)| *i).collect();

        let again = doc((0..40).map(login).collect()).items;
        let mut m = Matcher::new(pool.clone());
        let pw = m.plan(&work, &again[..25], true, 3_000);
        let pf = m.plan(&family, &again[25..], true, 3_000);
        assert_eq!((pw.added, pf.added), (0, 0), "nothing is added again");
        assert_eq!(pw.updated + pw.unchanged, 25);
        assert_eq!(pf.updated + pf.unchanged, 15);
        assert_eq!(m.duplicates_found(), 0);
        for a in pw.actions.iter().chain(&pf.actions) {
            let id = match a {
                Action::Update { id, .. } | Action::Unchanged(id) => *id,
                Action::Add(_) => unreachable!(),
            };
            assert_eq!(m.vault_of(&id), Some(default), "updated in place");
        }
        apply_in(&mut pool, work, &pw);
        apply_in(&mut pool, family, &pf);
        assert_eq!(pool.iter().map(|(_, i, _)| *i).collect::<Vec<_>>(), ids);

        // A third run matches the same items again: still nothing added.
        let mut m = Matcher::new(pool);
        let pw = m.plan(&work, &again[..25], true, 4_000);
        let pf = m.plan(&family, &again[25..], true, 4_000);
        assert_eq!((pw.added, pf.added), (0, 0));
        assert_eq!((pw.unchanged, pf.unchanged), (25, 15));
    }

    #[test]
    fn the_target_vault_wins_over_a_copy_elsewhere() {
        let (a, other) = (Uuid::new_v4(), Uuid::new_v4());
        let items = doc(vec![login(1)]).items;
        let mut pool: Vec<Existing> = Vec::new();
        // The same item in another vault first (older), then in the target.
        let p = Matcher::new(Vec::new()).plan(&other, &items, false, 1_000);
        apply_in(&mut pool, other, &p);
        let p = Matcher::new(Vec::new()).plan(&a, &items, false, 2_000);
        apply_in(&mut pool, a, &p);
        let mut m = Matcher::new(pool.clone());
        let p = m.plan(&a, &items, true, 3_000);
        let Action::Unchanged(id) = p.actions[0] else {
            panic!("{:?}", p.actions[0])
        };
        assert_eq!(m.vault_of(&id), Some(a));
        assert_eq!(
            m.duplicates_found(),
            1,
            "the other copy is reported, not touched"
        );
    }

    #[test]
    fn trashed_items_in_the_file_are_not_added_again() {
        let mut imp = doc((0..6).map(login).collect());
        for it in imp.items.iter_mut().take(2) {
            it.trashed = Some(1_650_000_000_000);
        }
        let mut vault = Vec::new();
        let p = plan(&vault, &imp, true, 2_000);
        apply(&mut vault, &p);
        let p = plan(&vault, &imp, true, 3_000);
        assert_eq!(counts(&p), (0, 0, 6));
        // A live item in the file still does not revive one the user trashed: it comes back as new.
        vault[5].1.trashed = Some(9);
        let p = plan(&vault, &imp, true, 4_000);
        assert_eq!((p.added, p.unchanged), (1, 5));
    }

    #[test]
    fn a_live_item_without_an_id_is_found_when_the_one_with_the_id_is_in_trash() {
        let imp = doc(vec![login(1)]);
        let mut vault = Vec::new();
        let p = plan(&vault, &imp, true, 2_000);
        apply(&mut vault, &p);
        let mut mine = vault[0].1.clone();
        mine.extra.clear();
        vault[0].1.trashed = Some(9);
        vault.push((Uuid::new_v4(), mine));
        let p = plan(&vault, &imp, true, 3_000);
        assert_eq!(counts(&p), (1, 0, 0));
        apply(&mut vault, &p);
        assert!(vault[0].1.trashed.is_some() && vault[1].1.trashed.is_none());
        let p = plan(&vault, &imp, true, 4_000);
        assert_eq!(counts(&p), (0, 0, 1));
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
