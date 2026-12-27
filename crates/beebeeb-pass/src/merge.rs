//! Three-way, per-field merge of two edits of one item.

use serde_json::{Map, Value};

use crate::entry_seal::{SEALED, blocks, keep_blocks};
use crate::model::{Field, Item, Section};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergePolicy {
    /// A field both sides changed differently takes the value of the side with the later `updated`
    /// (a tie goes to the server's copy).
    LastWriterWins,
    /// A field both sides changed differently is a conflict for the caller to resolve.
    Surface,
}

struct Merge<'a> {
    base: Option<&'a Item>,
    local: &'a Item,
    remote: &'a Item,
    policy: MergePolicy,
    conflicts: Vec<String>,
}

impl Merge<'_> {
    fn pick<T: PartialEq>(&mut self, name: &str, get: &dyn Fn(&Item) -> T) -> T {
        let (local, remote) = (get(self.local), get(self.remote));
        let base = self.base.map(get);
        if local == remote || base.as_ref() == Some(&local) {
            return remote;
        }
        if base.as_ref() == Some(&remote) {
            return local;
        }
        if self.policy == MergePolicy::Surface {
            self.conflicts.push(name.to_string());
            return remote;
        }
        if self.local.updated > self.remote.updated {
            local
        } else {
            remote
        }
    }

    /// An entry of a list, told apart by its id. Without a shared version an entry only one side has stays.
    fn entry<T: PartialEq>(&mut self, name: &str, get: &dyn Fn(&Item) -> Option<T>) -> Option<T> {
        match (self.base, get(self.local), get(self.remote)) {
            (None, Some(one), None) | (None, None, Some(one)) => Some(one),
            _ => self.pick(name, get),
        }
    }

    /// A list merged entry by entry: the server's order first, then what only the local side has.
    fn list<T: PartialEq>(
        &mut self,
        name: &str,
        get: &dyn Fn(&Item) -> Vec<T>,
        id: &dyn Fn(&T) -> &str,
    ) -> Vec<T> {
        if let Some(whole) = self.unchanged(get) {
            return whole;
        }
        let mut out = Vec::new();
        for k in ids(&get(self.local), &get(self.remote), id) {
            let one = |i: &Item| get(i).into_iter().find(|x| id(x) == k);
            out.extend(self.entry(&format!("{name}:{k}"), &one));
        }
        out
    }

    /// The list as it is when the sides agree or only one of them changed it.
    fn unchanged<T: PartialEq>(&self, get: &dyn Fn(&Item) -> Vec<T>) -> Option<Vec<T>> {
        let (local, remote) = (get(self.local), get(self.remote));
        let base = self.base.map(get);
        if local == remote || base.as_ref() == Some(&local) {
            return Some(remote);
        }
        (base.as_ref() == Some(&remote)).then_some(local)
    }

    /// Fields are merged property by property: a toggle or a new name here never brings the old value back over one
    /// that changed there.
    fn fields(&mut self, get: &dyn Fn(&Item) -> Vec<Field>) -> Vec<Field> {
        if let Some(whole) = self.unchanged(get) {
            return whole;
        }
        let mut out = Vec::new();
        for k in ids(&get(self.local), &get(self.remote), &|f| &f.id) {
            let one = |i: &Item| get(i).into_iter().find(|f| f.id == k);
            let name = format!("field:{k}");
            let (Some(local), Some(_)) = (one(self.local), one(self.remote)) else {
                out.extend(self.entry(&name, &one));
                continue;
            };
            let found = self.conflicts.len();
            out.push(Field {
                name: self
                    .pick(&name, &|i| one(i).map(|f| f.name))
                    .unwrap_or_default(),
                kind: self
                    .pick(&name, &|i| one(i).map(|f| f.kind))
                    .unwrap_or(local.kind),
                value: self
                    .pick(&name, &|i| one(i).map(|f| f.value))
                    .unwrap_or_default(),
                requestable: self
                    .pick(&name, &|i| one(i).map(|f| f.requestable))
                    .unwrap_or_default(),
                id: k,
            });
            // One conflict per field, however many of its properties clash.
            self.conflicts.truncate(self.conflicts.len().min(found + 1));
        }
        out
    }

    fn sections(&mut self) -> Vec<Section> {
        if let Some(whole) = self.unchanged(&|i| i.sections.clone()) {
            return whole;
        }
        let mut out = Vec::new();
        for k in ids(&self.local.sections, &self.remote.sections, &|s| &s.id) {
            let one = |i: &Item| i.sections.iter().find(|s| s.id == k).cloned();
            let name = format!("section:{k}");
            if one(self.local).is_none() || one(self.remote).is_none() {
                out.extend(self.entry(&name, &one));
                continue;
            }
            out.push(Section {
                name: self
                    .pick(&name, &|i| one(i).map(|s| s.name))
                    .unwrap_or_default(),
                fields: self.fields(&|i| one(i).map(|s| s.fields).unwrap_or_default()),
                id: k,
            });
        }
        out
    }

    /// The keys this client does not know. The sealed blocks of the entry are no part of the choice: see [`Self::run`].
    fn extra(&mut self) -> Map<String, Value> {
        self.pick("extra", &|i| {
            let mut extra = i.extra.clone();
            extra.remove(SEALED);
            extra
        })
    }

    fn run(mut self) -> (Item, Vec<String>) {
        let mut out = Item {
            v: self.remote.v,
            item_type: self.pick("type", &|i| i.item_type),
            title: self.pick("title", &|i| i.title.clone()),
            fields: self.fields(&|i| i.fields.clone()),
            sections: self.sections(),
            urls: self.list("url", &|i| i.urls.clone(), &|u| u),
            totp: self.pick("totp", &|i| i.totp.clone()),
            notes: self.pick("notes", &|i| i.notes.clone()),
            tags: self.pick("tags", &|i| i.tags.clone()),
            favorite: self.pick("favorite", &|i| i.favorite),
            pinned: self.pick("pinned", &|i| i.pinned),
            archived: self.pick("archived", &|i| i.archived),
            trashed: self.pick("trashed", &|i| i.trashed),
            expires: self.pick("expires", &|i| i.expires.clone()),
            // Entry by entry: one side's whole list would drop a private key or a file added on the other.
            passkeys: self.list("passkey", &|i| i.passkeys.clone(), &|p| &p.credential_id),
            attachments: self.list("attachment", &|i| i.attachments.clone(), &|a| &a.id),
            created: self.local.created.min(self.remote.created),
            updated: self.local.updated.max(self.remote.updated),
            extra: self.extra(),
        };
        // The server's blocks first, then the local ones: a merge never drops one.
        for side in [self.remote, self.local] {
            keep_blocks(&mut out, &blocks(side));
        }
        (out, self.conflicts)
    }
}

/// The ids in two lists: the server's order first, each once.
fn ids<T>(local: &[T], remote: &[T], id: &dyn Fn(&T) -> &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in remote.iter().chain(local) {
        if !out.iter().any(|k| k == id(x)) {
            out.push(id(x).to_string());
        }
    }
    out
}

/// `base` is the last synced copy (None if this device never saw one). Returns the merged item, or the
/// names of the conflicting fields under [`MergePolicy::Surface`].
pub fn merge_items(
    base: Option<&Item>,
    local: &Item,
    remote: &Item,
    policy: MergePolicy,
) -> Result<Item, Vec<String>> {
    let (out, conflicts) = Merge {
        base,
        local,
        remote,
        policy,
        conflicts: Vec::new(),
    }
    .run();
    if conflicts.is_empty() {
        Ok(out)
    } else {
        Err(conflicts)
    }
}
