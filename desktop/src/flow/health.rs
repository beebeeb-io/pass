//! The health jobs and what the summary says about a report. The checks are `beebeeb_pass::health`; only a
//! five-character hash prefix of each distinct password leaves the PC, and only while "Check for breaches" is on.

use beebeeb_pass::health::{HealthReport, health_report};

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
            Kind::Missing2fa => "Two-step sites, no code saved",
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
                "These sites offer a second step, but no one-time code is saved here.".to_string()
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

/// How healthy the vault is, 0..=100: the share of items with nothing flagged.
pub fn score(r: &HealthReport, total_items: usize) -> u8 {
    if total_items == 0 {
        return 100;
    }
    let mut seen = std::collections::HashSet::new();
    for kind in Kind::TO_FIX.into_iter().chain([Kind::Breached]) {
        seen.extend(flagged(r, kind));
    }
    let bad = seen.len().min(total_items);
    u8::try_from(((total_items - bad) * 100 + total_items / 2) / total_items).unwrap_or(100)
}

pub fn verdict(score: u8) -> &'static str {
    match score {
        90..=100 => "Healthy",
        70..=89 => "Mostly healthy",
        40..=69 => "Needs attention",
        _ => "At risk",
    }
}

/// Run the report over the vaults in the session's cache.
pub fn run(s: &Shared, vaults: Vec<Uuid>, now_ms: i64) -> Result<HealthReport, Fail> {
    lock(s)
        .with_parts(|auth, client| block_on(health_report(auth, client, &vaults, now_ms)))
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
        let r = HealthReport {
            reused: vec![vec![flag(1), flag(2)], vec![flag(3), flag(4)]],
            ..Default::default()
        };
        assert_eq!(flagged(&r, Kind::Reused).len(), 4);
        assert!(flagged(&r, Kind::Weak).is_empty());
    }

    #[test]
    fn verdict_bands() {
        assert_eq!(verdict(100), "Healthy");
        assert_eq!(verdict(82), "Mostly healthy");
        assert_eq!(verdict(50), "Needs attention");
        assert_eq!(verdict(10), "At risk");
    }
}
