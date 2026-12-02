//! An import that keeps the source's vaults (Proton Pass): one Beebeeb vault per source vault.
//!
//! A source vault goes into a vault this account OWNS with the same name (trimmed, case-insensitive), else
//! into a new one; a vault shared with the account is never written. Inside each vault the single-vault
//! rules apply (`beebeeb_pass_import::plan`), so a re-run with "Update matching items" adds nothing.

use beebeeb_pass::api::Role;
use beebeeb_pass::model::{Item, VaultMeta};
use beebeeb_pass_import::{Action, Import, SOURCE_TAGS};
use serde_json::Value;
use uuid::Uuid;

use crate::session::{Client, Inner, PassSession, live_items, uuid, write_batched};
use crate::tools::{ImportVaultResult, ImportVaultsOutcome, parse_import};
use crate::{PassFfiError, block_on, now_ms};

/// The colour tokens every client knows (`vault-1` .. `vault-8`).
const COLORS: usize = 8;

fn norm(s: &str) -> String {
    s.trim().to_lowercase()
}

/// The first `vault-N` no vault uses yet; when all are taken, round the list again.
fn next_color(used: &[String]) -> String {
    (1..=COLORS)
        .map(|i| format!("vault-{i}"))
        .find(|c| !used.contains(c))
        .unwrap_or_else(|| format!("vault-{}", used.len() % COLORS + 1))
}

/// The vault now carries the source vault's name: drop that tag, also from the record of the import's tags
/// (so a later "Update matching items" run sees the same item and keeps tags the user added).
fn untag(item: &mut Item, vault: &str) {
    item.tags.retain(|t| t != vault);
    if let Some(Value::Array(a)) = item.extra.get_mut(SOURCE_TAGS) {
        a.retain(|t| t.as_str() != Some(vault));
    }
}

/// Items per source vault in file order, one group per name (trimmed, case-insensitive); `None` collects
/// the items outside any source vault. Every item lands in exactly one group.
fn groups(import: Import) -> Vec<(Option<String>, Vec<Item>)> {
    let mut out: Vec<(Option<String>, Vec<Item>)> = Vec::new();
    let vaults = import.item_vaults;
    for (i, mut item) in import.items.into_iter().enumerate() {
        let src = vaults.get(i).cloned().flatten();
        if let Some(name) = &src {
            untag(&mut item, name);
        }
        let key = src.as_deref().map(norm);
        match out.iter_mut().find(|(n, _)| n.as_deref().map(norm) == key) {
            Some(g) => g.1.push(item),
            None => out.push((src, vec![item])),
        }
    }
    out
}

/// Plans and writes `items` into `vid` as `import_commit_mode` does. Returns (imported, updated, unchanged).
fn commit_into(
    client: &mut Client,
    vid: &Uuid,
    items: Vec<Item>,
    update_matching: bool,
    stamp: i64,
    failed: &mut Vec<String>,
) -> (u64, u64, u64) {
    let existing = match live_items(client, vid) {
        Ok(e) => e,
        Err(e) => {
            failed.extend(items.iter().map(|i| format!("{}: {e}", i.title)));
            return (0, 0, 0);
        }
    };
    let part = Import {
        items,
        preview: Default::default(),
        item_vaults: Vec::new(),
    };
    let plan = beebeeb_pass_import::plan(&existing, &part, update_matching, stamp);
    let mut jobs = Vec::new();
    for a in plan.actions {
        match a {
            Action::Add(mut item) => {
                item.created = stamp;
                item.updated = stamp;
                jobs.push((Uuid::new_v4(), item, false));
            }
            Action::Update { id, item } => jobs.push((id, item, true)),
            Action::Unchanged(_) => {}
        }
    }
    let (done, bad) = write_batched(client, vid, jobs);
    failed.extend(
        bad.into_iter()
            .map(|s| format!("{}: {}", s.label, s.reason)),
    );
    (
        done.iter().filter(|u| !**u).count() as u64,
        done.iter().filter(|u| **u).count() as u64,
        plan.unchanged as u64,
    )
}

#[uniffi::export]
impl PassSession {
    /// Writes an import keeping the source's vaults. Each source vault goes into an owned vault of the same
    /// name (trimmed, case-insensitive) or a new one (`vault-N` colour, no icon); a vault shared with this
    /// account is never written. Items outside a source vault (and every item of a source without vaults) go
    /// to `fallback_vault_id`. In each vault `update_matching` works as in `import_commit_mode`, and the tag
    /// naming the item's source vault is dropped (the vault carries it). One failing item does not stop the
    /// rest. Works on the offline vault too.
    pub fn import_commit_into_vaults(
        &self,
        fallback_vault_id: String,
        format: String,
        data: Vec<u8>,
        password: Option<String>,
        update_matching: bool,
    ) -> Result<ImportVaultsOutcome, PassFfiError> {
        let fallback = uuid(&fallback_vault_id)?;
        let stamp = now_ms();
        let import = parse_import(&format, &data, stamp, password)?;
        let mut g = self.g();
        let g = &mut *g;
        let root = Inner::root_in(&g.auth, &g.local)?;
        let listed = block_on(g.client.list_vaults(root))?;
        let mut used: Vec<String> = listed.iter().map(|v| v.color.clone()).collect();
        let mut owned: Vec<(Uuid, String)> = listed
            .iter()
            .filter(|v| v.role == Role::Owner)
            .map(|v| (v.id, v.name.clone()))
            .collect();
        let fallback_name = listed
            .iter()
            .find(|v| v.id == fallback)
            .map(|v| v.name.clone())
            .unwrap_or_default();
        let mut out = ImportVaultsOutcome {
            vaults: Vec::new(),
            failed: Vec::new(),
        };
        for (src, items) in groups(import) {
            let (vid, name, created) = match src {
                None => (fallback, fallback_name.clone(), false),
                Some(src) => match owned.iter().find(|(_, n)| norm(n) == norm(&src)) {
                    Some((id, n)) => (*id, n.clone(), false),
                    None => {
                        let color = next_color(&used);
                        let meta = VaultMeta {
                            name: src.clone(),
                            icon: String::new(),
                            color: color.clone(),
                        };
                        match block_on(g.client.create_new_vault(root, &meta)) {
                            Ok((id, _)) => {
                                used.push(color);
                                owned.push((id, src.clone()));
                                (id, src, true)
                            }
                            Err(e) => {
                                out.failed
                                    .extend(items.iter().map(|i| format!("{}: {e}", i.title)));
                                continue;
                            }
                        }
                    }
                },
            };
            let (imported, updated, unchanged) = commit_into(
                &mut g.client,
                &vid,
                items,
                update_matching,
                stamp,
                &mut out.failed,
            );
            out.vaults.push(ImportVaultResult {
                name,
                vault_id: vid.to_string(),
                created,
                imported,
                updated,
                unchanged,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_fill_the_free_tokens_then_round_again() {
        assert_eq!(next_color(&[]), "vault-1");
        assert_eq!(next_color(&["vault-1".into(), String::new()]), "vault-2");
        let all: Vec<String> = (1..=8).map(|i| format!("vault-{i}")).collect();
        assert_eq!(next_color(&all), "vault-1");
    }
}
