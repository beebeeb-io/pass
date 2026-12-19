//! Find and merge duplicate items, on the device, over decrypted items (Settings > Find duplicates).
//!
//! Grouping is per vault (items of two vaults are never one group) and per type:
//! - logins: the same set of hosts (full host with port, lower case, a leading \`www.\` ignored) and the same username
//!   (trimmed, case-insensitive; the Email field when there is no username). A login without any website groups on
//!   its title instead of the hosts.
//! - notes, cards, identities: the same title (trimmed, case-insensitive) and the same content (the visible fields and
//!   the notes). A card also needs the same card number: two cards with different numbers are two cards.
//!
//! Within a group the items are "exact" when the secret fields match too (every hidden, PIN, one-time code and private
//! key field, and the TOTP secret), else they "differ". The Beebeeb Pass key entry, trashed items and types not listed
//! above are never in a group.
//!
//! [\`merge_duplicates\`] folds the others into the kept item without losing a value: websites, tags, passkeys and extra
//! keys are unioned, a field the kept item lacks is added, a different value is added as its own field (a different
//! password as "Old password", a different TOTP secret as "Old one-time code"), different notes are appended. The
//! caller then moves the others to the trash, so they can be restored.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use uuid::Uuid;

use crate::error::PassError;
use crate::model::{Field, FieldKind, Item, ItemType, Section};

/// Name of the field a different password of a merged item is kept in.
pub const OLD_PASSWORD: &str = "Old password";
/// Name of the field a different TOTP secret of a merged item is kept in.
pub const OLD_TOTP: &str = "Old one-time code";
/// Refusal: an item to fold away holds attachments (their files live under that item; keep that one instead).
pub const HAS_ATTACHMENTS: &str = "duplicate_has_attachments";
/// Refusal: the items are not duplicates of each other (another type, another site or username, or another vault).
pub const NOT_DUPLICATES: &str = "not_duplicates";

/// One group of duplicates in one vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateGroup {
    pub vault_id: Uuid,
    pub item_type: ItemType,
    /// The members: the suggested item to keep first (the one with attachments if one has them, else the most
    /// recently edited), then the others, most recently edited first.
    pub item_ids: Vec<Uuid>,
    /// Every member has the same secrets, and at most one (the suggested keep) holds attachments: "Merge all exact"
    /// may merge it without asking.
    pub exact: bool,
}

impl DuplicateGroup {
    /// The suggested item to keep.
    pub fn keep(&self) -> Uuid {
        self.item_ids[0]
    }
}

fn norm(s: &str) -> String {
    s.trim().to_lowercase()
}

/// \`https://user@WWW.Example.com:8443/path\` -> \`example.com:8443\`. \`None\` for an empty one.
pub fn host_key(url: &str) -> Option<String> {
    let u = url.trim();
    let rest = match u.find("://") {
        Some(i) => &u[i + 3..],
        None => u,
    };
    let auth = rest.split(['/', '?', '#']).next()?;
    let auth = auth.rsplit('@').next()?;
    let (host, port) = match auth.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            (h, Some(p))
        }
        _ => (auth, None),
    };
    let host = host.trim_end_matches('.').to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    if host.is_empty() {
        return None;
    }
    Some(match port {
        Some(p) => format!("{host}:{p}"),
        None => host,
    })
}

fn all_fields(it: &Item) -> impl Iterator<Item = &Field> {
    it.fields
        .iter()
        .chain(it.sections.iter().flat_map(|s| s.fields.iter()))
}

fn field_named<'a>(it: &'a Item, name: &str) -> Option<&'a str> {
    it.fields
        .iter()
        .find(|f| f.name.trim().eq_ignore_ascii_case(name) && !f.value.trim().is_empty())
        .map(|f| f.value.as_str())
}

fn username(it: &Item) -> String {
    norm(
        field_named(it, "username")
            .or_else(|| field_named(it, "email"))
            .unwrap_or(""),
    )
}

fn is_secret(k: FieldKind) -> bool {
    matches!(
        k,
        FieldKind::Hidden | FieldKind::Pin | FieldKind::Otp | FieldKind::SshPrivate
    )
}

/// A TOTP secret for comparing: the base32 secret of an otpauth URI or of a bare secret, upper case, no spaces or
/// padding.
fn totp_key(raw: &str) -> String {
    let t = raw.trim();
    let secret = if t.to_ascii_lowercase().starts_with("otpauth://") {
        t.split_once('?')
            .map(|(_, q)| q)
            .unwrap_or("")
            .split('&')
            .find_map(|kv| {
                kv.split_once('=')
                    .filter(|(k, _)| k.eq_ignore_ascii_case("secret"))
                    .map(|(_, v)| v)
            })
            .unwrap_or(t)
    } else {
        t
    };
    secret
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '=' && *c != '-')
        .collect::<String>()
        .to_uppercase()
}

fn card_number(it: &Item) -> String {
    field_named(it, "number")
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

/// The visible fields (name, value) and the notes: what "the same content" means for notes, cards and identities.
fn content(it: &Item) -> (Vec<(String, String)>, String) {
    let mut v: Vec<(String, String)> = all_fields(it)
        .filter(|f| !is_secret(f.kind) && !f.value.trim().is_empty())
        .map(|f| (norm(&f.name), f.value.trim().to_string()))
        .collect();
    v.sort();
    (v, it.notes.trim().to_string())
}

/// The secrets of an item: every secret field (name, value) and the TOTP secret.
fn secrets(it: &Item) -> (Vec<(String, String)>, String) {
    let mut v: Vec<(String, String)> = all_fields(it)
        .filter(|f| is_secret(f.kind) && !f.value.trim().is_empty())
        .map(|f| {
            let val = if f.kind == FieldKind::Otp {
                totp_key(&f.value)
            } else {
                f.value.clone()
            };
            (norm(&f.name), val)
        })
        .collect();
    v.sort();
    (v, it.totp.as_deref().map(totp_key).unwrap_or_default())
}

/// The group key of an item; \`None\` for an item that is never grouped.
fn group_key(it: &Item) -> Option<String> {
    if it.trashed.is_some() || it.is_key_entry() {
        return None;
    }
    let key = match it.item_type {
        ItemType::Login => {
            let hosts: BTreeSet<String> = it.urls.iter().filter_map(|u| host_key(u)).collect();
            let site = if hosts.is_empty() {
                format!("title:{}", norm(&it.title))
            } else {
                format!("hosts:{}", hosts.into_iter().collect::<Vec<_>>().join(" "))
            };
            serde_json::json!(["login", site, username(it)])
        }
        ItemType::Note | ItemType::Card | ItemType::Identity => {
            let (fields, notes) = content(it);
            let number = if it.item_type == ItemType::Card {
                card_number(it)
            } else {
                String::new()
            };
            serde_json::json!([it.item_type.name(), norm(&it.title), fields, notes, number])
        }
        _ => return None,
    };
    Some(key.to_string())
}

/// True when \`a\` and \`b\` (of one vault) would be in one group.
pub fn same_group(a: &Item, b: &Item) -> bool {
    match (group_key(a), group_key(b)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

/// The duplicate groups of one vault's items, ordered by type and then by the kept item's title.
pub fn find_duplicates(vault_id: &Uuid, items: &[(Uuid, Item)]) -> Vec<DuplicateGroup> {
    let mut by_key: BTreeMap<String, Vec<&(Uuid, Item)>> = BTreeMap::new();
    for row in items {
        if let Some(k) = group_key(&row.1) {
            by_key.entry(k).or_default().push(row);
        }
    }
    let mut out: Vec<(String, DuplicateGroup)> = Vec::new();
    for (_, mut rows) in by_key {
        if rows.len() < 2 {
            continue;
        }
        // Newest edit first; a tie on the id so the order is stable.
        rows.sort_by(|a, b| b.1.updated.cmp(&a.1.updated).then(a.0.cmp(&b.0)));
        let with_files: Vec<usize> = (0..rows.len())
            .filter(|i| !rows[*i].1.attachments.is_empty())
            .collect();
        if let [one] = with_files[..] {
            let r = rows.remove(one);
            rows.insert(0, r);
        }
        let first = secrets(&rows[0].1);
        let exact = with_files.len() <= 1 && rows.iter().all(|r| secrets(&r.1) == first);
        out.push((
            norm(&rows[0].1.title),
            DuplicateGroup {
                vault_id: *vault_id,
                item_type: rows[0].1.item_type,
                item_ids: rows.iter().map(|r| r.0).collect(),
                exact,
            },
        ));
    }
    out.sort_by(|a, b| (a.1.item_type as u8, &a.0).cmp(&(b.1.item_type as u8, &b.0)));
    out.into_iter().map(|(_, g)| g).collect()
}

/// The duplicate groups of several vaults, each vault grouped on its own.
pub fn find_duplicates_in(vaults: &[(Uuid, Vec<(Uuid, Item)>)]) -> Vec<DuplicateGroup> {
    vaults
        .iter()
        .flat_map(|(v, items)| find_duplicates(v, items))
        .collect()
}

/// A website for comparing: lower case, no trailing slash; `https://` and a bare host are one (an `http://` one is not).
fn url_key(u: &str) -> String {
    let l = u.trim().trim_end_matches('/').to_lowercase();
    l.strip_prefix("https://").map(str::to_string).unwrap_or(l)
}

fn same_value(name: &str, a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    if matches!(norm(name).as_str(), "username" | "email") {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

fn is_password(f: &Field) -> bool {
    f.kind == FieldKind::Hidden && f.name.trim().eq_ignore_ascii_case("password")
}

fn fresh_id(id: &str, ids: &mut HashSet<String>) -> String {
    let id = if id.is_empty() || ids.contains(id) {
        Uuid::new_v4().to_string()
    } else {
        id.to_string()
    };
    ids.insert(id.clone());
    id
}

/// Folds \`f\` into \`into\`: nothing when a field of that name already holds that value (or \`f\` is empty), the value
/// into a same-named empty field, else \`f\` as a new field (a different password as [\`OLD_PASSWORD\`]).
fn absorb_field(into: &mut Vec<Field>, f: &Field, ids: &mut HashSet<String>) {
    if f.value.trim().is_empty() {
        return;
    }
    let name = if is_password(f)
        && into
            .iter()
            .any(|g| is_password(g) && !g.value.trim().is_empty())
    {
        OLD_PASSWORD.to_string()
    } else {
        f.name.clone()
    };
    if into
        .iter()
        .any(|g| norm(&g.name) == norm(&name) && same_value(&name, &g.value, &f.value))
    {
        return;
    }
    // A different password already kept as an old one.
    if name == OLD_PASSWORD
        && into
            .iter()
            .any(|g| is_password(g) && same_value(&name, &g.value, &f.value))
    {
        return;
    }
    if let Some(g) = into
        .iter_mut()
        .find(|g| norm(&g.name) == norm(&name) && g.value.trim().is_empty())
    {
        g.value = f.value.clone();
        g.requestable |= f.requestable;
        return;
    }
    let mut add = f.clone();
    add.name = name;
    add.id = fresh_id(&f.id, ids);
    into.push(add);
}

fn absorb(keep: &mut Item, other: &Item, ids: &mut HashSet<String>) {
    // Websites, in the kept order, then the new ones.
    for u in &other.urls {
        if !u.trim().is_empty() && !keep.urls.iter().any(|k| url_key(k) == url_key(u)) {
            keep.urls.push(u.clone());
        }
    }
    for t in &other.tags {
        if !t.trim().is_empty() && !keep.tags.iter().any(|k| norm(k) == norm(t)) {
            keep.tags.push(t.clone());
        }
    }
    for f in &other.fields {
        absorb_field(&mut keep.fields, f, ids);
    }
    for s in &other.sections {
        match keep
            .sections
            .iter_mut()
            .position(|k| norm(&k.name) == norm(&s.name))
        {
            Some(i) => {
                for f in &s.fields {
                    absorb_field(&mut keep.sections[i].fields, f, ids);
                }
            }
            None => {
                let mut fields = Vec::new();
                for f in &s.fields {
                    absorb_field(&mut fields, f, ids);
                }
                if !fields.is_empty() || !s.name.trim().is_empty() {
                    keep.sections.push(Section {
                        id: fresh_id(&s.id, ids),
                        name: s.name.clone(),
                        fields,
                    });
                }
            }
        }
    }
    // TOTP: taken when the kept item has none; a different one is kept as a one-time code field.
    if let Some(t) = other.totp.as_deref().filter(|t| !t.trim().is_empty()) {
        let k = totp_key(t);
        let known = keep.totp.as_deref().is_some_and(|kt| totp_key(kt) == k)
            || all_fields(keep).any(|f| f.kind == FieldKind::Otp && totp_key(&f.value) == k);
        if !known {
            if keep.totp.as_deref().is_none_or(|kt| kt.trim().is_empty()) {
                keep.totp = Some(t.to_string());
            } else {
                let mut f = Field::new(OLD_TOTP, FieldKind::Otp, t);
                f.id = fresh_id(&f.id, ids);
                keep.fields.push(f);
            }
        }
    }
    let on = other.notes.trim();
    if !on.is_empty() && !keep.notes.contains(on) {
        keep.notes = if keep.notes.trim().is_empty() {
            other.notes.clone()
        } else {
            format!("{}\n\n{}", keep.notes.trim_end(), on)
        };
    }
    if let Some(e) = other.expires.as_deref().filter(|e| !e.trim().is_empty()) {
        match keep.expires.as_deref() {
            None | Some("") => keep.expires = Some(e.to_string()),
            Some(k) if k == e => {}
            Some(_) => absorb_field(
                &mut keep.fields,
                &Field::new("Expires", FieldKind::Text, e),
                ids,
            ),
        }
    }
    for p in &other.passkeys {
        if !keep
            .passkeys
            .iter()
            .any(|k| k.credential_id == p.credential_id && k.rp_id == p.rp_id)
        {
            keep.passkeys.push(p.clone());
        }
    }
    for (k, v) in &other.extra {
        keep.extra.entry(k.clone()).or_insert_with(|| v.clone());
    }
    keep.favorite |= other.favorite;
    keep.pinned |= other.pinned;
    keep.created = keep.created.min(other.created);
}

/// The kept item with every value of \`others\` folded in (see the module doc), \`updated\` set to \`now_ms\`. The caller
/// writes it, then moves \`others\` to the trash. Refused: the key entry, a trashed item, items that are not one
/// group ([\`NOT_DUPLICATES\`]) and an other that holds attachments ([\`HAS_ATTACHMENTS\`]).
pub fn merge_duplicates(keep: &Item, others: &[&Item], now_ms: i64) -> Result<Item, PassError> {
    if keep.is_key_entry() || others.iter().any(|o| o.is_key_entry()) {
        return Err(crate::model::key_entry_protected());
    }
    if others.iter().any(|o| !same_group(keep, o)) {
        return Err(PassError::Format(NOT_DUPLICATES.into()));
    }
    if others.iter().any(|o| !o.attachments.is_empty()) {
        return Err(PassError::Format(HAS_ATTACHMENTS.into()));
    }
    let mut out = keep.clone();
    let mut ids: HashSet<String> = all_fields(keep)
        .map(|f| f.id.clone())
        .chain(keep.sections.iter().map(|s| s.id.clone()))
        .collect();
    for o in others {
        absorb(&mut out, o, &mut ids);
    }
    out.updated = now_ms.max(keep.updated);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Attachment, Passkey};

    fn login(title: &str, urls: &[&str], user: &str, pass: &str, updated: i64) -> Item {
        let mut it = Item::new(ItemType::Login, title, updated);
        it.urls = urls.iter().map(|s| s.to_string()).collect();
        it.fields
            .push(Field::new("Username", FieldKind::Text, user));
        it.fields
            .push(Field::new("Password", FieldKind::Hidden, pass));
        it
    }

    fn rows(items: Vec<Item>) -> Vec<(Uuid, Item)> {
        items.into_iter().map(|i| (Uuid::new_v4(), i)).collect()
    }

    fn values(it: &Item) -> Vec<(String, String)> {
        all_fields(it)
            .map(|f| (f.name.clone(), f.value.clone()))
            .collect()
    }

    #[test]
    fn host_key_normalises() {
        assert_eq!(
            host_key("https://www.Example.com/login?x=1").as_deref(),
            Some("example.com")
        );
        assert_eq!(host_key("example.com").as_deref(), Some("example.com"));
        assert_eq!(
            host_key("http://u:p@example.com:8443/").as_deref(),
            Some("example.com:8443")
        );
        assert_eq!(
            host_key("https://mail.example.com").as_deref(),
            Some("mail.example.com")
        );
        assert_eq!(host_key("  "), None);
    }

    #[test]
    fn logins_group_on_hosts_and_username() {
        let v = Uuid::new_v4();
        let items = rows(vec![
            login(
                "Ex",
                &["https://www.example.com/a", "https://shop.example.com"],
                "Bob@x.nl ",
                "p1",
                10,
            ),
            login(
                "Example",
                &["shop.example.com", "http://example.com"],
                "bob@x.nl",
                "p1",
                20,
            ),
            // Another username: not a duplicate.
            login(
                "Ex",
                &["https://example.com", "https://shop.example.com"],
                "alice",
                "p1",
                30,
            ),
            // Another host set (a port): not a duplicate.
            login(
                "Ex",
                &["https://example.com:8443", "https://shop.example.com"],
                "bob@x.nl",
                "p1",
                40,
            ),
            // Same set, another password: in the group, which then differs.
            login(
                "Ex",
                &["example.com", "shop.example.com/"],
                "BOB@X.NL",
                "p2",
                5,
            ),
        ]);
        let g = find_duplicates(&v, &items);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].item_ids, vec![items[1].0, items[0].0, items[4].0]);
        assert_eq!(
            g[0].keep(),
            items[1].0,
            "most recently edited is kept by default"
        );
        assert!(!g[0].exact);
        assert_eq!(g[0].vault_id, v);

        let g = find_duplicates(&v, &items[..2]);
        assert!(g[0].exact);
    }

    #[test]
    fn totp_difference_makes_a_group_differ() {
        let v = Uuid::new_v4();
        let mut a = login("A", &["a.com"], "u", "p", 1);
        let mut b = login("A", &["a.com"], "u", "p", 2);
        a.totp = Some("JBSW Y3DP EHPK 3PXP".into());
        b.totp = Some("otpauth://totp/A:u?secret=JBSWY3DPEHPK3PXP&issuer=A".into());
        assert!(find_duplicates(&v, &rows(vec![a.clone(), b.clone()]))[0].exact);
        b.totp = Some("KRSXG5CTMVRXEZLU".into());
        assert!(!find_duplicates(&v, &rows(vec![a, b]))[0].exact);
    }

    #[test]
    fn key_entry_trashed_and_other_types_are_never_grouped() {
        let v = Uuid::new_v4();
        let k1 = crate::model::new_key_entry(&Default::default(), 1);
        let k2 = crate::model::new_key_entry(&Default::default(), 2);
        let mut t1 = login("A", &["a.com"], "u", "p", 1);
        let t2 = login("A", &["a.com"], "u", "p", 2);
        t1.trashed = Some(3);
        let w1 = Item::new(ItemType::Wifi, "Home", 1);
        let w2 = Item::new(ItemType::Wifi, "Home", 2);
        assert!(
            find_duplicates(&v, &rows(vec![k1.clone(), k2, t1, t2.clone(), w1, w2])).is_empty()
        );
        assert!(!same_group(&k1, &k1));
        assert!(matches!(
            merge_duplicates(&k1, &[&t2], 9),
            Err(PassError::Auth(_))
        ));
        assert!(matches!(
            merge_duplicates(&t2, &[&k1], 9),
            Err(PassError::Auth(_))
        ));
    }

    #[test]
    fn grouped_per_vault() {
        let (v1, v2) = (Uuid::new_v4(), Uuid::new_v4());
        let g = find_duplicates_in(&[
            (v1, rows(vec![login("A", &["a.com"], "u", "p", 1)])),
            (v2, rows(vec![login("A", &["a.com"], "u", "p", 2)])),
        ]);
        assert!(
            g.is_empty(),
            "the same login in two vaults is not a duplicate group"
        );
        let g = find_duplicates_in(&[
            (
                v1,
                rows(vec![
                    login("A", &["a.com"], "u", "p", 1),
                    login("A", &["a.com"], "u", "p", 2),
                ]),
            ),
            (
                v2,
                rows(vec![
                    login("A", &["a.com"], "u", "p", 3),
                    login("B", &["b.com"], "u", "p", 4),
                ]),
            ),
        ]);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].vault_id, v1);
    }

    #[test]
    fn notes_cards_identities_group_on_title_and_content() {
        let v = Uuid::new_v4();
        let mut n1 = Item::new(ItemType::Note, "Wifi codes", 1);
        n1.notes = "abc\n".into();
        let mut n2 = Item::new(ItemType::Note, " wifi codes", 2);
        n2.notes = "abc".into();
        let mut n3 = Item::new(ItemType::Note, "Wifi codes", 3);
        n3.notes = "abd".into();
        let card = |num: &str, cvc: &str, u: i64| {
            let mut c = Item::from_template(ItemType::Card, "Visa", u);
            c.fields[0].value = "B Smith".into();
            c.fields[1].value = num.into();
            c.fields[3].value = cvc.into();
            c
        };
        let mut id1 = Item::from_template(ItemType::Identity, "Me", 1);
        id1.fields[0].value = "Bob".into();
        let mut id2 = id1.clone();
        id2.fields[1].value = "bob@x.nl".into();
        let items = rows(vec![
            n1,
            n2,
            n3,
            card("4111 1111 1111 1111", "123", 1),
            card("4111111111111111", "999", 2),
            card("5500 0000 0000 0004", "123", 3),
            id1.clone(),
            id2,
        ]);
        let g = find_duplicates(&v, &items);
        assert_eq!(g.len(), 2, "{g:?}");
        assert_eq!(g[0].item_type, ItemType::Note);
        assert_eq!(g[0].item_ids.len(), 2);
        assert!(g[0].exact);
        assert_eq!(g[1].item_type, ItemType::Card);
        assert_eq!(
            g[1].item_ids,
            vec![items[4].0, items[3].0],
            "another card number is another card"
        );
        assert!(!g[1].exact, "another CVC differs");
    }

    #[test]
    fn attachments_keep_the_item_with_files_and_refuse_to_fold_it() {
        let v = Uuid::new_v4();
        let att = Attachment {
            id: "a".into(),
            name: "f.pdf".into(),
            mime: "application/pdf".into(),
            size: 1,
            chunks: 1,
            key: "k".into(),
        };
        let mut a = login("A", &["a.com"], "u", "p", 1);
        a.attachments.push(att.clone());
        let b = login("A", &["a.com"], "u", "p", 2);
        let items = rows(vec![a.clone(), b.clone()]);
        let g = find_duplicates(&v, &items);
        assert_eq!(g[0].keep(), items[0].0, "the one with files is kept");
        assert!(g[0].exact);
        assert!(
            matches!(merge_duplicates(&b, &[&a], 3), Err(PassError::Format(e)) if e == HAS_ATTACHMENTS)
        );
        let m = merge_duplicates(&a, &[&b], 3).unwrap();
        assert_eq!(m.attachments, vec![att.clone()]);
        let mut c = b.clone();
        c.attachments.push(att);
        assert!(
            !find_duplicates(&v, &rows(vec![a, c]))[0].exact,
            "two with files are never merged without asking"
        );
    }

    #[test]
    fn merge_refuses_items_of_another_group() {
        let a = login("A", &["a.com"], "u", "p", 1);
        let b = login("A", &["b.com"], "u", "p", 1);
        let n = Item::new(ItemType::Note, "A", 1);
        assert!(
            matches!(merge_duplicates(&a, &[&b], 2), Err(PassError::Format(e)) if e == NOT_DUPLICATES)
        );
        assert!(merge_duplicates(&a, &[&n], 2).is_err());
    }

    #[test]
    fn merge_loses_no_value() {
        let mut keep = login("Example", &["https://example.com/"], "bob", "new-pass", 100);
        keep.tags = vec!["Work".into()];
        keep.notes = "kept notes".into();
        keep.created = 50;
        keep.extra.insert("source_id".into(), "k1".into());
        keep.fields.push(Field::new("PIN", FieldKind::Pin, ""));
        keep.sections.push(Section {
            id: "s1".into(),
            name: "Security".into(),
            fields: vec![Field::new("Question", FieldKind::Text, "pet")],
        });

        let mut o1 = login(
            "Example old",
            &["https://www.example.com", "http://example.com/login"],
            "BOB",
            "old-pass",
            40,
        );
        o1.tags = vec!["work".into(), "Home".into()];
        o1.notes = "old notes".into();
        o1.created = 10;
        o1.totp = Some("JBSWY3DPEHPK3PXP".into());
        o1.favorite = true;
        o1.extra.insert("source_id".into(), "o1".into());
        o1.extra.insert("bb_import".into(), true.into());
        o1.fields.push(Field::new("PIN", FieldKind::Pin, "1234"));
        o1.fields
            .push(Field::new("Recovery code", FieldKind::Hidden, "R-1"));
        o1.sections.push(Section {
            id: "s2".into(),
            name: "security".into(),
            fields: vec![
                Field::new("Question", FieldKind::Text, "pet"),
                Field::new("Answer", FieldKind::Hidden, "rex"),
            ],
        });
        o1.sections.push(Section {
            id: "s3".into(),
            name: "Other".into(),
            fields: vec![Field::new("X", FieldKind::Text, "y")],
        });
        o1.passkeys.push(Passkey {
            id: "pk".into(),
            rp_id: "example.com".into(),
            user_name: "bob".into(),
            user_handle: "h".into(),
            credential_id: "c1".into(),
            key: "k".into(),
            alg: -7,
            created: 1,
        });

        // A third copy: the kept password, and yet another one, and another TOTP secret.
        let mut o2 = login("Example", &["example.com"], "bob", "older-pass", 30);
        o2.totp = Some("otpauth://totp/x?secret=KRSXG5CTMVRXEZLU".into());
        o2.notes = "old notes".into();
        o2.pinned = true;
        o2.fields
            .push(Field::new("Password", FieldKind::Hidden, "old-pass"));

        let m = merge_duplicates(&keep, &[&o1, &o2], 200).unwrap();
        assert_eq!(m.title, "Example");
        assert_eq!(
            m.urls,
            vec![
                "https://example.com/",
                "https://www.example.com",
                "http://example.com/login"
            ]
        );
        assert_eq!(m.tags, vec!["Work", "Home"]);
        assert_eq!(m.notes, "kept notes\n\nold notes");
        assert_eq!(m.totp.as_deref(), Some("JBSWY3DPEHPK3PXP"));
        assert!(m.favorite && m.pinned);
        assert_eq!((m.created, m.updated), (10, 200));
        assert_eq!(m.extra.get("source_id"), Some(&"k1".into()));
        assert_eq!(m.extra.get("bb_import"), Some(&true.into()));
        assert_eq!(m.passkeys.len(), 1);
        let f = values(&m);
        let has = |n: &str, v: &str| f.iter().any(|(a, b)| a == n && b == v);
        assert!(has("Username", "bob"));
        assert!(has("Password", "new-pass"));
        assert!(has(OLD_PASSWORD, "old-pass"));
        assert!(has(OLD_PASSWORD, "older-pass"));
        assert_eq!(
            f.iter().filter(|(a, _)| a == OLD_PASSWORD).count(),
            2,
            "{f:?}"
        );
        assert!(has("PIN", "1234"), "an empty kept field takes the value");
        assert_eq!(f.iter().filter(|(a, _)| a == "PIN").count(), 1);
        assert!(has("Recovery code", "R-1"));
        assert!(has("Question", "pet"));
        assert!(has("Answer", "rex"));
        assert!(has("X", "y"));
        assert!(has(OLD_TOTP, "otpauth://totp/x?secret=KRSXG5CTMVRXEZLU"));
        assert_eq!(m.sections.len(), 2);
        assert_eq!(m.sections[0].fields.len(), 2, "same-named section merged");
        // Field ids stay unique.
        let ids: HashSet<_> = all_fields(&m).map(|f| f.id.clone()).collect();
        assert_eq!(ids.len(), all_fields(&m).count());

        // Every non-empty value of every input is in the result.
        for it in [&keep, &o1, &o2] {
            for fl in all_fields(it).filter(|f| !f.value.is_empty()) {
                assert!(
                    all_fields(&m).any(|g| same_value(&fl.name, &g.value, &fl.value)),
                    "lost {}",
                    fl.name
                );
            }
            for u in &it.urls {
                assert!(m.urls.iter().any(|k| url_key(k) == url_key(u)), "lost {u}");
            }
            for t in &it.tags {
                assert!(m.tags.iter().any(|k| norm(k) == norm(t)));
            }
            assert!(m.notes.contains(it.notes.trim()));
            if let Some(t) = &it.totp {
                assert!(m.totp.as_deref() == Some(t.as_str()) || has(OLD_TOTP, t));
            }
        }
        // Merging the result again with the same items adds nothing.
        let again = merge_duplicates(&m, &[&o1, &o2], 300).unwrap();
        assert_eq!(values(&again), values(&m));
        assert_eq!(
            (again.urls.clone(), again.tags.clone(), again.notes.clone()),
            (m.urls.clone(), m.tags.clone(), m.notes.clone())
        );
    }

    #[test]
    fn merge_exact_keeps_the_item_as_is() {
        let keep = login("A", &["a.com"], "u", "p", 10);
        let o = login("A", &["a.com"], "u", "p", 5);
        let m = merge_duplicates(&keep, &[&o], 20).unwrap();
        assert_eq!(values(&m), values(&keep));
        assert_eq!(m.urls, keep.urls);
        assert_eq!(m.created, 5);
    }

    #[test]
    fn merge_into_older_item_keeps_newer_password_as_old() {
        // "Keep the older item" in a differs group: the newer password is not lost.
        let older = login("A", &["a.com"], "u", "old", 1);
        let newer = login("A", &["a.com"], "u", "new", 9);
        let m = merge_duplicates(&older, &[&newer], 20).unwrap();
        let f = values(&m);
        assert!(f.contains(&("Password".into(), "old".into())));
        assert!(f.contains(&(OLD_PASSWORD.into(), "new".into())));
    }

    #[test]
    fn merge_fills_an_empty_password_and_expires() {
        let mut keep = login("A", &[], "u", "", 10);
        keep.expires = Some("2027-01".into());
        let mut o = login("a", &[], "U", "secret", 5);
        o.expires = Some("2028-01".into());
        assert!(same_group(&keep, &o), "no website: title and username");
        let m = merge_duplicates(&keep, &[&o], 20).unwrap();
        assert!(values(&m).contains(&("Password".into(), "secret".into())));
        assert!(!values(&m).iter().any(|(n, _)| n == OLD_PASSWORD));
        assert_eq!(m.expires.as_deref(), Some("2027-01"));
        assert!(values(&m).contains(&("Expires".into(), "2028-01".into())));
    }
}
