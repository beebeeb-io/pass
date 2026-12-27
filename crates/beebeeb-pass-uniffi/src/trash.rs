//! Emptying old Trash. What is erased, and when, is the one shared rule of the crate (`beebeeb_pass::trash`,
//! `SyncClient::empty_old_trash`, the desktop uses it too), called in one place: [`PassSession::sweep_turn`]. This file
//! never adds an item to what goes. It gives the rule more to keep, does it in small turns, and does not run it at all
//! while the server's time and the clock of the device are far apart.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use beebeeb_pass::api::Role;
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::error::{PassError, TransportError};
use beebeeb_pass::access::PassState;
use beebeeb_pass::trash::{TRASH_KEEP_MS, TRASH_MORE_MS, TrashTime, TrashWatch};
use serde::Deserialize;
use uuid::Uuid;

use crate::session::{Client, Inner, PassSession};
use crate::{PassFfiError, block_on, now_ms};

type R<T> = Result<T, PassFfiError>;

/// Items one turn of the session lock may erase: a lock, an unlock and a save wait that long. On an account each one is
/// a request.
const TURN_ACCOUNT: usize = 3;
const TURN_OFFLINE: usize = 10;
/// Items one sweep may erase. What is over it goes with the next one.
const MOST: usize = 250;
/// Turns of one sweep that may erase nothing. Every turn asks for every vault again, and what this device saw first is
/// tried first, so after a few of them nothing more is due, or there is no network.
const EMPTY_TURNS: usize = 3;
/// Turns of one sweep while a vault cannot be read: the rule asks for that whole vault again in each of them. They take
/// `TURN_OFFLINE` items.
const UNREAD_TURNS: usize = 5;
/// The server's time and the device's clock may differ this much. Further apart one of them is wrong, and the rule must
/// not count with it: a wrong date once would make the next right one count the whole gap as time in Trash.
const CLOCKS_APART_MS: u64 = 24 * 3600 * 1000;

/// What the host knows right before a turn.
#[derive(uniffi::Record)]
pub struct TrashSweepAsk {
    /// Item ids that must stay: open in the editor, or with a password that waits outside the vault.
    pub keep: Vec<String>,
    /// The server's time (the `Date` of a recent answer), unix ms. An account without it is not swept.
    pub server_ms: Option<i64>,
}

/// Asked before every turn, with the session busy: it must not call the session. `None` ends the sweep.
#[uniffi::export(with_foreign)]
pub trait TrashSweepHost: Send + Sync {
    fn ask(&self) -> Option<TrashSweepAsk>;
}

#[derive(uniffi::Record)]
pub struct TrashErased {
    pub vault_id: String,
    pub item_id: String,
}

#[derive(uniffi::Record)]
pub struct TrashSweepOutcome {
    /// The new bytes of the watch, to keep for the next sweep. `None`: the rule did not run, the old bytes stay.
    pub watch: Option<Vec<u8>>,
    pub erased: Vec<TrashErased>,
}

fn not_now() -> PassFfiError {
    PassFfiError::msg("not_now")
}

/// The session is still the one the sweep was asked for. A local one that is signed in is in the middle of "Turn on sync".
fn same(g: &Inner, offline: bool) -> bool {
    g.is_local() == offline
        && !(offline && g.auth.is_signed_in())
        && Inner::root_in(&g.auth, &g.local).is_ok()
        && g.client.vault_rows_live()
}

fn writable(c: &Client) -> Vec<Uuid> {
    let mut v: Vec<Uuid> = c
        .vault_rows()
        .iter()
        .filter(|r| r.role != Role::Viewer)
        .map(|r| r.id)
        .collect();
    v.sort_unstable();
    v
}

/// This vault itself cannot be opened or read, so the others go on. Anything else (no network, a server that is down or
/// asks to wait, an ended session, a lock, the storage) ends the sweep.
fn unreadable(e: &PassError) -> bool {
    matches!(
        e,
        PassError::Decrypt
            | PassError::Format(_)
            | PassError::Limit(_)
            | PassError::Transport(TransportError::Http {
                status: 403 | 404,
                ..
            })
    )
}

/// One sweep, over all its turns.
struct Sweep {
    offline: bool,
    vaults: Vec<Uuid>,
    /// Vaults that did not load. The rule tries them itself, skips them and keeps what it counted there.
    unread: HashSet<Uuid>,
    /// Items that had their turn.
    tried: HashSet<Uuid>,
    turns: usize,
    /// Turns that erased nothing.
    empty: usize,
}

impl Sweep {
    fn turn(&self) -> usize {
        if self.offline || !self.unread.is_empty() {
            TURN_OFFLINE
        } else {
            TURN_ACCOUNT
        }
    }

    fn over(&self, erased: usize) -> bool {
        self.empty >= EMPTY_TURNS
            || (!self.unread.is_empty() && self.turns >= UNREAD_TURNS)
            || erased + self.turn() > MOST
    }
}

/// What one turn did. `tried`: it let items go, so there may be more.
struct Turn {
    tried: bool,
    erased: Vec<(Uuid, Uuid)>,
}

/// When this device first saw each item with this trash date, by the watch's own count. Only for the order in which
/// items get their turn: the rule decides itself. A watch that does not read like this gives the order of the trash dates.
fn first_seen(watch: &TrashWatch) -> HashMap<(Uuid, Uuid, i64), i64> {
    #[derive(Deserialize)]
    struct Seen {
        mark: i64,
        since: i64,
        #[serde(default)]
        more: Option<i64>,
    }
    #[derive(Deserialize)]
    struct Watch {
        seen: HashMap<Uuid, HashMap<Uuid, Seen>>,
    }
    let read = watch
        .to_bytes()
        .ok()
        .and_then(|b| serde_json::from_slice::<Watch>(&b).ok());
    read.into_iter()
        .flat_map(|w| w.seen)
        .flat_map(|(v, items)| {
            items
                .into_iter()
                .map(move |(id, s)| {
                    let since = s.since.max(
                        s.more
                            .map_or(s.since, |m| m.saturating_add(TRASH_MORE_MS - TRASH_KEEP_MS)),
                    );
                    ((v, id, s.mark), since)
                })
        })
        .collect()
}

/// Stops the watch counting until the next look: the bytes of a paused watch (as they were when they cannot be written).
#[uniffi::export]
pub fn trash_watch_pause(watch: Vec<u8>) -> Vec<u8> {
    let mut w = TrashWatch::from_bytes(Some(&watch));
    if !w.pause() {
        return watch;
    }
    w.to_bytes().unwrap_or(watch)
}

#[uniffi::export]
impl PassSession {
    /// Deletes for good what has been in Trash for 30 days, by the shared rule of the crate
    /// (`beebeeb_pass::trash`): nothing else in the app decides what is erased. `watch` are the bytes the last sweep
    /// gave back for this account or offline vault.
    ///
    /// Every vault this person may write in is loaded first. One that cannot be read is left alone: nothing in it goes
    /// and its items keep their count. The session lock is taken per vault while loading and then per turn of a few
    /// erased items. No network, a server's time more than a day from the device's clock, an import, an erase or a Trash
    /// action that is running, a lock, a sign-out and a started "Turn on sync" end the sweep.
    pub fn trash_sweep(
        &self,
        offline: bool,
        watch: Option<Vec<u8>>,
        host: Arc<dyn TrashSweepHost>,
    ) -> R<TrashSweepOutcome> {
        let mut out = TrashSweepOutcome {
            watch: None,
            erased: Vec::new(),
        };
        let vaults = {
            let mut g = self.g();
            let g = &mut *g;
            if g.is_local() != offline {
                return Err(not_now());
            }
            if !offline && g.client.pass_state().is_some_and(|s| s != PassState::Full) {
                out.watch = watch.map(trash_watch_pause);
                return Ok(out);
            }
            let root = Inner::root_in(&g.auth, &g.local)?;
            block_on(g.client.list_vaults(root))?;
            if !same(g, offline) {
                return Err(not_now());
            }
            writable(&g.client)
        };
        if vaults.is_empty() {
            return Ok(out);
        }
        let mut sweep = Sweep {
            offline,
            unread: HashSet::new(),
            tried: HashSet::new(),
            turns: 0,
            empty: 0,
            vaults,
        };
        for v in &sweep.vaults {
            if host.ask().is_none() {
                return Err(not_now());
            }
            let mut g = self.g();
            // A lock in between leaves a client that knows no vault.
            if !same(&g, offline) {
                return Err(not_now());
            }
            match block_on(g.client.pull(v)) {
                Ok(_) => {}
                Err(e) if unreadable(&e) => {
                    sweep.unread.insert(*v);
                }
                Err(e) => return Err(e.into()),
            }
        }
        let mut watch = TrashWatch::from_bytes(watch.as_deref());
        while let Some(Turn { tried, erased }) = self.sweep_turn(&mut sweep, &mut watch, &*host) {
            out.watch = watch.to_bytes().ok();
            sweep.turns += 1;
            if erased.is_empty() {
                sweep.empty += 1;
            }
            out.erased
                .extend(erased.into_iter().map(|(v, i)| TrashErased {
                    vault_id: v.to_string(),
                    item_id: i.to_string(),
                }));
            if !tried || sweep.over(out.erased.len()) {
                break;
            }
            // A mutex is not fair: whoever waits for the session goes first.
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Ok(out)
    }
}

impl PassSession {
    /// One turn of the shared rule, with all of the trash kept but a few items whose own date is over 30 days ago and that
    /// no turn had yet, those this device saw first in front. They are picked from what is loaded; the rule reads every
    /// vault again itself before it erases, and what is new to it then only starts its 30 days. `None`: stop, nothing was
    /// counted or erased.
    fn sweep_turn(
        &self,
        sweep: &mut Sweep,
        watch: &mut TrashWatch,
        host: &dyn TrashSweepHost,
    ) -> Option<Turn> {
        let offline = sweep.offline;
        if offline && self.upgrade_pending() {
            return None;
        }
        // Held by an import, an erase and a Trash action from their first write to the last.
        let mut pacer = self.pacer_now()?;
        let clock = self.clock_now();
        if !offline && !pacer.wait_for(clock.now(), sweep.turn()).is_zero() {
            return None;
        }
        let mut g = self.g();
        let g = &mut *g;
        if !same(g, offline) || writable(&g.client) != sweep.vaults {
            return None;
        }
        // Not loaded (any more): a lock in between leaves an empty cache, and the list to keep would miss its trash.
        for v in sweep.vaults.iter().filter(|v| !sweep.unread.contains(v)) {
            if g.client.cache().vault_revision(v).ok()? == 0 {
                block_on(g.client.pull(v)).ok()?;
            }
        }
        let mut trash = Vec::new();
        for v in &sweep.vaults {
            for (id, c) in g.client.cache().list_items(v).ok()? {
                if let Some(at) = c.item.trashed {
                    trash.push((at, *v, id));
                }
            }
        }
        let ask = host.ask()?;
        let device_ms = now_ms();
        let server_ms = if offline { None } else { Some(ask.server_ms?) };
        if server_ms.is_some_and(|s| s.abs_diff(device_ms) > CLOCKS_APART_MS) {
            return None;
        }
        let mut keep = Vec::with_capacity(ask.keep.len() + trash.len());
        for id in &ask.keep {
            keep.push(Uuid::parse_str(id).ok()?);
        }
        // As the rule does: the earlier of the two.
        let now_ms = server_ms.map_or(device_ms, |s| s.min(device_ms));
        let seen = first_seen(watch);
        let mut open: Vec<_> = trash
            .iter()
            .filter(|(at, v, id)| {
                now_ms.saturating_sub(*at) > TRASH_KEEP_MS
                    && !sweep.unread.contains(v)
                    && !sweep.tried.contains(id)
                    && !keep.contains(id)
            })
            .map(|(at, v, id)| {
                (
                    seen.get(&(*v, *id, *at)).copied().unwrap_or(i64::MAX),
                    *at,
                    *id,
                )
            })
            .collect();
        // Nothing to let go: the rule still runs once in a sweep, to count.
        if open.is_empty() && sweep.turns > 0 {
            return None;
        }
        open.sort_unstable();
        let now: Vec<Uuid> = open
            .into_iter()
            .take(sweep.turn())
            .map(|(_, _, id)| id)
            .collect();
        let tried = !now.is_empty();
        keep.extend(
            trash
                .iter()
                .map(|(_, _, id)| *id)
                .filter(|id| !now.contains(id)),
        );
        sweep.tried.extend(now);
        let time = TrashTime {
            device_ms,
            server_ms,
        };
        let erased = block_on(g.client.empty_old_trash(watch, time, &keep));
        if !offline {
            pacer.record(clock.now(), erased.len());
        }
        Some(Turn { tried, erased })
    }
}
