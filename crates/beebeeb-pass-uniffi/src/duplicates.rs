//! Find duplicates (Settings > Find duplicates): grouping and the merge run in \`beebeeb_pass::duplicates\`, on the
//! decrypted items of this device. Only the normal edit (the kept item) and trash (the others) writes reach the server.

use std::collections::HashSet;

use beebeeb_pass::cache::PassCache;
use beebeeb_pass::duplicates as core;
use beebeeb_pass::model::Item;
use uuid::Uuid;

use crate::session::{live_items, uuid, PassSession};
use crate::tools::SkippedItem;
use crate::{block_on, now_ms, PassFfiError};

type R<T> = Result<T, PassFfiError>;

/// One item of a duplicate group, without its secrets.
#[derive(uniffi::Record, Debug, Clone)]
pub struct DuplicateItemFfi {
    pub item_id: String,
    pub title: String,
    /// The username (or email) of a login; empty for other types.
    pub username: String,
    /// The websites' hosts, in the item's order.
    pub websites: Vec<String>,
    /// Unix ms.
    pub updated: i64,
    pub created: i64,
    pub has_attachments: bool,
    /// Its secrets (password, one-time code, card number, PIN...) are those of the group's first item.
    pub same_secrets: bool,
}

/// One group of duplicates in one vault: the suggested item to keep first (the one with attachments, else the most
/// recently edited), then the others, newest first.
#[derive(uniffi::Record, Debug, Clone)]
pub struct DuplicateGroupFfi {
    pub vault_id: String,
    /// The item type's wire name (login, note, card, identity).
    pub item_type: String,
    /// Every item has the same secrets: "Merge all exact" merges it.
    pub exact: bool,
    pub items: Vec<DuplicateItemFfi>,
}

/// An item a merge moved to the trash, at the revision the trash wrote (what Undo restores at).
#[derive(uniffi::Record, Debug, Clone)]
pub struct DuplicateTrashed {
    pub item_id: String,
    pub revision: u64,
}

/// What one merge did. Keep it for Undo ([\`PassSession::duplicates_undo\`]).
#[derive(uniffi::Record, Debug)]
pub struct DuplicateMergeOutcome {
    pub vault_id: String,
    pub kept_id: String,
    /// The revision the merged kept item was saved at.
    pub kept_revision: u64,
    /// The kept item as it was before the merge (item JSON), for Undo.
    pub kept_before_json: String,
    pub trashed: Vec<DuplicateTrashed>,
    /// Others that could not be moved to the trash (they stay as they were; their values are in the kept item too).
    pub failed: Vec<SkippedItem>,
}

#[derive(uniffi::Record, Debug)]
pub struct DuplicateUndoOutcome {
    pub restored: u64,
    /// The kept item is back as it was before the merge (false when it changed since; then it keeps the merged values).
    pub kept_reverted: bool,
    pub failed: Vec<SkippedItem>,
}

fn username(it: &Item) -> String {
    if it.item_type != beebeeb_pass::model::ItemType::Login {
        return String::new();
    }
    ["username", "email"]
        .iter()
        .find_map(|n| {
            it.fields
                .iter()
                .find(|f| f.name.trim().eq_ignore_ascii_case(n) && !f.value.trim().is_empty())
                .map(|f| f.value.trim().to_string())
        })
        .unwrap_or_default()
}

fn hosts(it: &Item) -> Vec<String> {
    let mut seen = HashSet::new();
    it.urls
        .iter()
        .filter_map(|u| core::host_key(u))
        .filter(|h| seen.insert(h.clone()))
        .collect()
}

fn secrets_of(it: &Item) -> (Vec<(String, String)>, Option<String>) {
    use beebeeb_pass::model::FieldKind::*;
    let mut v: Vec<(String, String)> = it
        .fields
        .iter()
        .chain(it.sections.iter().flat_map(|s| s.fields.iter()))
        .filter(|f| matches!(f.kind, Hidden | Pin | Otp | SshPrivate) && !f.value.trim().is_empty())
        .map(|f| (f.name.trim().to_lowercase(), f.value.clone()))
        .collect();
    v.sort();
    (v, it.totp.clone().filter(|t| !t.trim().is_empty()))
}

fn label(it: &Item) -> String {
    if it.title.trim().is_empty() {
        "Untitled".into()
    } else {
        it.title.clone()
    }
}

#[uniffi::export]
impl PassSession {
    /// Syncs each vault, then its duplicate groups (each vault on its own; never across vaults). The Beebeeb Pass entry
    /// and trashed items are never in a group.
    pub fn duplicates_scan(&self, vault_ids: Vec<String>) -> R<Vec<DuplicateGroupFfi>> {
        let mut out = Vec::new();
        let mut g = self.g();
        for v in &vault_ids {
            let vid = uuid(v)?;
            let items = live_items(&mut g.client, &vid)?;
            for grp in core::find_duplicates(&vid, &items) {
                let get = |id: &Uuid| items.iter().find(|(i, _)| i == id).map(|(_, it)| it);
                let first = get(&grp.keep()).map(secrets_of);
                let members = grp
                    .item_ids
                    .iter()
                    .filter_map(|id| get(id).map(|it| (id, it)))
                    .map(|(id, it)| DuplicateItemFfi {
                        item_id: id.to_string(),
                        title: it.title.clone(),
                        username: username(it),
                        websites: hosts(it),
                        updated: it.updated,
                        created: it.created,
                        has_attachments: !it.attachments.is_empty(),
                        same_secrets: first.as_ref() == Some(&secrets_of(it)),
                    })
                    .collect();
                out.push(DuplicateGroupFfi {
                    vault_id: v.clone(),
                    item_type: grp.item_type.name(),
                    exact: grp.exact,
                    items: members,
                });
            }
        }
        Ok(out)
    }

    /// Folds \`other_ids\` into \`keep_id\` (no value lost: see \`beebeeb_pass::duplicates\`), saves the kept item, then moves
    /// the others to the trash (restorable). All in one vault. The kept item is saved first, so a failure before the
    /// trash loses nothing. Refused: the key entry, items that are not one group, an other holding attachments.
    pub fn duplicates_merge(
        &self,
        vault_id: String,
        keep_id: String,
        other_ids: Vec<String>,
    ) -> R<DuplicateMergeOutcome> {
        let vid = uuid(&vault_id)?;
        let keep = uuid(&keep_id)?;
        let mut others: Vec<Uuid> = Vec::new();
        for o in &other_ids {
            let o = uuid(o)?;
            if o != keep && !others.contains(&o) {
                others.push(o);
            }
        }
        let mut g = self.g();
        block_on(g.client.pull(&vid))?;
        let cached = |g: &crate::session::Inner, id: &Uuid| -> R<Item> {
            g.client
                .cache()
                .get_item(&vid, id)
                .map_err(PassFfiError::msg)?
                .map(|c| c.item)
                .ok_or_else(|| PassFfiError::msg("item_not_found"))
        };
        let before = cached(&g, &keep)?;
        if before.trashed.is_some() {
            return Err(PassFfiError::msg("item_in_trash"));
        }
        // Others already in the trash (another device merged them) are left out.
        let mut items = Vec::new();
        for o in &others {
            let it = cached(&g, o)?;
            if it.trashed.is_none() {
                items.push((*o, it));
            }
        }
        let refs: Vec<&Item> = items.iter().map(|(_, it)| it).collect();
        let merged = core::merge_duplicates(&before, &refs, now_ms())?;
        let saved = block_on(g.client.save_item(&vid, &keep, merged))?;
        let mut trashed = Vec::new();
        let mut failed = Vec::new();
        for (id, it) in &items {
            // The revision as the cache has it now (the save may have pulled).
            let rev = g
                .client
                .cache()
                .get_item(&vid, id)
                .map_err(PassFfiError::msg)?
                .map(|c| c.revision)
                .unwrap_or(0);
            match block_on(g.client.trash_item(&vid, id, rev, now_ms())) {
                Ok(revision) => trashed.push(DuplicateTrashed {
                    item_id: id.to_string(),
                    revision,
                }),
                Err(e) => failed.push(SkippedItem {
                    label: label(it),
                    reason: PassFfiError::from(e).to_string(),
                    kept: false,
                }),
            }
        }
        Ok(DuplicateMergeOutcome {
            vault_id,
            kept_id: keep_id,
            kept_revision: saved.revision,
            kept_before_json: serde_json::to_string(&before)
                .map_err(|_| PassFfiError::msg("json encode failed"))?,
            trashed,
            failed,
        })
    }

    /// Undoes a merge: takes the trashed items out of the trash and, when the kept item is still at the revision the
    /// merge wrote, puts it back as it was before.
    pub fn duplicates_undo(&self, outcome: DuplicateMergeOutcome) -> R<DuplicateUndoOutcome> {
        let vid = uuid(&outcome.vault_id)?;
        let keep = uuid(&outcome.kept_id)?;
        let mut g = self.g();
        block_on(g.client.pull(&vid))?;
        let mut restored = 0;
        let mut failed = Vec::new();
        for t in &outcome.trashed {
            let id = uuid(&t.item_id)?;
            let cur = g
                .client
                .cache()
                .get_item(&vid, &id)
                .map_err(PassFfiError::msg)?;
            let Some(cur) = cur else {
                failed.push(SkippedItem {
                    label: t.item_id.clone(),
                    reason: "item_not_found".into(),
                    kept: false,
                });
                continue;
            };
            match block_on(g.client.restore_item(&vid, &id, cur.revision)) {
                Ok(_) => restored += 1,
                Err(e) => failed.push(SkippedItem {
                    label: label(&cur.item),
                    reason: PassFfiError::from(e).to_string(),
                    kept: false,
                }),
            }
        }
        let mut kept_reverted = false;
        let at = g
            .client
            .cache()
            .get_item(&vid, &keep)
            .map_err(PassFfiError::msg)?
            .map(|c| c.revision);
        if at == Some(outcome.kept_revision) {
            let mut before: Item = serde_json::from_str(&outcome.kept_before_json)
                .map_err(|_| PassFfiError::msg("bad item json"))?;
            before.updated = now_ms();
            block_on(g.client.save_item(&vid, &keep, before))?;
            kept_reverted = true;
        }
        Ok(DuplicateUndoOutcome {
            restored,
            kept_reverted,
            failed,
        })
    }
}
