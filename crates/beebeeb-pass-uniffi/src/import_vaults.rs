//! An import that keeps the source's vaults (Proton Pass): one Beebeeb vault per source vault.
//!
//! A source vault goes into a vault this account OWNS with the same name (trimmed, case-insensitive), else
//! into a new one; a vault shared with the account is never written. Inside each vault the single-vault
//! rules apply (`beebeeb_pass_import::plan`), so a re-run with "Update matching items" adds nothing.
//!
//! Every vault is planned first (under the session lock), then each vault's writes go through the import
//! push queue (`PassSession::push`: paced, 429 waited out, bulk route), the lock released between chunks.

use beebeeb_pass::api::Role;
use beebeeb_pass::entry_guard::keep_entries_out;
use beebeeb_pass::model::{Item, VaultMeta};
use beebeeb_pass::travel::{TRAVEL_MODE, refuse_travelling};
use beebeeb_pass_import::{Action, Existing, Import, Matcher, SOURCE_TAGS};
use serde_json::Value;
use std::sync::Arc;
use uuid::Uuid;

use crate::import_push::{ImportProgress, Job, NoProgress};
use crate::session::ImportPlanCounts;
use crate::session::{Client, Inner, PassSession, live_items, uuid};
use crate::tools::{ImportVaultResult, ImportVaultsOutcome, SkippedItem, parse_import};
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

/// One vault's share of the import, planned and not yet written. Its jobs can land in another vault: an
/// item an earlier import put elsewhere is updated where it sits.
struct Planned {
    name: String,
    vid: Uuid,
    created: bool,
    jobs: Vec<(Uuid, Job)>,
    unchanged: u64,
    identical_in_file: u64,
}

/// The ids of the vaults this account owns.
pub(crate) fn owned_vaults(g: &mut Inner) -> Result<Vec<Uuid>, PassFfiError> {
    let root = Inner::root_in(&g.auth, &g.local)?;
    let listed = block_on(g.client.list_vaults(root))?;
    Ok(listed
        .into_iter()
        .filter(|v| v.role == Role::Owner)
        .map(|v| v.id)
        .collect())
}

/// Matching that skips a vault would add again what is in it. One that did not answer can be asked again; one that does
/// not open here stops no import. `bad` is the second list of [`pool_of`].
pub(crate) fn all_read(bad: &[(Uuid, String)]) -> Result<(), PassFfiError> {
    let no_answer = |e: &str| e.starts_with("network") || e.starts_with("http ");
    if bad.iter().any(|(_, e)| no_answer(e)) {
        return Err(PassFfiError::msg("other_vault_unread"));
    }
    Ok(())
}

/// The matching pool of an import: every item (live and trashed) of `vaults`, each vault's items oldest
/// first. A vault that cannot be read is left out and comes back in the second list with its error.
pub(crate) fn pool_of(
    client: &mut Client,
    vaults: &[Uuid],
) -> (Vec<Existing>, Vec<(Uuid, String)>) {
    let (mut pool, mut bad) = (Vec::new(), Vec::new());
    let mut seen = std::collections::HashSet::new();
    for vid in vaults.iter().filter(|v| seen.insert(**v)) {
        match live_items(client, vid) {
            Ok(items) => pool.extend(items.into_iter().map(|(id, i)| (*vid, id, i))),
            Err(e) => bad.push((*vid, e.to_string())),
        }
    }
    (pool, bad)
}

/// A plan's writes as push jobs `(vault, job)`: adds into `target` (stamped now), updates where the item
/// sits.
pub(crate) fn jobs_of(
    m: &Matcher,
    target: &Uuid,
    plan: &mut beebeeb_pass_import::Plan,
    stamp: i64,
) -> Vec<(Uuid, Job)> {
    let mut jobs = Vec::new();
    for a in std::mem::take(&mut plan.actions) {
        match a {
            Action::Add(mut item) => {
                item.created = stamp;
                item.updated = stamp;
                jobs.push((*target, (Uuid::new_v4(), item, false)));
            }
            Action::Update { id, item } => {
                jobs.push((m.vault_of(&id).unwrap_or(*target), (id, item, true)))
            }
            Action::Unchanged(_) => {}
        }
    }
    jobs
}

/// The items (vault, item) of a plan that are the same already. An import that a lock cut off may have written them
/// without refreshing their shared copies. Asked before [`jobs_of`], which takes the actions.
pub(crate) fn same_in(
    m: &Matcher,
    target: &Uuid,
    plan: &beebeeb_pass_import::Plan,
) -> Vec<(Uuid, Uuid)> {
    plan.actions
        .iter()
        .filter_map(|a| match a {
            Action::Unchanged(id) => Some((m.vault_of(id).unwrap_or(*target), *id)),
            _ => None,
        })
        .collect()
}

/// The vault the first matched item of `plan` sits in (updated or unchanged).
fn held_in(m: &Matcher, plan: &beebeeb_pass_import::Plan) -> Option<Uuid> {
    plan.actions.iter().find_map(|a| match a {
        Action::Update { id, .. } | Action::Unchanged(id) => m.vault_of(id),
        Action::Add(_) => None,
    })
}

/// Jobs grouped per vault, in first-seen order (each group is one push).
pub(crate) fn per_vault(jobs: Vec<(Uuid, Job)>) -> Vec<(Uuid, Vec<Job>)> {
    let mut out: Vec<(Uuid, Vec<Job>)> = Vec::new();
    for (v, j) in jobs {
        match out.iter_mut().find(|(o, _)| *o == v) {
            Some(g) => g.1.push(j),
            None => out.push((v, vec![j])),
        }
    }
    out
}

/// Takes the Beebeeb Pass entry out of `import` when it may not go into `vault` (`entry_guard::keep_entries_out`), and
/// gives the lines that say so.
pub(crate) fn leave_key_entry(
    g: &mut Inner,
    vault: &Uuid,
    import: &mut Import,
) -> Result<Vec<SkippedItem>, PassFfiError> {
    let entries: Vec<Item> = import.key_entries().cloned().collect();
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let auth = (!g.is_local()).then_some(&g.auth);
    let root = Inner::root_in(&g.auth, &g.local)?;
    let why = block_on(keep_entries_out(auth, &mut g.client, root, vault, &entries));
    let left = import.leave_key_entries(&why);
    Ok(left
        .into_iter()
        .map(|s| SkippedItem {
            label: s.label,
            reason: s.reason,
            kept: s.kept,
        })
        .collect())
}

/// Reports one vault's push progress as progress over the whole import.
pub(crate) struct Offset {
    pub(crate) inner: Arc<dyn ImportProgress>,
    pub(crate) base: u64,
    pub(crate) total: u64,
}

impl ImportProgress for Offset {
    fn on_progress(&self, saved: u64, _: u64, waiting_secs: u64) {
        self.inner
            .on_progress(self.base + saved, self.total, waiting_secs);
    }
}

#[uniffi::export]
impl PassSession {
    /// Writes an import keeping the source's vaults. Each source vault goes into an owned vault of the same
    /// name (trimmed, case-insensitive) or a new one (`vault-N` colour, no icon); a vault shared with this
    /// account is never written. Items outside a source vault (and every item of a source without vaults) go
    /// to `fallback_vault_id`. In each vault `update_matching` works as in `import_commit_mode`, and the tag
    /// naming the item's source vault is dropped (the vault carries it). One failing item does not stop the
    /// rest. Works on the offline vault too. When a new vault is needed in an account, it fails with `travel_mode`, nothing
    /// written, while travel mode is on, and with the failure when that is not known. With `update_matching` it fails with
    /// `other_vault_unread`, nothing written, when an owned vault gave no answer.
    pub fn import_commit_into_vaults(
        &self,
        fallback_vault_id: String,
        format: String,
        data: Vec<u8>,
        password: Option<String>,
        update_matching: bool,
    ) -> Result<ImportVaultsOutcome, PassFfiError> {
        self.import_commit_into_vaults_progress(
            fallback_vault_id,
            format,
            data,
            password,
            update_matching,
            Arc::new(NoProgress),
        )
    }

    /// `import_commit_into_vaults` with progress over the whole import (saved / total writes, and the
    /// seconds the server asked to wait). Items the server kept refusing come back as `pending`, not failed.
    pub fn import_commit_into_vaults_progress(
        &self,
        fallback_vault_id: String,
        format: String,
        data: Vec<u8>,
        password: Option<String>,
        update_matching: bool,
        progress: Arc<dyn ImportProgress>,
    ) -> Result<ImportVaultsOutcome, PassFfiError> {
        let fallback = uuid(&fallback_vault_id)?;
        let stamp = now_ms();
        let mut import = parse_import(&format, &data, stamp, password)?;
        let mut guard = self.g();
        let g = &mut *guard;
        let locks = g.locks;
        // The entry is only in a file without source vaults, so `fallback` is where it would go.
        let left = leave_key_entry(g, &fallback, &mut import)?;
        let mut out = ImportVaultsOutcome {
            vaults: Vec::new(),
            failed: left
                .iter()
                .map(|s| format!("{}: {}", s.label, s.reason))
                .collect(),
            pending: Vec::new(),
            identical_in_file: 0,
            duplicates_found: 0,
        };
        let (routes, owned, mut used) = route(g, fallback, import)?;
        // Matching looks in every vault this account owns (target vaults first), so items an earlier import
        // put in another vault (an earlier build wrote one vault) are updated, not added again.
        let mut look: Vec<Uuid> = routes
            .iter()
            .filter(|r| !r.created)
            .map(|r| r.vid)
            .collect();
        if update_matching {
            look.extend(owned);
        }
        let (pool, bad) = pool_of(&mut g.client, &look);
        if update_matching {
            all_read(&bad)?;
        }
        let mut m = Matcher::new(pool);
        let mut planned: Vec<Planned> = Vec::new();
        // What is updated or already the same: its shared copies are refreshed at the end.
        let mut changed: Vec<(Uuid, Uuid)> = Vec::new();
        // Travel mode hides a new vault at once, and nothing can be written into it. Asked once, before the first one.
        let mut may_make = g.is_local();
        for r in routes {
            if let Some((_, e)) = bad.iter().find(|(v, _)| *v == r.vid) {
                out.failed
                    .extend(r.items.iter().map(|i| format!("{}: {e}", i.title)));
                continue;
            }
            let mut plan = m.plan(&r.vid, &r.items, update_matching, stamp);
            let held = held_in(&m, &plan);
            changed.extend(same_in(&m, &r.vid, &plan));
            let mut jobs = jobs_of(&m, &r.vid, &mut plan, stamp);
            let (mut vid, mut created) = (r.vid, r.created);
            if r.created {
                // A new vault is made only when an item goes into it: when every item matched one an earlier
                // import put elsewhere, the result names the vault those items sit in.
                if jobs.iter().any(|(v, _)| *v == r.vid) {
                    if !may_make {
                        block_on(refuse_travelling(&g.auth, TRAVEL_MODE))
                            .map_err(crate::key_entry::ffi_err)?;
                        may_make = true;
                    }
                    match make_vault(g, &r.name, &mut used) {
                        Ok(id) => {
                            for (v, _) in jobs.iter_mut().filter(|(v, _)| *v == r.vid) {
                                *v = id;
                            }
                            vid = id;
                        }
                        Err(e) => {
                            let (lost, kept): (Vec<_>, Vec<_>) =
                                jobs.into_iter().partition(|(v, _)| *v == r.vid);
                            out.failed.extend(
                                lost.iter()
                                    .map(|(_, (_, i, _))| format!("{}: {e}", i.title)),
                            );
                            jobs = kept;
                            created = false;
                            vid = jobs.first().map_or(fallback, |(v, _)| *v);
                        }
                    }
                } else {
                    created = false;
                    vid = held.unwrap_or(fallback);
                }
            }
            planned.push(Planned {
                jobs,
                name: r.name,
                vid,
                created,
                unchanged: plan.unchanged as u64,
                identical_in_file: plan.identical_in_file as u64,
            });
        }
        out.duplicates_found = m.duplicates_found() as u64;
        // The writes run without the session lock held across waits (`push` takes it per chunk).
        drop(guard);
        let total: u64 = planned.iter().map(|p| p.jobs.len() as u64).sum();
        let mut base = 0u64;
        for p in planned {
            let (mut imported, mut updated) = (0u64, 0u64);
            for (vid, jobs) in per_vault(p.jobs) {
                let n = jobs.len() as u64;
                let step: Arc<dyn ImportProgress> = Arc::new(Offset {
                    inner: progress.clone(),
                    base,
                    total,
                });
                let pushed = self.push(&vid, jobs, locks, &step);
                changed.extend(pushed.updated.iter().map(|id| (vid, *id)));
                base += n;
                imported += pushed.done.iter().filter(|u| !**u).count() as u64;
                updated += pushed.done.iter().filter(|u| **u).count() as u64;
                out.failed.extend(
                    pushed
                        .failed
                        .into_iter()
                        .map(|s| format!("{}: {}", s.label, s.reason)),
                );
                out.pending.extend(
                    pushed
                        .pending
                        .into_iter()
                        .map(|s| format!("{}: {}", s.label, s.reason)),
                );
            }
            out.identical_in_file += p.identical_in_file;
            out.vaults.push(ImportVaultResult {
                name: p.name,
                vault_id: p.vid.to_string(),
                created: p.created,
                imported,
                updated,
                unchanged: p.unchanged,
            });
        }
        self.refresh_shared(&changed, locks);
        Ok(out)
    }

    /// What `import_commit_into_vaults_progress` would do with "Update matching items" on, over every vault
    /// it would write (a vault it would create counts as empty). `existing` is the live items of the vaults
    /// it looks in (every owned vault). Writes nothing, creates no vault.
    /// `other_vault_unread` when one of them gave no answer.
    pub fn import_plan_into_vaults(
        &self,
        fallback_vault_id: String,
        format: String,
        data: Vec<u8>,
        password: Option<String>,
    ) -> Result<ImportPlanCounts, PassFfiError> {
        let fallback = uuid(&fallback_vault_id)?;
        let stamp = now_ms();
        let import = parse_import(&format, &data, stamp, password)?;
        let mut guard = self.g();
        let g = &mut *guard;
        let (routes, owned, _) = route(g, fallback, import)?;
        let mut look: Vec<Uuid> = routes
            .iter()
            .filter(|r| !r.created)
            .map(|r| r.vid)
            .collect();
        look.extend(owned);
        let (pool, bad) = pool_of(&mut g.client, &look);
        all_read(&bad)?;
        let existing = pool.iter().filter(|(_, _, i)| i.trashed.is_none()).count() as u64;
        let mut m = Matcher::new(pool);
        let mut c = ImportPlanCounts {
            existing,
            updated: 0,
            added: 0,
            unchanged: 0,
            duplicates_found: 0,
            identical_in_file: 0,
        };
        for r in routes {
            let p = m.plan(&r.vid, &r.items, true, stamp);
            c.updated += p.updated as u64;
            c.added += p.added as u64;
            c.unchanged += p.unchanged as u64;
            c.identical_in_file += p.identical_in_file as u64;
        }
        c.duplicates_found = m.duplicates_found() as u64;
        Ok(c)
    }
}

/// One source vault's items and the Beebeeb vault they go to.
struct Route {
    name: String,
    vid: Uuid,
    created: bool,
    items: Vec<Item>,
}

/// Routes, the owned vault ids, the colours in use.
type Routed = (Vec<Route>, Vec<Uuid>, Vec<String>);

/// Where each source vault goes: an owned vault of the same name (trimmed, case-insensitive), else a new
/// one (`created`, a placeholder id until [`make_vault`] makes it), items outside a source vault to
/// `fallback`. Also returns the ids of the vaults the account owns and the colours in use.
fn route(g: &mut Inner, fallback: Uuid, import: Import) -> Result<Routed, PassFfiError> {
    let root = Inner::root_in(&g.auth, &g.local)?;
    let listed = block_on(g.client.list_vaults_live(root))?;
    let used: Vec<String> = listed.iter().map(|v| v.color.clone()).collect();
    let mut owned: Vec<(Uuid, String)> = listed
        .iter()
        .filter(|v| v.role == Role::Owner)
        .map(|v| (v.id, v.name.clone()))
        .collect();
    let owned_ids: Vec<Uuid> = owned.iter().map(|(id, _)| *id).collect();
    let fallback_name = listed
        .iter()
        .find(|v| v.id == fallback)
        .map(|v| v.name.clone())
        .unwrap_or_default();
    let mut out = Vec::new();
    for (src, items) in groups(import) {
        let (vid, name, created) = match src {
            None => (fallback, fallback_name.clone(), false),
            Some(src) => match owned.iter().find(|(_, n)| norm(n) == norm(&src)) {
                Some((id, n)) => (*id, n.clone(), !owned_ids.contains(id)),
                None => {
                    let id = Uuid::new_v4();
                    owned.push((id, src.clone()));
                    (id, src, true)
                }
            },
        };
        out.push(Route {
            name,
            vid,
            created,
            items,
        });
    }
    Ok((out, owned_ids, used))
}

/// Makes the vault `name` (next free `vault-N` colour, no icon).
fn make_vault(g: &mut Inner, name: &str, used: &mut Vec<String>) -> Result<Uuid, PassFfiError> {
    let root = Inner::root_in(&g.auth, &g.local)?;
    let color = next_color(used);
    let meta = VaultMeta {
        name: name.to_string(),
        icon: String::new(),
        color: color.clone(),
    };
    let (id, _) = block_on(g.client.create_new_vault(root, &meta))?;
    used.push(color);
    Ok(id)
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

    #[test]
    fn only_a_vault_that_gave_no_answer_stops_the_matching() {
        let bad = |why: &str| all_read(&[(Uuid::new_v4(), why.into())]);
        assert!(all_read(&[]).is_ok());
        assert!(bad("decryption failed").is_ok());
        for why in ["network: timed out", "http 503: "] {
            assert_eq!(bad(why).unwrap_err().to_string(), "other_vault_unread");
        }
    }
}
