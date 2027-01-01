//! The health jobs and what the summary says about a report. The checks are `beebeeb_pass::health`; only a
//! five-character hash prefix of each distinct password leaves the device, and only while "Check for breaches" is on.

use beebeeb_pass::entry_guard::is_protected;
use beebeeb_pass::health::{
    Flag, HealthReport, LOOKUPS_IN_FLIGHT, collect_items, health_report_for_items_parallel,
    local_report as crate_local_report, lock_epoch, strength,
};
use beebeeb_pass::model::{FieldKind, Item, ItemType};

use crate::net::Net;
#[cfg(test)]
use crate::net::block_on;

use super::*;

/// The kinds of finding the summary lists, in the board's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Weak,
    Reused,
    Old,
    Missing2fa,
    Http,
    Breached,
}

impl Kind {
    /// What local mode checks: no network, so no breach, http or two-factor findings.
    pub const LOCAL: [Kind; 3] = [Kind::Weak, Kind::Reused, Kind::Old];

    pub const TO_FIX: [Kind; 5] = [
        Kind::Weak,
        Kind::Reused,
        Kind::Old,
        Kind::Missing2fa,
        Kind::Http,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Kind::Weak => "Weak passwords",
            Kind::Reused => "Reused passwords",
            Kind::Old => "Not changed in a year",
            Kind::Missing2fa => "Two-factor sites, no code saved",
            Kind::Http => "Sites without https",
            Kind::Breached => "Found in breaches",
        }
    }

    pub fn explain(self, n: usize) -> String {
        match self {
            Kind::Weak => {
                "These passwords are easy to guess. Change them to something long and random."
                    .to_string()
            }
            Kind::Reused if n == 2 => {
                "These two items use the same password. If one site leaks it, both are open."
                    .to_string()
            }
            Kind::Reused => format!(
                "These {n} items use the same password. If one site leaks it, all of them are open."
            ),
            Kind::Old => "These passwords haven't changed in over a year.".to_string(),
            Kind::Missing2fa => {
                "These sites offer two-factor authentication, but no one-time code is saved here."
                    .to_string()
            }
            Kind::Http => {
                "These sites load without https. Anyone on the network can read what you send."
                    .to_string()
            }
            Kind::Breached => {
                "These passwords appear in a public breach list. Change them now.".to_string()
            }
        }
    }
}

/// The items a finding points at: (vault, item). Reused groups are flattened.
pub fn flagged(r: &HealthReport, kind: Kind) -> Vec<(Uuid, Uuid)> {
    let flat =
        |v: &[beebeeb_pass::health::Flag]| v.iter().map(|f| (f.vault_id, f.item_id)).collect();
    match kind {
        Kind::Weak => flat(&r.weak),
        Kind::Reused => r
            .reused
            .iter()
            .flatten()
            .map(|f| (f.vault_id, f.item_id))
            .collect(),
        Kind::Old => flat(&r.old),
        Kind::Missing2fa => flat(&r.missing_2fa),
        Kind::Http => flat(&r.http),
        Kind::Breached => flat(&r.breached),
    }
}

/// The number of items with at least one finding, each counted once.
fn findings_count(r: &HealthReport) -> usize {
    let mut seen = std::collections::HashSet::new();
    for kind in Kind::TO_FIX.into_iter().chain([Kind::Breached]) {
        seen.extend(flagged(r, kind));
    }
    seen.len()
}

/// How many items have something to look at.
pub fn to_look(r: &HealthReport) -> usize {
    findings_count(r)
}

/// How healthy the vault is, 0..=100: the share of items with nothing flagged. With a finding it is 99 at most.
pub fn score(r: &HealthReport, total_items: usize) -> u8 {
    if total_items == 0 {
        return 100;
    }
    let bad = findings_count(r).min(total_items);
    let pct =
        u8::try_from(((total_items - bad) * 100 + total_items / 2) / total_items).unwrap_or(100);
    if bad == 0 { pct } else { pct.min(99) }
}

pub fn verdict(score: u8) -> &'static str {
    match score {
        100 => "Healthy",
        70..=99 => "Mostly healthy",
        40..=69 => "Needs attention",
        _ => "At risk",
    }
}

const YEAR_MS: i64 = 365 * 24 * 3600 * 1000;

/// Strength, reuse and age over the items in memory: the checks that need no network. The breach lookup, the
/// http and the two-factor checks are account-side and are left out.
pub fn local_report(vault_id: Uuid, items: &[(Uuid, Item)], now_ms: i64) -> HealthReport {
    let mut r = HealthReport::default();
    let mut by_pw: std::collections::BTreeMap<&str, Vec<Flag>> = Default::default();
    // The key entry is not checked, as in the online report.
    let checked = |i: &Item| i.trashed.is_none() && !is_protected(i);
    for (id, item) in items.iter().filter(|(_, i)| checked(i)) {
        let flag = Flag {
            vault_id,
            item_id: *id,
        };
        if let Some(pw) = password_of(item) {
            if strength(pw).score < 3 {
                r.weak.push(flag.clone());
            }
            by_pw.entry(pw).or_default().push(flag.clone());
        }
        if now_ms.saturating_sub(item.updated) > YEAR_MS {
            r.old.push(flag);
        }
    }
    r.reused = by_pw.into_values().filter(|g| g.len() > 1).collect();
    r
}

/// The account's items copied out of the session lock, with the driver and lock epoch for the breach lookups.
pub struct Items {
    pub net: Net,
    pub items: Vec<(Uuid, Uuid, Item)>,
    pub epoch: u64,
}

/// The lists of a local vault: the open vault in memory, never the network.
pub fn local_lists(s: &Shared, now_ms: i64) -> Result<HealthReport, Fail> {
    let sess = lock(s);
    let (open, _) = sess.current(true).map_err(|e| fail(&e))?;
    Ok(local_report(open.vault_id, &open.items, now_ms))
}

/// Copy the account's items out while holding the session lock, then let the lock go. `lock_epoch` is read
/// before the copy, so a lock during the later lookups shows.
pub fn collect(s: &Shared, vaults: &[Uuid]) -> Result<Items, Fail> {
    lock(s).with_parts(|auth, client| {
        let epoch = lock_epoch();
        let items = collect_items(client.cache(), vaults).map_err(|e| fail(&e))?;
        Ok(Items {
            net: auth.driver().clone(),
            items,
            epoch,
        })
    })
}

/// The lists that need no network over the collected account items.
pub fn lists(items: &Items, now_ms: i64) -> HealthReport {
    crate_local_report(&items.items, now_ms)
}

/// The breach lookups over the collected account items, outside the session lock. None when locked meanwhile.
pub fn breaches(items: &Items, now_ms: i64) -> Option<HealthReport> {
    health_report_for_items_parallel(
        &items.net,
        &items.items,
        now_ms,
        items.epoch,
        LOOKUPS_IN_FLIGHT,
    )
}

fn password_of(item: &Item) -> Option<&str> {
    let f = item
        .fields
        .iter()
        .find(|f| f.kind == FieldKind::Hidden && f.name.eq_ignore_ascii_case("password"))
        .or_else(|| {
            (item.item_type == ItemType::Password)
                .then(|| item.fields.iter().find(|f| f.kind == FieldKind::Hidden))
                .flatten()
        })?;
    (!f.value.is_empty()).then_some(f.value.as_str())
}

/// Run the report over the vaults in the session's cache. In local mode it reads the open vault and never
/// touches the network.
#[cfg(test)]
pub fn run(s: &Shared, vaults: Vec<Uuid>, now_ms: i64) -> Result<HealthReport, Fail> {
    {
        let sess = lock(s);
        if sess.is_local() {
            let (open, _) = sess.current(true).map_err(|e| fail(&e))?;
            return Ok(local_report(open.vault_id, &open.items, now_ms));
        }
    }
    lock(s)
        .with_parts(|auth, client| block_on(beebeeb_pass::health::health_report(auth, client, &vaults, now_ms)))
        .map_err(|e| fail(&e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use beebeeb_pass::health::Flag;

    fn flag(n: u128) -> Flag {
        Flag {
            vault_id: Uuid::from_u128(1),
            item_id: Uuid::from_u128(n),
        }
    }

    #[test]
    fn score_counts_each_item_once() {
        let _one = crate::app::health::begin();
        let r = HealthReport {
            weak: vec![flag(1), flag(2)],
            reused: vec![vec![flag(2), flag(3)]],
            ..Default::default()
        };
        // Items 1, 2 and 3 are flagged out of 10.
        assert_eq!(score(&r, 10), 70);
        assert_eq!(score(&HealthReport::default(), 10), 100);
        assert_eq!(score(&r, 0), 100);
        // More flags than items never goes below zero.
        assert_eq!(score(&r, 2), 0);
    }

    #[test]
    fn reused_groups_are_flattened() {
        let _one = crate::app::health::begin();
        let r = HealthReport {
            reused: vec![vec![flag(1), flag(2)], vec![flag(3), flag(4)]],
            ..Default::default()
        };
        assert_eq!(flagged(&r, Kind::Reused).len(), 4);
        assert!(flagged(&r, Kind::Weak).is_empty());
    }

    #[test]
    fn local_report_flags_weak_reused_old_and_never_breached() {
        let _one = crate::app::health::begin();
        use beebeeb_pass::model::Field;
        let vault = Uuid::from_u128(1);
        let login = |title: &str, pw: &str, updated: i64| {
            let mut i = Item::new(ItemType::Password, title, updated);
            i.fields.push(Field::new("password", FieldKind::Hidden, pw));
            i.updated = updated;
            i
        };
        let now = 5 * YEAR_MS;
        let items = vec![
            (Uuid::from_u128(1), login("a", "123456", now)),
            (Uuid::from_u128(2), login("b", "123456", now)),
            (Uuid::from_u128(3), login("c", "vq7!Lm2$xR9#pWz4Tn8", 1)),
        ];
        let r = local_report(vault, &items, now);
        assert_eq!(r.weak.len(), 2);
        assert_eq!(r.reused.len(), 1);
        assert_eq!(r.old.len(), 1);
        assert!(r.breached.is_empty());
    }

    #[test]
    fn health_in_local_mode_never_calls_the_server() {
        let _one = crate::app::health::begin();
        use beebeeb_pass::local::LocalRoot;
        use beebeeb_pass::model::Field;
        use beebeeb_pass::store::LocalTransport;
        use std::sync::{Arc, Mutex};

        use crate::local::FsBackend;
        use crate::net::{Net, fake::Server};
        use crate::session::Session;

        let dir = std::env::temp_dir().join(format!("bbpass-health-{}", Uuid::new_v4()));
        let server = Server::default();
        let (root, file) = LocalRoot::create("correct horse battery staple 91!", 0).unwrap();
        block_on(file.save(&FsBackend::new(&dir))).unwrap();
        let store = block_on(LocalTransport::open(FsBackend::new(&dir))).unwrap();
        let mut sess = Session::new(Net::new(server.clone()));
        let v = sess.open_local(root, store).unwrap();
        for t in ["a", "b"] {
            let mut i = Item::new(ItemType::Password, t, 1);
            i.fields
                .push(Field::new("password", FieldKind::Hidden, "123456"));
            sess.put(&v.vault_id, Uuid::new_v4(), i).unwrap();
        }
        let shared: Shared = Arc::new(Mutex::new(sess));
        let r = run(&shared, vec![v.vault_id], 1).unwrap();
        assert_eq!((r.weak.len(), r.reused.len()), (2, 1));
        assert!(r.breached.is_empty());
        assert_eq!(server.calls(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verdict_bands() {
        let _one = crate::app::health::begin();
        assert_eq!(verdict(100), "Healthy");
        assert_eq!(verdict(82), "Mostly healthy");
        assert_eq!(verdict(50), "Needs attention");
        assert_eq!(verdict(10), "At risk");
    }
}
