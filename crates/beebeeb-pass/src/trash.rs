//! Emptying the trash after 30 days: the one rule for every app that does it itself (desktop, iPhone, web).
//!
//! This erases data, so a date alone is never enough. An item goes only when all are true:
//! 1. its own `trashed` date is more than [`TRASH_KEEP_MS`] ago, and
//! 2. this device has itself counted [`TRASH_KEEP_MS`] since it first saw the item in the trash with that date;
//! 3. when more than [`TRASH_MORE_MS`] passed between two looks, an item that is due at the second one, or within that
//!    time after it, first gets that long, counted, once per stay in the trash: whoever was away sees it before it goes.
//!
//! Rule 2 gives the trash that was there before this rule existed its full 30 days, counted from the first look.
//! It also makes a wrong clock harmless. Between two looks with the server's time, that time counts in full, unless the
//! watch was paused in between. Without it (a vault with no account) the device's clock counts, with two limits:
//! - a step ahead counts as one day at most, however far the clock went;
//! - a step back is a debt (30 days at most), and later steps ahead pay it off before anything is counted again.
//!
//! So a clock that goes back and forth counts nothing twice, and one that jumps ahead for good gives one day too much
//! per jump. The trash may stay longer than 30 days on a device that is seldom used or whose clock went back, and it is
//! never emptied because a clock jumped ahead.
//!
//! While the account may not write, nothing is counted and nothing goes: [`TrashWatch::pause`]. The host saves the
//! watch after it.
//!
//! The host keeps the bytes of [`TrashWatch`] in one file per device (item ids and times, no names) and erases that
//! file together with the vault it belongs to (sign-out, erase, restoring a backup).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::{PassTransport, Role};
use crate::cache::{CachedItem, PassCache};
use crate::error::{PassError, TransportError};
use crate::model::Item;
use crate::sync::SyncClient;

/// How long an item stays in the trash: 30 days.
pub const TRASH_KEEP_MS: i64 = 30 * DAY_MS;

/// How much longer an item that was due while nobody looked stays: 7 days.
pub const TRASH_MORE_MS: i64 = 7 * DAY_MS;

/// How many items one call erases at most: well under the server's limit on writes, and the session is free again soon.
pub const TRASH_ERASE_MAX: usize = 50;

const DAY_MS: i64 = 24 * 3600 * 1000;
const WATCH_V: u32 = 1;

/// The time of one look at the trash, in unix milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrashTime {
    /// The clock of this device.
    pub device_ms: i64,
    /// The server's time (the `Date` of a recent answer), when the host has it.
    pub server_ms: Option<i64>,
}

impl TrashTime {
    /// The earlier of the two, so a clock that is ahead never makes an item older.
    fn earliest(self) -> i64 {
        self.server_ms
            .map_or(self.device_ms, |s| s.min(self.device_ms))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    /// The item's `trashed` date. Another date is another stay in the trash.
    mark: i64,
    /// `TrashWatch::counted_ms` at the first look that saw it.
    since: i64,
    /// `TrashWatch::counted_ms` when its 7 extra days began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    more: Option<i64>,
}

/// What this device has seen in the trash, and the time it counted itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashWatch {
    v: u32,
    /// Time counted over all looks. It never follows a jump of the clock.
    counted_ms: i64,
    /// The device clock at the last look.
    #[serde(default)]
    device: Option<i64>,
    /// How far the device clock went back and is not made up for yet. Up to [`TRASH_KEEP_MS`].
    debt_ms: i64,
    /// The server's time at the last look that had it, and `counted_ms` after that look.
    #[serde(default)]
    server: Option<(i64, i64)>,
    #[serde(default)]
    seen: BTreeMap<Uuid, BTreeMap<Uuid, Seen>>,
    /// Device clock and server time of the last look before the pause.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before_pause: Option<(Option<i64>, Option<i64>)>,
}

impl TrashWatch {
    /// The kept bytes. None, damaged or of another version: a fresh watch, so every item gets its 30 days again.
    pub fn from_bytes(bytes: Option<&[u8]>) -> Self {
        bytes
            .and_then(|b| serde_json::from_slice::<Self>(b).ok())
            .filter(|w| w.v == WATCH_V && w.counted_ms >= 0 && w.debt_ms >= 0)
            .unwrap_or_else(|| Self {
                v: WATCH_V,
                ..Self::default()
            })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, PassError> {
        serde_json::to_vec(self).map_err(|e| crate::error::json_err(&e))
    }

    /// Nothing counts from here to the next look. True: there is something to save.
    pub fn pause(&mut self) -> bool {
        if self.device.is_none() && self.server.is_none() {
            return false;
        }
        self.before_pause = Some((self.device, self.server.map(|(at, _)| at)));
        (self.device, self.server) = (None, None);
        true
    }

    /// Counts the time since the last look.
    fn count(&mut self, t: TrashTime) {
        let (dev, srv) = self
            .before_pause
            .take()
            .unwrap_or((self.device, self.server.map(|(at, _)| at)));
        let long = dev.is_some_and(|d| t.device_ms.saturating_sub(d) > TRASH_MORE_MS)
            || srv
                .zip(t.server_ms)
                .is_some_and(|(s, n)| n.saturating_sub(s) > TRASH_MORE_MS);
        if let Some(last) = self.device {
            let step = t.device_ms.saturating_sub(last);
            if step < 0 {
                let debt = self.debt_ms.saturating_sub(step);
                self.debt_ms = debt.min(TRASH_KEEP_MS);
            } else {
                let credit = step.min(DAY_MS);
                let paid = credit.min(self.debt_ms);
                self.debt_ms -= paid;
                self.counted_ms = self.counted_ms.saturating_add(credit - paid);
            }
        }
        self.device = Some(t.device_ms);
        if let Some(now) = t.server_ms {
            // A time from before the last one (an old answer, another window) counts nothing and moves nothing back.
            let now = self.server.map_or(now, |(last, _)| now.max(last));
            // The server's own count replaces what the device clock gave in between.
            if let Some((last, counted)) = self.server {
                let full = counted.saturating_add(now.saturating_sub(last));
                // What was first seen in between does not get the time from before it was seen.
                let more = full.saturating_sub(self.counted_ms).max(0);
                for s in self.seen.values_mut().flat_map(BTreeMap::values_mut) {
                    if s.since > counted {
                        s.since = s.since.saturating_add(more).min(full);
                    }
                    if let Some(m) = s.more
                        && m > counted
                    {
                        s.more = Some(m.saturating_add(more).min(full));
                    }
                }
                self.counted_ms = full;
                self.debt_ms = 0;
            }
            self.server = Some((now, self.counted_ms));
        }
        if long {
            let counted = self.counted_ms;
            for s in self.seen.values_mut().flat_map(BTreeMap::values_mut) {
                if s.more.is_none() && counted.saturating_sub(s.since) > TRASH_KEEP_MS - TRASH_MORE_MS
                {
                    s.more = Some(counted);
                }
            }
        }
    }

    /// Notes what is in the trash of `vault` now, forgets what left it, and gives back what is due, with
    /// its revision. `items` must be fresh: what is not in it counts as gone from the trash.
    fn look(&mut self, vault: Uuid, items: &[(Uuid, CachedItem)], now_ms: i64) -> Vec<(Uuid, u64)> {
        let before = self.seen.remove(&vault).unwrap_or_default();
        let mut now = BTreeMap::new();
        let mut due = Vec::new();
        for (id, c) in items {
            let Some(mark) = in_trash(&c.item) else {
                continue;
            };
            let seen = before
                .get(id)
                .copied()
                .filter(|s| s.mark == mark)
                .unwrap_or(Seen {
                    mark,
                    since: self.counted_ms,
                    more: None,
                });
            if self.counted_ms.saturating_sub(seen.since) > TRASH_KEEP_MS
                && now_ms.saturating_sub(mark) > TRASH_KEEP_MS
                && seen
                    .more
                    .is_none_or(|m| self.counted_ms.saturating_sub(m) > TRASH_MORE_MS)
            {
                due.push((*id, c.revision));
            }
            now.insert(*id, seen);
        }
        if !now.is_empty() {
            self.seen.insert(vault, now);
        }
        due
    }
}

/// The trash date, for an item this rule may erase: never the Beebeeb Pass entry.
fn in_trash(item: &Item) -> Option<i64> {
    item.trashed.filter(|_| !item.is_key_entry())
}

/// No network, or the server's limit on writes: the next vault would fail the same way.
fn stops_all(e: &PassError) -> bool {
    matches!(
        e,
        PassError::Transport(TransportError::Network(_) | TransportError::Http { status: 429, .. })
    )
}

impl<T: PassTransport, C: PassCache> SyncClient<T, C> {
    /// Deletes for good what has been in the trash for 30 days, in every vault this person may write in, by the rule
    /// at the top of this file. Returns `(vault, item)` of what was erased; the attachments go with their item.
    ///
    /// Call it once [`SyncClient::list_vaults`] has answered and once in a while after that; save `watch` after every
    /// call, also when nothing was erased. It pulls every vault itself first, so it does not matter what the cache
    /// holds. A vault that could not be pulled is skipped, and `watch` keeps what it knew about it. `keep` are items
    /// with a change that was not sent yet or with a conflict: they stay. An item goes only at the revision that was
    /// just read, so one that was restored or changed elsewhere stays.
    ///
    /// Do not call it while an import, restore or erase queue of this session runs: such a queue writes items it read
    /// before, and would bring back what was erased here without its files. Nor while an upgrade journal is open or a
    /// Go offline copy waits to be used: both compare the vaults with what was copied.
    ///
    /// At most [`TRASH_ERASE_MAX`] items go per call. When that many came back there may be more: call it again after a
    /// few minutes. Nothing here is an error: what could not be erased now is tried again next time.
    pub async fn empty_old_trash(
        &mut self,
        watch: &mut TrashWatch,
        time: TrashTime,
        keep: &[Uuid],
    ) -> Vec<(Uuid, Uuid)> {
        if self.pass_state().is_some_and(|s| s != crate::access::PassState::Full) {
            watch.pause();
            return Vec::new();
        }
        let before = watch.clone();
        watch.count(time);
        let now = time.earliest();
        // Only the server's own list (or the local store's) says that a vault is gone.
        if self.vault_rows_live() {
            let rows = self.vault_rows();
            watch.seen.retain(|v, _| rows.iter().any(|r| r.id == *v));
        }
        let vaults: Vec<Uuid> = self
            .vault_rows()
            .iter()
            .filter(|r| r.role != Role::Viewer)
            .map(|r| r.id)
            .collect();
        let mut erased = Vec::new();
        let mut refused = false;
        'vaults: for vault in vaults {
            match self.pull(&vault).await {
                Ok(_) => {}
                Err(e) if e.plan_refusal().is_some() => {
                    refused = true;
                    break;
                }
                Err(e) if stops_all(&e) => break,
                Err(_) => continue,
            }
            let Ok(items) = self.cache().list_items(&vault) else {
                continue;
            };
            for (id, revision) in watch.look(vault, &items, now) {
                if erased.len() >= TRASH_ERASE_MAX {
                    break;
                }
                if keep.contains(&id) {
                    continue;
                }
                match self.erase_at(&vault, &id, revision).await {
                    Ok(()) => erased.push((vault, id)),
                    // Changed or gone since the pull: left alone, the next pull shows it.
                    Err(PassError::Transport(
                        TransportError::Conflict { .. } | TransportError::Http { status: 404, .. },
                    )) => {}
                    Err(e) if e.plan_refusal().is_some() => {
                        refused = true;
                        break 'vaults;
                    }
                    Err(e) if stops_all(&e) => break 'vaults,
                    Err(_) => break,
                }
            }
        }
        if refused {
            *watch = before;
            watch.pause();
        }
        for (vault, id) in &erased {
            if let Some(seen) = watch.seen.get_mut(vault) {
                seen.remove(id);
            }
        }
        erased
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ItemType;

    const T0: i64 = 1_800_000_000_000;

    fn trashed(mark: i64) -> (Uuid, CachedItem) {
        let mut item = Item::new(ItemType::Note, "n", 1);
        item.trashed = Some(mark);
        (Uuid::new_v4(), CachedItem { revision: 1, item })
    }

    fn device(ms: i64) -> TrashTime {
        TrashTime {
            device_ms: ms,
            server_ms: None,
        }
    }

    fn look(w: &mut TrashWatch, t: TrashTime, v: Uuid, items: &[(Uuid, CachedItem)]) -> usize {
        w.count(t);
        w.look(v, items, t.earliest()).len()
    }

    #[test]
    fn old_trash_gets_thirty_days_from_the_first_look() {
        let (v, items) = (Uuid::new_v4(), [trashed(T0 - 90 * DAY_MS)]);
        let mut w = TrashWatch::from_bytes(None);
        for day in 0..=30 {
            assert_eq!(look(&mut w, device(T0 + day * DAY_MS), v, &items), 0);
            w = TrashWatch::from_bytes(Some(&w.to_bytes().unwrap()));
        }
        assert_eq!(look(&mut w, device(T0 + 31 * DAY_MS), v, &items), 1);
    }

    #[test]
    fn a_clock_that_jumps_ahead_empties_nothing() {
        let (v, items) = (Uuid::new_v4(), [trashed(T0)]);
        // Less than a day ahead and ten years ahead, and back and forth again.
        for jump in [DAY_MS - 1, 3650 * DAY_MS] {
            let mut w = TrashWatch::from_bytes(None);
            look(&mut w, device(T0), v, &items);
            for _ in 0..50 {
                assert_eq!(look(&mut w, device(T0 + jump), v, &items), 0);
                assert_eq!(look(&mut w, device(T0), v, &items), 0);
            }
            assert!(w.counted_ms <= DAY_MS);
        }
    }

    #[test]
    fn the_servers_time_counts_in_full_and_beats_the_device() {
        let (v, items) = (Uuid::new_v4(), [trashed(T0)]);
        let mut w = TrashWatch::from_bytes(None);
        let at = |device_ms, server_ms| TrashTime {
            device_ms,
            server_ms: Some(server_ms),
        };
        assert_eq!(look(&mut w, at(T0, T0), v, &items), 0);
        let ahead = at(T0 + 400 * DAY_MS, T0 + DAY_MS);
        assert_eq!(look(&mut w, ahead, v, &items), 0);
        for day in [8, 15, 22, 29] {
            let t = T0 + day * DAY_MS;
            assert_eq!(look(&mut w, at(t, t), v, &items), 0);
        }
        let t = T0 + 31 * DAY_MS;
        assert_eq!(look(&mut w, at(t, t), v, &items), 1);
    }

    #[test]
    fn away_more_than_seven_days_gives_the_due_item_seven_more() {
        let (v, items) = (Uuid::new_v4(), [trashed(T0 - 90 * DAY_MS)]);
        let mut w = TrashWatch::from_bytes(None);
        for day in 0..=30 {
            assert_eq!(look(&mut w, device(T0 + day * DAY_MS), v, &items), 0);
            w = TrashWatch::from_bytes(Some(&w.to_bytes().unwrap()));
        }
        // Away from day 30 to day 40: due at the second look, gets seven days more.
        for day in 40..=47 {
            assert_eq!(look(&mut w, device(T0 + day * DAY_MS), v, &items), 0);
            w = TrashWatch::from_bytes(Some(&w.to_bytes().unwrap()));
        }
        assert_eq!(look(&mut w, device(T0 + 48 * DAY_MS), v, &items), 1);
    }

    #[test]
    fn away_with_nine_days_left_keeps_its_nine_days() {
        let (v, items) = (Uuid::new_v4(), [trashed(T0 - 90 * DAY_MS)]);
        let mut w = TrashWatch::from_bytes(None);
        for day in 0..=20 {
            assert_eq!(look(&mut w, device(T0 + day * DAY_MS), v, &items), 0);
            w = TrashWatch::from_bytes(Some(&w.to_bytes().unwrap()));
        }
        // Away from day 20 to day 28 (one day counted for the gap): nine days left, so no extra days.
        for day in 28..=37 {
            assert_eq!(look(&mut w, device(T0 + day * DAY_MS), v, &items), 0);
            w = TrashWatch::from_bytes(Some(&w.to_bytes().unwrap()));
        }
        assert_eq!(look(&mut w, device(T0 + 38 * DAY_MS), v, &items), 1);
    }

    #[test]
    fn a_paused_watch_counts_nothing_until_the_next_look() {
        let (v, items) = (Uuid::new_v4(), [trashed(T0 - 90 * DAY_MS)]);
        let mut w = TrashWatch::from_bytes(None);
        for day in 0..=20 {
            assert_eq!(look(&mut w, device(T0 + day * DAY_MS), v, &items), 0);
            w = TrashWatch::from_bytes(Some(&w.to_bytes().unwrap()));
        }
        assert!(w.pause());
        assert!(!w.pause());
        assert_eq!(look(&mut w, device(T0 + 80 * DAY_MS), v, &items), 0);
        assert_eq!(w.counted_ms, 20 * DAY_MS);
    }

    #[test]
    fn restored_and_trashed_again_starts_over() {
        let (v, mut items) = (Uuid::new_v4(), [trashed(T0 - 90 * DAY_MS)]);
        let mut w = TrashWatch::from_bytes(None);
        for day in 0..=30 {
            look(&mut w, device(T0 + day * DAY_MS), v, &items);
        }
        items[0].1.item.trashed = Some(T0 - 80 * DAY_MS);
        assert_eq!(look(&mut w, device(T0 + 31 * DAY_MS), v, &items), 0);
    }
}
