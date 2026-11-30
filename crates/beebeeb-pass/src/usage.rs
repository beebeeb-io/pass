//! Synced last use of a login: per item, per key (host or host+path as SiteMatch builds it), unix ms.
//!
//! One sealed blob per vault, kept beside the items (never as an item, so it adds no item revision and no
//! history row). The seal is the item envelope under the vault key with a reserved id. Two devices' maps merge
//! per key, newest time wins; no conflict is possible.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// At most this many keys per item; the oldest go first.
pub const MAX_KEYS_PER_ITEM: usize = 20;
/// Entries older than this (relative to the newest recorded use) are pruned.
pub const MAX_AGE_MS: i64 = 400 * 24 * 60 * 60 * 1000;
/// Reserved id the blob is sealed under (AAD only; it is never an item of the vault).
pub const USAGE_BLOB_ID: Uuid = Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_c4c4_c4c4);

/// Item id, then key, then last-used ms.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageMap(pub BTreeMap<String, BTreeMap<String, i64>>);

impl UsageMap {
    /// Newest time per key wins.
    pub fn merge(&mut self, other: &UsageMap) {
        for (item, keys) in &other.0 {
            let mine = self.0.entry(item.clone()).or_default();
            for (k, at) in keys {
                let e = mine.entry(k.clone()).or_insert(*at);
                if *at > *e {
                    *e = *at;
                }
            }
        }
    }

    /// Records one use; returns whether the map changed.
    pub fn record(&mut self, item: &str, key: &str, at_ms: i64) -> bool {
        let e = self.0.entry(item.to_string()).or_default();
        match e.get(key) {
            Some(old) if *old >= at_ms => false,
            _ => {
                e.insert(key.to_string(), at_ms);
                true
            }
        }
    }

    /// Drops entries older than 400 days before `now_ms`, then keeps the newest 20 keys per item.
    pub fn prune(&mut self, now_ms: i64) {
        let cutoff = now_ms.saturating_sub(MAX_AGE_MS);
        for keys in self.0.values_mut() {
            keys.retain(|_, at| *at >= cutoff);
            if keys.len() > MAX_KEYS_PER_ITEM {
                let mut by_age: Vec<(String, i64)> =
                    keys.iter().map(|(k, a)| (k.clone(), *a)).collect();
                by_age.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                for (k, _) in by_age.into_iter().skip(MAX_KEYS_PER_ITEM) {
                    keys.remove(&k);
                }
            }
        }
        self.0.retain(|_, keys| !keys.is_empty());
    }

    /// The newest time anywhere in the map (0 if empty).
    pub fn newest(&self) -> i64 {
        self.0
            .values()
            .flat_map(|k| k.values().copied())
            .max()
            .unwrap_or(0)
    }
}
