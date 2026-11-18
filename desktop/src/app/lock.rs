//! The lock area of the window state.

#[allow(unused_imports)]
use super::*;

impl State {
    /// Unlock: the typed password opens the keybag and is wiped at once.
    pub fn submit_unlock(&mut self) {
        let Some(bag) = self.keybag.clone() else { return };
        if self.busy {
            return;
        }
        let pw = Zeroizing::new(self.password.text.clone());
        self.password.clear();
        self.problem = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || Done::Opened(flow::unlock(&session, &dir, &bag, How::Password(pw))));
    }

    /// Unlock with Windows Hello: the prompt runs on the worker, the key is bound to the credential.
    pub fn unlock_hello(&mut self) {
        let Some(bag) = self.keybag.clone() else { return };
        if self.busy {
            return;
        }
        self.problem = None;
        #[cfg(debug_assertions)]
        if self.demo_hello {
            let dir = self.dir.clone();
            self.spawn(move || Done::Opened(crate::demo::unlock_hello(&dir, &bag)));
            return;
        }
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || Done::Opened(flow::unlock(&session, &dir, &bag, How::Hello)));
    }

    /// Lock now: the plaintext goes from the window and, on a worker, from the session; the keybag stays.
    pub fn lock(&mut self) {
        self.acct.reset();
        // The window only shows "locked" once the session has really let go of its keys. A worker does it
        // (the session may be busy with the network); when none can start, try it here; when neither works the
        // vault stays open with the reason.
        let session = self.session.clone();
        let started = rune::task::spawn("pass-lock", move || flow::lock_session(&session)).is_ok();
        if !started && !flow::try_lock_session(&self.session) {
            self.problem = Some("Beebeeb couldn't lock the vault. It is still open; close the app to be safe.");
            return;
        }
        self.open = None;
        self.selected = None;
        self.pane = Pane::Detail;
        self.draft = Draft::blank();
        self.confirm_delete = false;
        self.gen_out.clear();
        self.import_preview = None;
        self.import_note = None;
        self.quick = false;
        self.quick_query.clear();
        self.search.clear();
        self.revealed.clear();
        self.password.clear();
        self.problem = None;
        self.note = None;
        self.clear_clip = true;
        self.screen = Screen::Locked;
    }


    // -- auto-lock and the frame clock --------------------------------------------------------------------

    pub fn auto_lock_secs(&self) -> Option<f64> {
        AUTO_LOCK[self.auto_lock % AUTO_LOCK.len()]
    }

    pub fn cycle_auto_lock(&mut self) {
        self.auto_lock = (self.auto_lock + 1) % AUTO_LOCK.len();
        self.touch();
    }

    /// Everything the person can edit, folded to a number: a change means they are still here.
    pub(super) fn fingerprint(&self) -> u64 {
        let mut n = self.selected.map_or(0, |i| i as u64 + 1) + (self.pane as u64) * 7 + u64::from(self.quick) * 11;
        let mut add = |e: &TextEdit| n = n.wrapping_mul(31).wrapping_add(e.text.len() as u64 * 17 + e.focus as u64);
        for e in [&self.search, &self.quick_query, &self.import_path, &self.draft.title, &self.draft.url, &self.draft.totp, &self.draft.notes] {
            add(e);
        }
        for f in &self.draft.fields {
            add(&f.name);
            add(&f.value);
        }
        n
    }

    /// One step of the clock: lock when idle for too long, note the wall clock for one-time codes.
    /// True when something the screen shows changed.
    pub fn tick(&mut self, now: f64, unix: u64) -> bool {
        self.now = now;
        let print = self.fingerprint();
        if print != self.print {
            self.print = print;
            self.touch();
        }
        if self.open.is_some() && self.auto_lock_secs().is_some_and(|limit| now - self.last_activity >= limit) {
            self.lock();
            return true;
        }
        let rolled = unix != self.unix;
        self.unix = unix;
        rolled && self.totp_shown()
    }

    /// Seconds until the clock must run again, or `None` when nothing is due.
    pub fn next_due(&self) -> Option<f64> {
        self.open.as_ref()?;
        let lock = self.auto_lock_secs().map(|l| (l - (self.now - self.last_activity)).max(0.1));
        let code = self.totp_shown().then_some(1.0);
        [lock, code].into_iter().flatten().reduce(f64::min)
    }

    pub(super) fn totp_shown(&self) -> bool {
        self.pane == Pane::Detail && self.shown_item().is_some_and(|i| i.totp.is_some())
    }

    pub fn shown_item(&self) -> Option<&Item> {
        self.open.as_ref()?.items.get(self.selected?).map(|(_, i)| i)
    }

    /// The current one-time code and the seconds it has left, for the shown item.
    pub fn totp_now(&self) -> Option<(String, u64)> {
        let t = Totp::parse(self.shown_item()?.totp.as_deref()?).ok()?;
        Some((t.code_at(self.unix), t.remaining(self.unix)))
    }

}
