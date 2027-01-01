//! The health area of the window state: the report over the open vault, which kind is open (PM-25, PM-25b),
//! and the breach-check switch.

use beebeeb_pass::health::{HealthReport, lookups_again};

use super::*;
use crate::flow::health::{self as fh, Kind};

/// Which part of the check is running: the lists on this device, or the breach lookups after them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Running {
    Lists,
    Breaches,
}

pub struct HealthState {
    pub report: Option<HealthReport>,
    /// The vault the report is about.
    pub of: Option<Uuid>,
    /// Items in the vault when the report ran.
    pub total: usize,
    /// When the report ran, in milliseconds.
    pub at_ms: i64,
    /// "Check for breaches": a five-character hash prefix per password goes out while it is on.
    pub breach_on: bool,
    pub detail: Option<Kind>,
    pub problem: Option<String>,
    /// The check that is running now; it keeps running when the page is left.
    pub running: Option<Running>,
    /// The session generation of the running check, so a lock's late landing cannot clear a newer one.
    pub run_gen: u64,
}

impl HealthState {
    pub fn new() -> Self {
        HealthState {
            report: None,
            of: None,
            total: 0,
            at_ms: 0,
            breach_on: true,
            detail: None,
            problem: None,
            running: None,
            run_gen: 0,
        }
    }

    /// The running mark went with a lock or another run: this one is no longer ours.
    fn stale(&self, generation: u64) -> bool {
        self.running.is_some() && self.run_gen != generation
    }
}

impl State {
    pub fn open_health(&mut self) {
        self.touch();
        self.health.detail = None;
        self.screen = Screen::Health;
        // A report of another vault never stands in for this one. A check already running for this vault stays.
        let generation = self.live_gen;
        let stale = self.health.stale(generation);
        if stale {
            self.health.running = None;
        }
        let now = self.open.as_ref().map(|o| o.vault_id);
        if self.health.of != now {
            self.health.report = None;
        }
        self.health_run();
    }

    pub fn close_health(&mut self) {
        self.health.detail = None;
        self.health.problem = None;
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }

    /// Copy the items out under the session lock, show the lists at once, then check breaches outside it when
    /// the switch is on. A report already running is not started twice; a switch change starts again when it ends.
    pub fn health_run(&mut self) {
        let Some(open) = &self.open else { return };
        let generation = self.live_gen;
        if self.health.stale(generation) {
            self.health.running = None;
        }
        if self.health.running.is_some() {
            return;
        }
        lookups_again();
        self.health.problem = None;
        let total = open
            .items
            .iter()
            .filter(|(_, i)| i.trashed.is_none())
            .count();
        let vault_id = open.vault_id;
        let local = self.is_local();
        let breach = self.health.breach_on && !local;
        let now = now_ms();
        let session = self.session.clone();
        let inbox = self.inbox.clone();
        let waker = self.waker.clone();
        self.health.running = Some(Running::Lists);
        self.health.run_gen = generation;
        let started = self.start_worker(move || {
            let lists = if local {
                fh::local_lists(&session, now).map(|r| (r, None))
            } else {
                let vaults = vec![vault_id];
                fh::collect(&session, &vaults).map(|items| {
                    let r = fh::lists(&items, now);
                    (r, breach.then_some(items))
                })
            };
            let (report, collected) = match lists {
                Ok(x) => x,
                Err(f) => {
                    let words = f.words().to_string();
                    return Done::Quiet(Box::new(move |s: &mut State| {
                        if s.locked_since(generation) || s.live_gen != generation {
                            if s.health.run_gen == generation {
                                s.health.running = None;
                            }
                            return;
                        }
                        s.health.running = None;
                        s.health.problem = Some(words);
                    }));
                }
            };
            let asked = breach;
            let Some(items) = collected else {
                // No breach lookups: the lists are the whole report.
                return Done::Quiet(Box::new(move |s: &mut State| {
                    if s.locked_since(generation) || s.live_gen != generation {
                        if s.health.run_gen == generation {
                            s.health.running = None;
                        }
                        return;
                    }
                    if s.open.as_ref().map(|o| o.vault_id) != Some(vault_id) {
                        // Another vault is shown: this result is not for it, so its own check starts.
                        if s.health.run_gen == generation {
                            s.health.running = None;
                        }
                        if s.open.is_some() && s.screen == Screen::Health {
                            s.health_run();
                        }
                        return;
                    }
                    s.health.report = Some(report);
                    s.health.of = Some(vault_id);
                    s.health.total = total;
                    s.health.at_ms = now_ms();
                    s.health.problem = None;
                    if s.health.run_gen == generation {
                        s.health.running = None;
                    }
                    if (s.health.breach_on && !s.is_local()) != asked && s.open.is_some() {
                        s.health_run();
                    }
                }));
            };
            let land_lists = Done::Quiet(Box::new(move |s: &mut State| {
                if s.locked_since(generation) || s.live_gen != generation {
                    if s.health.run_gen == generation {
                        s.health.running = None;
                    }
                    return;
                }
                if s.open.as_ref().map(|o| o.vault_id) != Some(vault_id) {
                    return;
                }
                s.health.report = Some(report);
                s.health.of = Some(vault_id);
                s.health.total = total;
                s.health.at_ms = now_ms();
                s.health.problem = None;
                s.health.running = Some(Running::Breaches);
            }));
            inbox
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(land_lists);
            if let Some(w) = &waker {
                w();
            }
            let full = fh::breaches(&items, now);
            Done::Quiet(Box::new(move |s: &mut State| {
                if s.locked_since(generation) || s.live_gen != generation {
                    if s.health.run_gen == generation {
                        s.health.running = None;
                    }
                    return;
                }
                if s.open.as_ref().map(|o| o.vault_id) != Some(vault_id) {
                    // Another vault is shown: this result is not for it, so its own check starts.
                    if s.health.run_gen == generation {
                        s.health.running = None;
                    }
                    if s.open.is_some() && s.screen == Screen::Health {
                        s.health_run();
                    }
                    return;
                }
                if let Some(r) = full {
                    s.health.report = Some(r);
                    s.health.of = Some(vault_id);
                    s.health.total = total;
                    s.health.at_ms = now_ms();
                    s.health.problem = None;
                }
                if s.health.run_gen == generation {
                    s.health.running = None;
                }
                // The switch changed while this one ran: start again now that it ended.
                if (s.health.breach_on && !s.is_local()) != asked && s.open.is_some() {
                    s.health_run();
                }
            }))
        });
        if !started {
            self.health.running = None;
            self.health.problem = Some("Beebeeb couldn't start that. Try again.".into());
        }
    }

    pub fn health_breach_toggle(&mut self) {
        self.touch();
        self.health.breach_on = !self.health.breach_on;
        // The report there may be of the lists only. A check that runs now is followed by one with the breaches.
        if self.health.breach_on && self.health.running.is_none() {
            self.health_run();
        }
    }

    pub fn health_show(&mut self, kind: Option<Kind>) {
        self.health.detail = kind;
    }

    /// The titles of the items a kind points at, with their position in the open vault.
    pub fn health_items(&self, kind: Kind) -> Vec<(usize, Uuid, String)> {
        let (Some(report), Some(open)) = (&self.health.report, &self.open) else {
            return Vec::new();
        };
        fh::flagged(report, kind)
            .into_iter()
            .filter_map(|(v, id)| {
                if v != open.vault_id {
                    return None;
                }
                let i = open.items.iter().position(|(x, _)| *x == id)?;
                Some((i, id, open.items[i].1.title.clone()))
            })
            .collect()
    }

    /// "Change": leave the screen and open the item in the editor.
    pub fn health_change(&mut self, index: usize) {
        self.touch();
        self.health.detail = None;
        self.screen = Screen::Vault;
        if self.still_editing() {
            return;
        }
        self.pick(index);
        self.edit_item();
    }

    /// "Generate new passwords": the generator in the vault.
    pub fn health_generate(&mut self) {
        self.touch();
        self.health.detail = None;
        self.screen = Screen::Vault;
        if self.still_editing() {
            return;
        }
        self.open_generator();
    }
}

/// The breach cache and the wait after a failed lookup are one for the whole process: one health test of the desktop
/// at a time, each starting with no kept answer and no wait left from the one before.
#[cfg(test)]
pub(crate) static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The one lock every health test takes, after clearing the kept breach answers and the wait.
#[cfg(test)]
pub(crate) fn begin() -> std::sync::MutexGuard<'static, ()> {
    let one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    beebeeb_pass::health::clear_breach_cache();
    lookups_again();
    one
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::fake::Server;
    use beebeeb_pass::health::lock_epoch;
    use beebeeb_pass::model::Field;
    use std::sync::{Arc, Condvar, Mutex};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Clone)]
    struct Slow(Server, Arc<(Mutex<bool>, Condvar)>, Arc<AtomicUsize>);

    impl crate::net::Backend for Slow {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), beebeeb_pass::error::TransportError> {
            if path.contains("/breach/") {
                self.2.fetch_add(1, Ordering::SeqCst);
                let (lock, cv) = &*self.1;
                let mut open = lock.lock().unwrap();
                while !*open {
                    open = cv.wait(open).unwrap();
                }
                return Ok((404, "{}".into()));
            }
            self.0.call(method, path, body)
        }
        fn set_token(&self, t: Option<&str>) {
            self.0.set_token(t)
        }
    }

    fn settle(s: &mut State) {
        for _ in 0..1200 {
            s.drain();
            if s.health.running.is_none() && !s.busy {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("the health worker never finished");
    }

    #[allow(clippy::type_complexity)]
    fn account_vault() -> (State, Arc<(Mutex<bool>, Condvar)>, Arc<AtomicUsize>, std::path::PathBuf) {
        use beebeeb_core::recovery::generate_recovery_phrase;
        let server = Server::default();
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let calls = Arc::new(AtomicUsize::new(0));
        let dir = std::env::temp_dir().join(format!("bbpass-h-{}", Uuid::new_v4()));
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let mut s = State::with(
            dir.clone(),
            Net::new(Slow(server.clone(), gate.clone(), calls.clone())),
            "http://test/api".into(),
            false,
        );
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "guus@beebeeb.io".into();
        s.signin_password = Some(zeroize::Zeroizing::new("hunter2".into()));
        s.screen = Screen::Recovery;
        s.phrase.text = phrase;
        s.submit_recovery();
        for _ in 0..1200 {
            if !s.busy {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            s.drain();
        }
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        let vault = s.open.as_ref().unwrap().vault_id;
        let mut item = Item::new(ItemType::Login, "GitHub", 1);
        item.fields = vec![Field::new("Password", FieldKind::Hidden, "correct-horse")];
        s.open = Some(flow::save(&s.session, &s.dir, vault, Uuid::new_v4(), item).unwrap());
        (s, gate, calls, dir)
    }

    fn release(gate: &(Mutex<bool>, Condvar)) {
        let (lock, cv) = gate;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }

    #[test]
    fn the_lists_show_before_the_breaches() {
        let _one = begin();
        let epoch = lock_epoch();
        let (mut s, gate, calls, dir) = account_vault();
        s.open_health();
        for _ in 0..600 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            s.drain();
            if s.health.report.is_some() && calls.load(Ordering::SeqCst) > 0 {
                break;
            }
        }
        let r = s.health.report.as_ref().expect("lists landed");
        assert!(r.weak.is_empty() && r.breached.is_empty());
        assert_eq!(s.health.running, Some(Running::Breaches));
        assert!(calls.load(Ordering::SeqCst) > 0, "breaches did not start");
        assert!(s.health.report.is_some(), "lists are shown while breaches run");
        release(&gate);
        settle(&mut s);
        assert_eq!(s.health.running, None);
        // A lock in another test ends every running check of the process.
        if epoch == lock_epoch() {
            assert!(s.health.report.as_ref().unwrap().breach_unavailable);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_local_check_ends_with_the_breach_switch_on() {
        let _one = begin();
        let dir = std::env::temp_dir().join(format!("bbpass-h-{}", Uuid::new_v4()));
        let mut s = State::with(
            dir.clone(),
            Net::new(Server::default()),
            "http://test/api".into(),
            false,
        );
        s.test_make_local("correct horse battery staple 42!");
        assert!(s.is_local() && s.health.breach_on);
        s.health_run();
        settle(&mut s);
        assert!(s.health.report.is_some());
        for _ in 0..5 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            s.drain();
            assert_eq!(s.health.running, None, "the check started again");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn leaving_the_page_starts_no_second_check() {
        let _one = begin();
        let epoch = lock_epoch();
        let (mut s, gate, calls, dir) = account_vault();
        s.open_health();
        for _ in 0..600 {
            // Another test's failed lookup in this process never holds this one back.
            lookups_again();
            std::thread::sleep(std::time::Duration::from_millis(50));
            s.drain();
            if s.health.running == Some(Running::Breaches) && calls.load(Ordering::SeqCst) > 0 {
                break;
            }
        }
        let first = calls.load(Ordering::SeqCst);
        assert!(first > 0);
        s.close_health();
        s.open_health();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(s.health.running, Some(Running::Breaches));
        assert_eq!(calls.load(Ordering::SeqCst), first, "a second check started");
        release(&gate);
        settle(&mut s);
        // A lock in another test ends every running check of the process.
        if epoch == lock_epoch() {
            assert!(s.health.report.as_ref().unwrap().breach_unavailable);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
