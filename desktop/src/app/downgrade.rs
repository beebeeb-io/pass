//! State of the downgrade screens (po-24): "Go offline", and "Keep a copy" at sign-out.
//! Steps: the plan, a new vault password, the copy with progress, the verified report (with the optional
//! delete of the account vaults), then sign-out, the local vault and its new master key.

use std::sync::{Arc, Mutex, PoisonError};

use beebeeb_pass::downgrade::DowngradePlan;
use beebeeb_pass::local::LocalRoot;
use beebeeb_pass::patient::Waiting;
use rune::TextEdit;
use zeroize::Zeroizing;

use super::*;
use crate::flow::downgrade::Copied;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownStep {
    /// Offline state: the account password that opens reads for an hour.
    Account,
    /// What would be copied.
    Plan,
    /// The new vault password.
    Password,
    /// The copy runs.
    Running,
    /// Copied and verified; delete choice, then go offline.
    Verified,
}

/// The word that arms deleting the account vaults.
pub const DELETE_WORD: &str = "DELETE";

const PARTLY: &str =
    "Pass couldn't delete every vault from your account. What is left there stays in your account.";

const NOT_OFFLINE: &str = "Going offline isn't finished. Your account was not changed.";

/// A lock ended it before anything changed in the account. The lock screen says it.
pub(super) const CUT_OFFLINE: &str = "Going offline stopped when Pass locked. Your account was not changed. You can start it again in Settings.";

/// The words of a copy or a finish that stopped. The general ones are about signing in and opening a vault.
fn stopped_words(f: &Fail, dir: &std::path::Path) -> &'static str {
    match f {
        Fail::Failed if crate::local::has_local(dir) => super::local::already_local(dir),
        Fail::Failed | Fail::Auth | Fail::WrongKey | Fail::NoPassApi => NOT_OFFLINE,
        f => f.words(),
    }
}

/// The numbers of a finished copy, for the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counted {
    pub items: usize,
    pub attachments: usize,
    /// The entry "Beebeeb Pass" came along too; it is in neither number.
    pub entry: bool,
}

pub struct DowngradeUi {
    pub step: DownStep,
    pub plan: Option<DowngradePlan>,
    /// Another job was running: the plan is loaded when that one ends.
    pub owed: bool,
    pub account: TextEdit,
    pub password: TextEdit,
    pub confirm: TextEdit,
    /// (done, total) of the copy, written by the worker.
    pub progress: Arc<Mutex<(u64, u64)>>,
    /// Whether the copy waits because the server asked it to slow down; stopping it ends the copy.
    pub waiting: Arc<Waiting>,
    pub copied: Option<Copied>,
    /// What the finished copy holds. It stays while "Go offline" is on its way, when `copied` is with the worker.
    pub counted: Option<Counted>,
    /// "Delete these vaults from your Beebeeb account".
    pub delete: bool,
    pub typed: TextEdit,
    /// The sign-out card's checkbox "Keep a copy on this Mac / this PC as an offline vault".
    pub keep_copy: bool,
}

impl Default for DowngradeUi {
    fn default() -> Self {
        Self {
            step: DownStep::Plan,
            plan: None,
            owed: false,
            account: TextEdit::default().secure(),
            password: TextEdit::default().secure(),
            confirm: TextEdit::default().secure(),
            progress: Arc::new(Mutex::new((0, 0))),
            waiting: Arc::default(),
            copied: None,
            counted: None,
            delete: false,
            typed: TextEdit::default(),
            keep_copy: false,
        }
    }
}

impl DowngradeUi {
    fn reset(&mut self) {
        let keep = self.keep_copy;
        *self = Self::default();
        self.keep_copy = keep;
    }

    /// The password gate (core's): long enough, typed twice the same.
    pub fn password_ok(&self) -> bool {
        LocalRoot::password_check(&self.password.text).meets_minimum
            && self.password.text == self.confirm.text
    }

    pub fn password_hint(&self) -> String {
        let e = LocalRoot::password_check(&self.password.text);
        if !e.meets_minimum {
            e.hint.as_str().to_string()
        } else if self.password.text != self.confirm.text {
            "The two passwords are different.".to_string()
        } else {
            String::new()
        }
    }

    /// Go offline is allowed: with the delete choice on, only after DELETE is typed.
    pub fn finish_ok(&self) -> bool {
        self.copied.is_some() && (!self.delete || self.typed.text.trim() == DELETE_WORD)
    }

    pub fn owned_ids(&self) -> Vec<Uuid> {
        self.plan
            .as_ref()
            .map(|p| p.vaults.iter().map(|v| v.id).collect())
            .unwrap_or_default()
    }

    /// What the finished copy holds, and what comes next. `None` while there is no finished copy.
    pub fn copied_words(&self) -> Option<String> {
        let n = self.counted?;
        let s = |n: usize| if n == 1 { "" } else { "s" };
        let entry = if n.entry {
            ", and your Beebeeb Pass entry too"
        } else {
            ""
        };
        Some(format!(
            "{} item{} and {} attachment{} are on {}, byte for byte{entry}. Next, Pass signs out of your account here and opens the copy.",
            n.items,
            s(n.items),
            n.attachments,
            s(n.attachments),
            crate::platform::device_name(),
        ))
    }

    pub fn fraction(&self) -> f32 {
        let (d, t) = *self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        if t == 0 { 0.0 } else { d as f32 / t as f32 }
    }
}

/// Does one of these vaults hold the entry "Beebeeb Pass"? The copy takes it along without counting it.
fn has_key_entry(session: &Shared, vaults: &[Uuid]) -> bool {
    let sess = session.lock().unwrap_or_else(PoisonError::into_inner);
    vaults.iter().any(|v| {
        sess.full_items(v)
            .is_ok_and(|items| items.iter().any(|(_, i)| i.is_key_entry()))
    })
}

impl State {
    /// Entered from Settings "Go offline": load the plan.
    pub(super) fn begin_downgrade(&mut self) {
        if self.downgrade.copied.is_some() {
            // An unused verified copy: its files are strays without a saved root.
            flow::downgrade::discard(&self.dir);
        }
        self.downgrade.reset();
        if self.plan_offline() {
            // Offline: the account password first; the server opens reads for an hour, and then the plan.
            self.downgrade.step = DownStep::Account;
            return;
        }
        self.load_downgrade_plan();
    }

    /// The account password step of "Go offline" in the offline state: check it on a worker, then load the plan.
    pub fn downgrade_account_next(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        if self.downgrade.account.text.is_empty() {
            self.problem = Some("Enter your account password.");
            return;
        }
        let pw = Zeroizing::new(self.downgrade.account.text.clone());
        self.downgrade.account.clear();
        self.problem = None;
        let session = self.session.clone();
        let generation = self.live_gen;
        let visit = self.downgrade.progress.clone();
        self.spawn(move || {
            let result = flow::open_reads(&session, &pw).map_err(|e| flow::reads_fail(&e));
            Done::Apply(Box::new(move |s: &mut State| match result {
                _ if s.locked_since(generation) => {}
                _ if !Arc::ptr_eq(&visit, &s.downgrade.progress) => {}
                Ok(_) => {
                    s.problem = None;
                    s.downgrade.step = DownStep::Plan;
                    s.load_downgrade_plan();
                }
                Err(f) => s.problem = Some(f.words()),
            }))
        });
    }

    pub(super) fn load_downgrade_plan(&mut self) {
        self.downgrade.owed = self.busy;
        if self.busy {
            return;
        }
        self.downgrade.waiting = self.session_waiting();
        let session = self.session.clone();
        let generation = self.live_gen;
        // Every visit has its own.
        let visit = self.downgrade.progress.clone();
        self.spawn(move || {
            let result = flow::downgrade::plan(&session);
            Done::Apply(Box::new(move |s: &mut State| match result {
                _ if s.locked_since(generation) => {}
                // Cancelled meanwhile. Back again already: that visit's own plan is `owed`.
                _ if !Arc::ptr_eq(&visit, &s.downgrade.progress) => {}
                Ok(p) => {
                    s.problem = None;
                    s.downgrade.plan = Some(p);
                }
                Err(f) => s.problem = Some(stopped_words(&f, &s.dir)),
            }))
        });
    }

    /// A lock or a sign-out ends "Go offline" and "Turn on sync": a running copy stops at its next request, an unused
    /// one goes, and so does what was typed. What "Turn on sync" copied is in the journal: the next unlock offers to
    /// finish it.
    pub(super) fn drop_copies(&mut self) {
        self.waiting.stop();
        if self.downgrade.copied.is_some() {
            flow::downgrade::discard(&self.dir);
        }
        self.downgrade.reset();
        self.upgrade.reset();
    }

    /// The sign-out card's checkbox.
    pub fn toggle_keep_copy(&mut self) {
        self.downgrade.keep_copy = !self.downgrade.keep_copy;
    }

    /// "Sign out" on the card with the box ticked: the copy comes first; the sign-out follows it.
    pub fn sign_out_keeping_a_copy(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        self.acct.confirm = None;
        if self.back_to_editor() {
            return;
        }
        self.begin_downgrade();
        self.screen = Screen::Downgrade;
    }

    /// Plan step: Continue.
    pub fn downgrade_plan_next(&mut self) {
        if self.busy {
            return;
        }
        if self.downgrade.owned_ids().is_empty() {
            self.problem = Some("There are no vaults of yours to copy.");
            return;
        }
        self.problem = None;
        self.downgrade.step = DownStep::Password;
    }

    /// Password step: Continue starts the copy on a worker.
    pub fn downgrade_start(&mut self) {
        if self.busy {
            return;
        }
        if !self.downgrade.password_ok() {
            self.problem = Some("Choose a password that passes, and type it twice.");
            return;
        }
        if crate::local::has_local(&self.dir) {
            self.problem = Some(super::local::already_local(&self.dir));
            return;
        }
        self.problem = None;
        let password = Zeroizing::new(self.downgrade.password.text.clone());
        let ids = self.downgrade.owned_ids();
        let session = self.session.clone();
        let dir = self.dir.clone();
        let progress = self.downgrade.progress.clone();
        self.downgrade.waiting = self.session_waiting();
        let waker = self.waker.clone();
        *progress.lock().unwrap_or_else(PoisonError::into_inner) = (0, 0);
        self.downgrade.counted = None;
        self.downgrade.step = DownStep::Running;
        let generation = self.live_gen;
        self.spawn(move || {
            let result = flow::downgrade::run(&session, &dir, password, &ids, &mut |p| {
                *progress.lock().unwrap_or_else(PoisonError::into_inner) = (p.done, p.total);
                if let Some(w) = &waker {
                    w();
                }
            });
            let entry = result.is_ok() && has_key_entry(&session, &ids);
            Done::Apply(Box::new(move |s: &mut State| match result {
                // Locked meanwhile: the copy goes too, as it does when the lock finds one.
                _ if s.locked_since(generation) => flow::downgrade::discard(&s.dir),
                Ok(copied) => {
                    s.problem = None;
                    s.downgrade.password.clear();
                    s.downgrade.confirm.clear();
                    s.downgrade.counted = Some(Counted {
                        items: copied.report.items_ok,
                        attachments: copied.report.attachments_ok,
                        entry,
                    });
                    s.downgrade.copied = Some(copied);
                    s.downgrade.step = DownStep::Verified;
                }
                Err(f) => {
                    s.downgrade.step = DownStep::Password;
                    s.problem = Some(stopped_words(&f, &s.dir));
                }
            }))
        });
    }

    /// The person ends the wait for the server: the copy stops and nothing of it stays.
    pub fn downgrade_stop_waiting(&mut self) {
        self.downgrade.waiting.stop();
    }

    /// The delete choice on the verified step. Not offered while the account holds a file the copy lacks,
    /// nor while the plan has ended (the server refuses the delete).
    pub fn downgrade_toggle_delete(&mut self) {
        if self.plan_ended()
            || self
                .downgrade
                .copied
                .as_ref()
                .is_some_and(|c| !c.missing.is_empty())
        {
            return;
        }
        self.downgrade.delete = !self.downgrade.delete;
        self.downgrade.typed.clear();
    }

    /// Verified step: "Go offline". Delete (if chosen) and save the root on a worker; then sign out, open the
    /// local vault and show the new master key. Sign-out happens only after a verified copy.
    pub fn downgrade_finish(&mut self) {
        if self.busy || !self.downgrade.finish_ok() {
            return;
        }
        let Some(copied) = self.downgrade.copied.take() else {
            return;
        };
        self.problem = None;
        let delete = self.downgrade.delete.then(|| copied.revisions.clone());
        let session = self.session.clone();
        let dir = self.dir.clone();
        let generation = self.live_gen;
        self.spawn(move || {
            // A lock from here on takes it out of the session, and ending the sign-in needs it.
            let token = session
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .token();
            let step = flow::downgrade::finish(&session, &dir, &copied.file, delete.as_deref());
            Done::Apply(Box::new(move |s: &mut State| match step {
                Ok(()) => {
                    s.downgrade_go_local(copied.root, None, s.locked_since(generation), token)
                }
                // There is no way back to the account's vaults: the copy has everything, so it goes on with that.
                Err(flow::downgrade::Finish::Partly) => s.downgrade_go_local(
                    copied.root,
                    Some(PARTLY),
                    s.locked_since(generation),
                    token,
                ),
                // Locked meanwhile and nothing changed: the account's vault stays the one here.
                Err(_) if s.locked_since(generation) => {
                    flow::downgrade::discard(&s.dir);
                    s.cut_off(CUT_OFFLINE);
                }
                Err(flow::downgrade::Finish::Changed) => {
                    // The account changed after the copy; nothing was deleted. Copy again.
                    flow::downgrade::discard(&s.dir);
                    s.downgrade.step = DownStep::Password;
                    s.downgrade.delete = false;
                    s.downgrade.typed.clear();
                    s.problem = Some(
                        "A vault changed while it was copied. Nothing was deleted; copy it again.",
                    );
                }
                Err(flow::downgrade::Finish::Fail(f)) => {
                    s.downgrade.copied = Some(copied);
                    s.problem = Some(stopped_words(&f, &s.dir));
                }
            }))
        });
    }

    /// The copy is saved: the existing sign-out, then the local vault with its new master key. `left` says what stayed in
    /// the account. After a lock (`locked`) it stops at the copy's lock screen; its new password opens it. `token` is the
    /// account's, from before that lock.
    fn downgrade_go_local(
        &mut self,
        root: LocalRoot,
        left: Option<&'static str>,
        locked: bool,
        token: Option<String>,
    ) {
        self.sign_out_with(token);
        self.downgrade.reset();
        if locked {
            self.local.file = flow::local::load_file(&self.dir);
            self.screen = Screen::Locked;
            self.problem = left;
            return;
        }
        // After the sign-out, which counts as a lock.
        let generation = self.live_gen;
        let session = self.session.clone();
        let dir = self.dir.clone();
        self.spawn(move || {
            let result = flow::downgrade::reopen(&session, &dir, root).and_then(|o| {
                let file = flow::local::load_file(&dir).ok_or(Fail::Disk)?;
                let words = flow::local::phrase_words(&session, &dir)?;
                Ok((o, file, words))
            });
            Done::Apply(Box::new(move |s: &mut State| match result {
                Ok((_, file, _)) if s.locked_since(generation) => {
                    s.local.file = Some(file);
                    s.stay_locked();
                    s.problem = left;
                }
                Ok((opened, file, words)) => {
                    s.local.file = Some(file);
                    s.opened(opened);
                    // On the words' card now, and above the list after it.
                    s.problem = left;
                    s.note = left.map(str::to_string);
                    s.local.words = words;
                    s.local.saved_ack = false;
                    s.local.step = LocalStep::Phrase;
                    s.screen = Screen::Local;
                }
                Err(f) => {
                    // Signed out and the copy is saved: it opens with the new password.
                    s.local.file = flow::local::load_file(&dir);
                    s.screen = Screen::Locked;
                    s.problem = Some(f.words());
                }
            }))
        });
    }

    /// Cancel / back: drop an unused copy and return to the vault.
    pub fn close_downgrade(&mut self) {
        // Also while "Go offline" is on its way: what it does cannot be called back.
        if self.busy && matches!(self.downgrade.step, DownStep::Running | DownStep::Verified) {
            return;
        }
        self.touch();
        self.problem = None;
        self.waiting.stop();
        if self.downgrade.copied.is_some() {
            flow::downgrade::discard(&self.dir);
        }
        self.downgrade.reset();
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keybag::Keybag;
    use crate::net::{Backend, fake::Server};
    use beebeeb_core::recovery::generate_recovery_phrase;
    use beebeeb_pass::api::{Role, VaultList};
    use beebeeb_pass::error::TransportError;
    use beebeeb_pass::model::{Item, ItemType, VaultMeta};
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    const PW: &str = "a brand new offline password 42!";

    /// The fake server, plus: some vaults are shared with the person (role Viewer), deleted vaults vanish
    /// from the list, and the item reads can be made to fail.
    #[derive(Clone, Default)]
    struct Fx {
        inner: Server,
        viewer: Arc<Mutex<Vec<Uuid>>>,
        deleted: Arc<Mutex<Vec<Uuid>>>,
        break_items: Arc<AtomicBool>,
    }

    impl Backend for Fx {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            if method == "DELETE"
                && path.starts_with("/v1/pass/vaults/")
                && !path.contains("/items")
            {
                let id = path["/v1/pass/vaults/".len()..]
                    .split('?')
                    .next()
                    .and_then(|i| i.parse().ok())
                    .unwrap();
                self.deleted.lock().unwrap().push(id);
                return Ok((200, "{}".into()));
            }
            if method == "GET"
                && path
                    .split('?')
                    .next()
                    .is_some_and(|p| p.ends_with("/items"))
                && self.break_items.load(Ordering::SeqCst)
            {
                return Ok((500, "{}".into()));
            }
            let (status, text) = self.inner.call(method, path, body)?;
            if method == "GET" && path == "/v1/pass/vaults" {
                let mut l: VaultList = serde_json::from_str(&text).unwrap();
                l.vaults
                    .retain(|v| !self.deleted.lock().unwrap().contains(&v.id));
                for v in &mut l.vaults {
                    if self.viewer.lock().unwrap().contains(&v.id) {
                        v.role = Role::Viewer;
                    }
                }
                return Ok((status, serde_json::to_string(&l).unwrap()));
            }
            Ok((status, text))
        }
        fn set_token(&self, t: Option<&str>) {
            self.inner.set_token(t)
        }
    }

    /// Polls until the worker is done; ceiling 120 s, override with BB_TEST_WORKER_WAIT_SECS.
    fn settle(s: &mut State) {
        let secs = std::env::var("BB_TEST_WORKER_WAIT_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(120);
        let end = std::time::Instant::now() + Duration::from_secs(secs);
        loop {
            s.drain();
            if !s.busy {
                return;
            }
            if std::time::Instant::now() >= end {
                panic!("the worker never finished within {secs} s");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Signed in on a fake server with 2 owned vaults (Personal, Work) and 1 shared (Family), 3 owned items.
    fn account() -> (State, Fx, BTreeMap<Uuid, Item>) {
        let fx = Fx::default();
        let dir = std::env::temp_dir().join(format!("bbpass-down-{}", Uuid::new_v4()));
        let mut s = State::with(dir, Net::new(fx.clone()), "http://test/api".into(), false);
        let (phrase, _) = generate_recovery_phrase().unwrap();
        fx.inner.seed_phrase(&phrase);
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "guus@beebeeb.io".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::Recovery;
        s.phrase.text = phrase;
        s.submit_recovery();
        settle(&mut s);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        let personal = s.open.as_ref().unwrap().vault_id;
        let make = |name: &str| {
            let mut g = s.session.lock().unwrap();
            g.with_parts(|auth, c| {
                crate::net::block_on(c.create_new_vault(
                    auth.pass_root().unwrap(),
                    &VaultMeta {
                        name: name.into(),
                        icon: String::new(),
                        color: String::new(),
                    },
                ))
                .unwrap()
                .0
            })
        };
        let work = make("Work");
        let family = make("Family");
        fx.viewer.lock().unwrap().push(family);
        let mut want = BTreeMap::new();
        for (v, title) in [
            (personal, "GitHub"),
            (personal, "Router"),
            (work, "Wiki"),
            (family, "Shared"),
        ] {
            let id = Uuid::new_v4();
            let mut it = Item::new(ItemType::Login, title, 5);
            it.notes = format!("note for {title}");
            flow::save(&s.session, &s.dir, v, id, it.clone()).unwrap();
            if v != family {
                want.insert(id, it);
            }
        }
        (s, fx, want)
    }

    fn to_verified(s: &mut State) {
        s.start_downgrade();
        settle(s);
        s.downgrade_plan_next();
        s.downgrade.password.replace_text(PW.to_string());
        s.downgrade.confirm.replace_text(PW.to_string());
        s.downgrade_start();
        settle(s);
    }

    fn local_items(s: &State) -> BTreeMap<Uuid, Item> {
        let g = s.session.lock().unwrap();
        let mut got = BTreeMap::new();
        for (id, _, _) in g.vaults() {
            for (i, it) in g.view_vault(&id).unwrap().items {
                got.insert(i, it);
            }
        }
        got
    }

    #[test]
    fn two_owned_copied_one_shared_skipped_and_the_local_vault_opens() {
        let (mut s, fx, want) = account();
        s.start_downgrade();
        settle(&mut s);
        let p = s.downgrade.plan.as_ref().unwrap();
        assert_eq!(p.vaults.len(), 2);
        assert_eq!(p.skipped_shared.len(), 1);
        assert_eq!(p.skipped_shared[0].1, "Family");
        s.downgrade_plan_next();
        s.downgrade.password.replace_text(PW.to_string());
        s.downgrade.confirm.replace_text(PW.to_string());
        s.downgrade_start();
        settle(&mut s);
        assert_eq!(s.downgrade.step, DownStep::Verified, "{:?}", s.problem);
        let rep = &s.downgrade.copied.as_ref().unwrap().report;
        assert_eq!((rep.items_ok, rep.items_total), (3, 3));
        let counted = s.downgrade.counted.unwrap();
        assert_eq!((counted.items, counted.attachments), (3, 0));
        assert!(
            Keybag::load(&s.dir).is_some(),
            "still signed in before the verify is accepted"
        );
        s.downgrade_finish();
        assert_eq!(
            s.downgrade.counted,
            Some(counted),
            "the numbers stay while it runs"
        );
        settle(&mut s);
        assert!(Keybag::load(&s.dir).is_none(), "the keybag is gone");
        assert!(!s.session.lock().unwrap().auth().is_signed_in());
        assert_eq!((s.screen, s.local.step), (Screen::Local, LocalStep::Phrase));
        assert_eq!(s.local.words.len(), 12);
        assert!(s.is_local());
        let file = flow::local::load_file(&s.dir).unwrap();
        assert!(LocalRoot::open_password(&file, PW).is_ok());
        assert_eq!(local_items(&s), want);
        let names: Vec<_> = s
            .session
            .lock()
            .unwrap()
            .vaults()
            .into_iter()
            .map(|v| v.1)
            .collect();
        assert!(
            !names.contains(&"Family".to_string()) && names.len() == 2,
            "{names:?}"
        );
        assert!(
            fx.deleted.lock().unwrap().is_empty(),
            "no delete choice: the account keeps its vaults"
        );
    }

    #[test]
    fn the_delete_choice_needs_the_typed_word_and_removes_only_owned_vaults() {
        let (mut s, fx, _) = account();
        to_verified(&mut s);
        s.downgrade_toggle_delete();
        s.downgrade.typed.replace_text("delete".to_string());
        s.downgrade_finish();
        assert!(!s.busy && s.downgrade.step == DownStep::Verified);
        assert!(fx.deleted.lock().unwrap().is_empty());
        s.downgrade.typed.replace_text(DELETE_WORD.to_string());
        s.downgrade_finish();
        settle(&mut s);
        assert_eq!(fx.deleted.lock().unwrap().len(), 2);
        assert_eq!(s.screen, Screen::Local);
        assert!(Keybag::load(&s.dir).is_none());
    }

    #[test]
    fn a_failed_run_leaves_the_account_session_as_it_was() {
        let (mut s, fx, _) = account();
        s.start_downgrade();
        settle(&mut s);
        s.downgrade_plan_next();
        s.downgrade.password.replace_text(PW.to_string());
        s.downgrade.confirm.replace_text(PW.to_string());
        fx.break_items.store(true, Ordering::SeqCst);
        s.downgrade_start();
        settle(&mut s);
        assert_eq!(
            (s.screen, s.downgrade.step),
            (Screen::Downgrade, DownStep::Password)
        );
        assert!(s.problem.is_some());
        assert!(s.downgrade.copied.is_none());
        assert!(!s.dir.join("local").exists() && !crate::local::has_local(&s.dir));
        assert!(s.session.lock().unwrap().auth().is_signed_in());
        assert!(Keybag::load(&s.dir).is_some());
        assert!(fx.deleted.lock().unwrap().is_empty());
        // and a retry works once the server answers
        fx.break_items.store(false, Ordering::SeqCst);
        s.downgrade_start();
        settle(&mut s);
        assert_eq!(s.downgrade.step, DownStep::Verified, "{:?}", s.problem);
    }

    #[test]
    fn cancel_after_the_copy_removes_it() {
        let (mut s, _fx, _) = account();
        to_verified(&mut s);
        assert!(s.dir.join("local").exists());
        s.close_downgrade();
        assert!(!s.dir.join("local").exists());
        assert_eq!(s.screen, Screen::Vault);
        assert!(Keybag::load(&s.dir).is_some());
    }

    #[test]
    fn a_lock_during_going_offline_says_so() {
        let (mut s, _fx, _) = account();
        to_verified(&mut s);
        assert!(s.dir.join("local").exists());
        s.lock();
        assert_eq!(s.lock_ui.missed.as_deref(), Some(CUT_OFFLINE));
        assert!(!s.dir.join("local").exists());
    }

    #[test]
    fn po90_the_root_is_saved_before_any_vault_is_deleted() {
        let (s, fx, _) = account();
        let dir = std::env::temp_dir().join(format!("bbpass-po90-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // A file where the local folder must go: the root cannot be saved.
        std::fs::write(dir.join("local"), b"x").unwrap();
        let (_root, file) = LocalRoot::create(PW, 0).unwrap();
        let revs = vec![beebeeb_pass::downgrade::CopiedRevision {
            id: Uuid::new_v4(),
            vault: 1,
            items: 1,
        }];
        let out = flow::downgrade::finish(&s.session, &dir, &file, Some(&revs));
        assert_eq!(out, Err(flow::downgrade::Finish::Fail(Fail::Disk)));
        assert!(fx.deleted.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn po90_a_vault_changed_after_the_copy_is_not_deleted() {
        let (mut s, fx, _) = account();
        to_verified(&mut s);
        assert_eq!(s.downgrade.step, DownStep::Verified, "{:?}", s.problem);
        let personal = s.downgrade.copied.as_ref().unwrap().vaults[0];
        flow::save(
            &s.session,
            &s.dir,
            personal,
            Uuid::new_v4(),
            Item::new(ItemType::Login, "added later", 9),
        )
        .unwrap();
        s.downgrade_toggle_delete();
        s.downgrade.typed.replace_text(DELETE_WORD.to_string());
        s.downgrade_finish();
        settle(&mut s);
        assert!(fx.deleted.lock().unwrap().is_empty(), "nothing deleted");
        assert_eq!(s.downgrade.step, DownStep::Password);
        assert!(s.downgrade.copied.is_none() && s.problem.is_some());
        assert!(!crate::local::has_local(&s.dir) && !s.dir.join("local").exists());
        assert!(s.session.lock().unwrap().auth().is_signed_in());
        // and the new copy takes the change along
        s.downgrade.password.replace_text(PW.to_string());
        s.downgrade.confirm.replace_text(PW.to_string());
        s.downgrade_start();
        settle(&mut s);
        let rep = &s.downgrade.copied.as_ref().unwrap().report;
        assert_eq!(rep.items_total, 4);
    }

    #[test]
    fn po90_stray_local_files_do_not_survive_a_downgrade() {
        let (mut s, _fx, _) = account();
        let stray = s.dir.join("local").join("stray.bin");
        std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
        std::fs::write(&stray, b"orphan").unwrap();
        to_verified(&mut s);
        assert_eq!(s.downgrade.step, DownStep::Verified, "{:?}", s.problem);
        assert!(!stray.exists());
    }

    #[test]
    fn po90_starting_over_discards_an_unused_copy() {
        let (mut s, _fx, _) = account();
        to_verified(&mut s);
        assert!(s.dir.join("local").exists());
        s.begin_downgrade();
        assert!(s.downgrade.copied.is_none());
        assert!(!s.dir.join("local").exists());
        settle(&mut s);
    }
}
