//! Three-way, per-field merge of two edits of one item.

use crate::model::{Field, Item};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergePolicy {
    /// A field both sides changed differently takes the value of the side with the later `updated`
    /// (a tie goes to the server's copy).
    LastWriterWins,
    /// A field both sides changed differently is a conflict for the caller to resolve.
    Surface,
}

fn pick<T: PartialEq + Clone>(
    name: &str,
    base: Option<&T>,
    local: &T,
    remote: &T,
    local_newer: bool,
    policy: MergePolicy,
    conflicts: &mut Vec<String>,
) -> T {
    if local == remote {
        return local.clone();
    }
    if base == Some(local) {
        return remote.clone();
    }
    if base == Some(remote) {
        return local.clone();
    }
    match policy {
        MergePolicy::LastWriterWins => {
            if local_newer {
                local.clone()
            } else {
                remote.clone()
            }
        }
        MergePolicy::Surface => {
            conflicts.push(name.to_string());
            remote.clone()
        }
    }
}

/// `base` is the last synced copy (None if this device never saw one). Returns the merged item, or the
/// names of the conflicting fields under [`MergePolicy::Surface`].
pub fn merge_items(
    base: Option<&Item>,
    local: &Item,
    remote: &Item,
    policy: MergePolicy,
) -> Result<Item, Vec<String>> {
    let newer = local.updated > remote.updated;
    let mut c = Vec::new();
    let mut out = remote.clone();
    out.item_type = pick(
        "type",
        base.map(|b| &b.item_type),
        &local.item_type,
        &remote.item_type,
        newer,
        policy,
        &mut c,
    );
    out.title = pick(
        "title",
        base.map(|b| &b.title),
        &local.title,
        &remote.title,
        newer,
        policy,
        &mut c,
    );
    out.notes = pick(
        "notes",
        base.map(|b| &b.notes),
        &local.notes,
        &remote.notes,
        newer,
        policy,
        &mut c,
    );
    out.urls = pick(
        "urls",
        base.map(|b| &b.urls),
        &local.urls,
        &remote.urls,
        newer,
        policy,
        &mut c,
    );
    out.totp = pick(
        "totp",
        base.map(|b| &b.totp),
        &local.totp,
        &remote.totp,
        newer,
        policy,
        &mut c,
    );

    out.sections = pick(
        "sections",
        base.map(|b| &b.sections),
        &local.sections,
        &remote.sections,
        newer,
        policy,
        &mut c,
    );
    out.tags = pick(
        "tags",
        base.map(|b| &b.tags),
        &local.tags,
        &remote.tags,
        newer,
        policy,
        &mut c,
    );
    out.favorite = pick(
        "favorite",
        base.map(|b| &b.favorite),
        &local.favorite,
        &remote.favorite,
        newer,
        policy,
        &mut c,
    );
    out.pinned = pick(
        "pinned",
        base.map(|b| &b.pinned),
        &local.pinned,
        &remote.pinned,
        newer,
        policy,
        &mut c,
    );
    out.archived = pick(
        "archived",
        base.map(|b| &b.archived),
        &local.archived,
        &remote.archived,
        newer,
        policy,
        &mut c,
    );
    out.trashed = pick(
        "trashed",
        base.map(|b| &b.trashed),
        &local.trashed,
        &remote.trashed,
        newer,
        policy,
        &mut c,
    );
    out.expires = pick(
        "expires",
        base.map(|b| &b.expires),
        &local.expires,
        &remote.expires,
        newer,
        policy,
        &mut c,
    );
    out.passkeys = pick(
        "passkeys",
        base.map(|b| &b.passkeys),
        &local.passkeys,
        &remote.passkeys,
        newer,
        policy,
        &mut c,
    );
    out.attachments = pick(
        "attachments",
        base.map(|b| &b.attachments),
        &local.attachments,
        &remote.attachments,
        newer,
        policy,
        &mut c,
    );
    out.extra = pick(
        "extra",
        base.map(|b| &b.extra),
        &local.extra,
        &remote.extra,
        newer,
        policy,
        &mut c,
    );

    // Custom fields by id: remote order first, then fields only the local side has.
    let mut ids: Vec<&str> = remote.fields.iter().map(|f| f.id.as_str()).collect();
    for f in &local.fields {
        if !ids.contains(&f.id.as_str()) {
            ids.push(&f.id);
        }
    }
    let find = |list: &'_ [Field], id: &str| list.iter().find(|f| f.id == id).cloned();
    let mut fields = Vec::new();
    for id in ids {
        let b = base.and_then(|b| find(&b.fields, id));
        let merged = pick(
            &format!("field:{id}"),
            base.map(|_| &b),
            &find(&local.fields, id),
            &find(&remote.fields, id),
            newer,
            policy,
            &mut c,
        );
        fields.extend(merged);
    }
    out.fields = fields;
    out.created = local.created.min(remote.created);
    out.updated = local.updated.max(remote.updated);
    if c.is_empty() { Ok(out) } else { Err(c) }
}
