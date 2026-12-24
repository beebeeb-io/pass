//! "Turn on sync": the local vault becomes an account vault. State machine of the screens; the work itself is
//! `flow::upgrade` (prove, plan, run, finalize). The local vault stays unlocked and unchanged until `finalize`.

#[allow(unused_imports)]
use super::*;

use std::cell::OnceCell;
use std::sync::atomic::{AtomicU64, Ordering};

use beebeeb_pass::patient::Waiting;
use beebeeb_pass::upgrade::{DuplicateRule, Journal, Progress, Target, UpgradePlan, VerifyReport};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpStep {
    /// What sync needs; sign in, get Beebeeb, show the phrase. A pending journal shows "Finish turning on sync".
    #[default]
    Intro,
    /// Signed in: prove this vault's phrase (or the account's) opens the account.
    Prove,
    Preview,
    /// Keep as a separate vault, or merge into one of the account's.
    Choose,
    Duplicates,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Separate,
    Merge,
}

/// Progress of the running job, written by the worker, read when the bar is drawn.
#[derive(Default)]
pub struct Bar {
    pub done: AtomicU64,
    pub total: AtomicU64,
}

#[derive(Default)]
pub struct UpgradeUi {
    /// The person started "Turn on sync" and the sign-in screens are theirs for this purpose.
    pub active: bool,
    pub resume: bool,
    /// The account's only vault has no live item: Keep separate / Merge is skipped.
    pub only_empty: bool,
    /// The account's own vaults that others are in or invited to.
    pub shared: Vec<Uuid>,
    /// The choice puts items into one of those: where they go and its name, for the question before the copy.
    pub ask_shared: Option<(Target, String)>,
    pub step: UpStep,
    pub account_phrase: TextEdit,
    pub plan: Option<UpgradePlan>,
    pub pick: Option<Pick>,
    pub merge_into: Option<Uuid>,
    pub report: Option<VerifyReport>,
    /// The last run stopped because Beebeeb could not be reached.
    pub dropped: bool,
    pub bar: Arc<Bar>,
    /// Whether the run waits because the server asked it to slow down.
    pub waiting: Arc<Waiting>,
    /// What the journal on disk says, read once per visit to the intro.
    pub probe: OnceCell<Option<Journal>>,
}

impl UpgradeUi {
    pub(super) fn reset(&mut self) {
        self.account_phrase.clear();
        *self = UpgradeUi::default();
    }

    /// An unfinished upgrade on disk (read once; `State::check_pending_upgrade` re-reads).
    pub fn pending(&self, dir: &std::path::Path) -> Option<&Journal> {
        self.probe
            .get_or_init(|| flow::upgrade::pending(dir))
            .as_ref()
    }

    /// The name of the vault `target` writes to that others can read, if any: the one a merge goes into, or one the
    /// account still has of these vaults, which a separate copy goes back into.
    fn shared_vault(&self, target: &Target) -> Option<String> {
        let plan = self.plan.as_ref()?;
        let goes_into = |id: &Uuid| match target {
            Target::Merge { into } => id == into,
            Target::Separate => plan.already_in_account.contains(id),
        };
        plan.account_vaults
            .iter()
            .find(|v| self.shared.contains(&v.id) && goes_into(&v.id))
            .map(|v| v.name.clone())
    }

    /// Continue is enabled once one card is chosen (and, for Merge, a vault).
    pub fn choice_ready(&self) -> bool {
        match self.pick {
            Some(Pick::Separate) => true,
            Some(Pick::Merge) => self.merge_into.is_some(),
            None => false,
        }
    }

    /// (done, total) of the last run, if core reported a count.
    pub fn progress(&self) -> Option<(u64, u64)> {
        let total = self.bar.total.load(Ordering::Relaxed);
        (total > 0).then(|| (self.bar.done.load(Ordering::Relaxed).min(total), total))
    }

    pub fn fraction(&self) -> f32 {
        let total = self.bar.total.load(Ordering::Relaxed);
        if total == 0 {
            return 0.0;
        }
        (self.bar.done.load(Ordering::Relaxed) as f32 / total as f32).min(1.0)
    }
}

/// An account with no vault has nothing to choose between. (An account whose only vault is empty is told apart by
/// `only_empty`; the plan does not say how full a vault is.)
pub fn skips_choice(plan: &UpgradePlan) -> bool {
    plan.account_vaults.is_empty()
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The preview's two lines.
pub fn preview_lines(plan: &UpgradePlan) -> (String, Option<String>) {
    let items: usize = plan.vaults.iter().map(|v| v.items).sum();
    let keys: usize = plan.vaults.iter().map(|v| v.passkeys).sum();
    let bytes: u64 = plan.vaults.iter().map(|v| v.attachment_bytes).sum();
    let past: usize = plan.vaults.iter().map(|v| v.history_dropped).sum();
    let up = format!(
        "{}, {}, {}, {:.1} MB attachments will be uploaded, encrypted on this computer. Beebeeb can't read them.",
        plural(plan.vaults.len(), "vault", "vaults"),
        plural(items, "item", "items"),
        plural(keys, "passkey", "passkeys"),
        bytes as f64 / 1_048_576.0,
    );
    let hist = (past > 0).then(|| {
        format!(
            "{} stay on this computer only.",
            plural(past, "past version", "past versions")
        )
    });
    (up, hist)
}

/// The line on the card "Keep as a separate vault".
pub fn separate_line(plan: &UpgradePlan) -> String {
    let kept = |v: &&beebeeb_pass::sync::VaultInfo| plan.already_in_account.contains(&v.id);
    match (plan.account_vaults.iter().find(kept), plan.vaults.len()) {
        (None, _) => "Your vault is added next to the others.".into(),
        (Some(v), 1) => format!(
            "'{}' is already in your account. Your items go into that vault.",
            v.name
        ),
        _ => "Vaults your account already has are updated, not added again.".into(),
    }
}

const NOT_FINISHED: &str = "The copy isn't finished. Nothing was removed from this computer.";
const WRONG_PHRASE: &str = "That phrase doesn't belong to this account. Nothing was uploaded.";

impl State {
    /// Re-read the journal: call at app start (a pending upgrade shows "Finish turning on sync").
    pub fn check_pending_upgrade(&mut self) {
        self.upgrade.probe = OnceCell::new();
        let _ = self.upgrade.pending(&self.dir.clone());
    }

    /// A local vault just unlocked: an unfinished upgrade on disk opens the intro in its pending form.
    /// "Not now" goes to the vault; the next unlock asks again.
    pub(super) fn land_pending_upgrade(&mut self) {
        if !self.is_local() || self.upgrade.active {
            return;
        }
        self.upgrade.reset();
        self.check_pending_upgrade();
        if self.upgrade.pending(&self.dir.clone()).is_some() {
            self.screen = Screen::Upgrade;
        }
    }

    /// Intro: "I have an account: sign in". The local vault stays unlocked behind the sign-in screens.
    pub fn up_sign_in(&mut self) {
        self.upgrade.active = true;
        self.upgrade.resume = false;
        self.go_sign_in();
    }

    /// Intro with a pending journal: "Finish turning on sync" signs in again, proves, and runs the rest.
    pub fn up_resume(&mut self) {
        self.upgrade.active = true;
        self.upgrade.resume = true;
        self.go_sign_in();
    }

    /// `pass_on`, while upgrading: the account is signed in and has Pass; next is the proof.
    pub(super) fn upgrade_signed_in(&mut self) {
        self.problem = None;
        self.upgrade.step = UpStep::Prove;
        self.screen = Screen::Upgrade;
    }

    fn ending_session(&mut self) {
        let session = self.session.clone();
        self.spawn(move || {
            // Only the account sign-in ends; the local vault keeps its client and its keys.
            flow::upgrade::end_account(&session);
            Done::Apply(Box::new(|_: &mut State| {}))
        });
    }

    /// "Cancel"/"Not now"/"Back": before Run nothing was changed. The half session ends, the local vault stays.
    pub fn up_cancel(&mut self) {
        if self.upgrade.step == UpStep::Running && self.busy {
            return;
        }
        let signed_in = self.upgrade.step != UpStep::Intro;
        self.upgrade.reset();
        self.signin_password = None;
        self.phrase.clear();
        self.problem = None;
        if signed_in {
            self.ending_session();
        }
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }

    /// Failed > "Try again": the run resumes through core with what the journal decided.
    pub fn up_try_again(&mut self) {
        if self.busy || self.upgrade.step != UpStep::Failed {
            return;
        }
        self.check_pending_upgrade();
        let saved = self.upgrade.pending(&self.dir.clone()).cloned();
        match saved {
            Some(j) if j.target.is_some() => {
                let t = j.target.unwrap_or(Target::Separate);
                self.start_run(t, j.rule.unwrap_or(DuplicateRule::KeepBoth));
            }
            _ => {
                self.problem = None;
                self.upgrade.step = UpStep::Preview;
            }
        }
    }

    /// Failed > "Start over": the journal goes, what was copied stays in the account, the local vault
    /// is untouched, and the choices start again from the preview.
    pub fn up_start_over(&mut self) {
        if self.busy || self.upgrade.step != UpStep::Failed {
            return;
        }
        self.start_over();
    }

    fn start_over(&mut self) {
        let dir = self.dir.clone();
        self.problem = None;
        self.spawn(move || {
            let result = flow::upgrade::start_over(&dir);
            Done::Apply(Box::new(move |s: &mut State| match result {
                Ok(()) => {
                    s.check_pending_upgrade();
                    s.upgrade.resume = false;
                    s.upgrade.pick = None;
                    s.upgrade.merge_into = None;
                    s.upgrade.report = None;
                    s.upgrade.step = if s.upgrade.plan.is_some() {
                        UpStep::Preview
                    } else {
                        UpStep::Prove
                    };
                }
                Err(f) => s.problem = Some(f.words()),
            }))
        });
    }

    /// Pass is off for the account being used to upgrade: back to the local vault, with a line saying why.
    pub(super) fn upgrade_not_enabled(&mut self) {
        self.upgrade.reset();
        self.signin_password = None;
        self.ending_session();
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
        self.note =
            Some("Pass isn't enabled for that account yet. Your vault is unchanged.".into());
    }

    /// Prove: `own` uses this vault's phrase; otherwise the account's phrase from the field.
    pub fn up_prove(&mut self, own: bool) {
        if self.busy || !self.upgrade.active {
            return;
        }
        let words = if own {
            None
        } else {
            let w = Zeroizing::new(self.upgrade.account_phrase.text.trim().to_string());
            if w.is_empty() {
                self.problem = Some("Enter your account's recovery phrase.");
                return;
            }
            Some(w)
        };
        self.upgrade.account_phrase.clear();
        self.problem = None;
        let session = self.session.clone();
        self.spawn(move || {
            let result = flow::upgrade::prove(&session, words.as_deref().map(String::as_str));
            Done::Apply(Box::new(move |s: &mut State| s.prove_done(result)))
        });
    }

    pub(crate) fn prove_done(&mut self, result: Result<(), Fail>) {
        if !self.upgrade.active {
            return;
        }
        match result {
            // Core's plan says whether the roots are the same; a different root re-wraps the keys.
            Ok(()) => self.plan_for(None),
            Err(Fail::WrongKey) => self.problem = Some(WRONG_PHRASE),
            Err(f) => self.problem = Some(f.words()),
        }
    }

    fn plan_for(&mut self, target: Option<Target>) {
        let session = self.session.clone();
        self.spawn(move || {
            let mut shared = Vec::new();
            let result = flow::upgrade::plan(&session, target.as_ref()).and_then(|p| {
                shared = flow::upgrade::shared_vaults(&session, &p)?;
                Ok(p)
            });
            // Only the first plan with exactly one account vault needs the question; a failed read shows the cards.
            let only_empty = match (&target, &result) {
                (None, Ok(p)) if p.account_vaults.len() == 1 => {
                    flow::upgrade::account_vault_empty(&session, p.account_vaults[0].id)
                        .unwrap_or(false)
                }
                _ => false,
            };
            Done::Apply(Box::new(move |s: &mut State| {
                s.upgrade.only_empty = only_empty;
                s.upgrade.shared = shared;
                s.plan_done(target, result)
            }))
        });
    }

    pub(crate) fn plan_done(&mut self, target: Option<Target>, result: Result<UpgradePlan, Fail>) {
        if !self.upgrade.active {
            return;
        }
        let plan = match result {
            Ok(p) => p,
            Err(f) => {
                self.problem = Some(f.words());
                return;
            }
        };
        match target {
            // The first plan: the preview (or, on resume, straight on with what the journal decided).
            None => {
                self.problem = None;
                self.upgrade.plan = Some(plan);
                match self.resumed() {
                    // The vault may have been shared since the choice was made.
                    Some((t, rule)) => match self.upgrade.shared_vault(&t) {
                        Some(name) => self.upgrade.ask_shared = Some((t, name)),
                        None => self.start_run(t, rule),
                    },
                    None => self.upgrade.step = UpStep::Preview,
                }
            }
            Some(t) => {
                self.upgrade.plan = Some(plan);
                self.chosen(t);
            }
        }
    }

    /// What the journal decided, for "Finish turning on sync".
    fn resumed(&self) -> Option<(Target, DuplicateRule)> {
        let saved = self.upgrade.pending(&self.dir)?;
        let target = saved.target.clone().filter(|_| self.upgrade.resume)?;
        Some((target, saved.rule.unwrap_or(DuplicateRule::KeepBoth)))
    }

    /// Where the items go is chosen: first the question when others can see that vault.
    fn chosen(&mut self, target: Target) {
        match self.upgrade.shared_vault(&target) {
            Some(name) => self.upgrade.ask_shared = Some((target, name)),
            None => self.go_on(target),
        }
    }

    /// The answer to that question. No: back to the choice, nothing was copied. A resumed run already has its choice: yes
    /// goes on with it, no drops it.
    pub fn up_shared(&mut self, yes: bool) {
        let Some((target, _)) = self.upgrade.ask_shared.take() else {
            return;
        };
        match (self.resumed(), yes) {
            (Some((t, rule)), true) => self.start_run(t, rule),
            (Some(_), false) => self.start_over(),
            (None, true) => self.go_on(target),
            (None, false) => {}
        }
    }

    /// The person ends the wait for the server: the run stops, and Try again goes on where it stopped.
    pub fn up_stop_waiting(&mut self) {
        self.upgrade.waiting.stop();
    }

    /// Duplicates of a merge need a rule first.
    fn go_on(&mut self, target: Target) {
        let dups = self
            .upgrade
            .plan
            .as_ref()
            .is_some_and(|p| !p.duplicates.is_empty());
        if dups && target != Target::Separate {
            self.upgrade.step = UpStep::Duplicates;
        } else {
            self.start_run(target, DuplicateRule::KeepBoth);
        }
    }

    /// Preview > Continue.
    pub fn up_preview_continue(&mut self) {
        if self.busy {
            return;
        }
        let plan = self.upgrade.plan.as_ref();
        // One vault here and an empty one there that only this person can open: they become one, instead of two with
        // the same name.
        let empty = plan
            .filter(|p| self.upgrade.only_empty && p.vaults.len() == 1)
            .and_then(|p| p.account_vaults.first())
            .filter(|v| v.role == beebeeb_pass::api::Role::Owner)
            .filter(|v| !self.upgrade.shared.contains(&v.id))
            .map(|v| v.id);
        if let Some(into) = empty {
            self.chosen(Target::Merge { into });
        } else if self.upgrade.only_empty || plan.is_some_and(skips_choice) {
            self.chosen(Target::Separate);
        } else {
            self.upgrade.step = UpStep::Choose;
        }
    }

    pub fn up_pick(&mut self, pick: Pick) {
        self.upgrade.pick = Some(pick);
        // One vault in the account: the card names it, and choosing the card is choosing it.
        if pick == Pick::Merge
            && self.upgrade.merge_into.is_none()
            && let Some(p) = &self.upgrade.plan
            && let [only] = p.account_vaults.as_slice()
        {
            self.upgrade.merge_into = Some(only.id);
        }
    }

    pub fn up_pick_vault(&mut self, id: Uuid) {
        self.upgrade.pick = Some(Pick::Merge);
        self.upgrade.merge_into = Some(id);
    }

    /// Choose > Continue (disabled until a card is chosen).
    pub fn up_choose_continue(&mut self) {
        if self.busy || !self.upgrade.choice_ready() {
            return;
        }
        match (self.upgrade.pick, self.upgrade.merge_into) {
            (Some(Pick::Merge), Some(into)) => self.plan_for(Some(Target::Merge { into })),
            _ => self.chosen(Target::Separate),
        }
    }

    /// Duplicates: "Keep both" or "Keep newer".
    pub fn up_rule(&mut self, rule: DuplicateRule) {
        if self.busy {
            return;
        }
        if let Some(into) = self.upgrade.merge_into {
            self.start_run(Target::Merge { into }, rule);
        }
    }

    fn start_run(&mut self, target: Target, rule: DuplicateRule) {
        self.problem = None;
        self.upgrade.dropped = false;
        self.upgrade.step = UpStep::Running;
        self.upgrade.bar = Arc::new(Bar::default());
        let bar = self.upgrade.bar.clone();
        self.upgrade.waiting = self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .waiting
            .clone();
        if let Some(w) = self.waker.clone() {
            self.upgrade.waiting.on_tick(move || w());
        }
        let (session, dir, waker) = (self.session.clone(), self.dir.clone(), self.waker.clone());
        self.spawn(move || {
            let result = flow::upgrade::run(&session, &dir, target, rule, &mut |p: Progress| {
                bar.done.store(p.done, Ordering::Relaxed);
                bar.total.store(p.total, Ordering::Relaxed);
                if let Some(w) = &waker {
                    w();
                }
            });
            Done::Apply(Box::new(move |s: &mut State| s.run_done(result)))
        });
    }

    pub(crate) fn run_done(&mut self, result: Result<VerifyReport, Fail>) {
        if !self.upgrade.active {
            return;
        }
        self.check_pending_upgrade();
        match result {
            Ok(r) if r.mismatches.is_empty() => {
                self.upgrade.report = Some(r);
                self.upgrade.step = UpStep::Done;
            }
            Ok(r) => {
                self.upgrade.report = Some(r);
                self.problem = Some(
                    "Some items didn't match after uploading. Nothing was removed from this computer.",
                );
                self.upgrade.step = UpStep::Failed;
            }
            Err(f) => {
                self.upgrade.dropped = f == Fail::NoNetwork;
                self.problem = Some(match f {
                    // Their words are about signing in and opening a vault.
                    Fail::Failed | Fail::Auth | Fail::WrongKey | Fail::NoPassApi => NOT_FINISHED,
                    f => f.words(),
                });
                self.upgrade.step = UpStep::Failed;
            }
        }
    }

    /// Done: the account vault opens in place of the local one.
    pub fn up_finish(&mut self) {
        if self.busy || self.upgrade.step != UpStep::Done {
            return;
        }
        let Some(password) = self.signin_password.clone() else {
            self.problem = Some("Sign in again to continue.");
            return;
        };
        let (session, dir, api, email, hello) = (
            self.session.clone(),
            self.dir.clone(),
            self.api.clone(),
            self.email.text.clone(),
            self.hello_ok,
        );
        self.spawn(move || {
            let result = flow::upgrade::finalize(&session, &dir, &api, &email, password, hello);
            Done::Apply(Box::new(move |s: &mut State| match result {
                Ok(o) => {
                    s.upgrade.reset();
                    if !crate::local::has_local(&s.dir) {
                        s.local.file = None;
                    }
                    s.opened(o);
                }
                Err(f) => {
                    s.problem = Some(f.words());
                    // Something may have been saved after the copy: Try again there copies it too.
                    if f == Fail::Failed {
                        s.problem = Some(NOT_FINISHED);
                        s.check_pending_upgrade();
                        s.upgrade.step = UpStep::Failed;
                    }
                }
            }))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beebeeb_pass::model::{Item, ItemType};
    use beebeeb_pass::sync::VaultInfo;
    use beebeeb_pass::upgrade::PlanVault;

    /// A real local vault, unlocked: what "Turn on sync" starts from.
    fn local_vault() -> State {
        let dir = std::env::temp_dir().join(format!("bbpass-up-{}", Uuid::new_v4()));
        let mut s = State::with(
            dir,
            Net::new(crate::net::fake::Server::default()),
            "http://test/api".into(),
            false,
        );
        s.test_make_local("correct horse battery staple 42");
        s.local_finish();
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        s
    }

    fn fresh() -> (State, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("bbpass-up-{}", Uuid::new_v4()));
        let s = State::with(
            dir.clone(),
            Net::new(crate::net::fake::Server::default()),
            "http://test/api".into(),
            false,
        );
        (s, dir)
    }

    fn vault(name: &str) -> VaultInfo {
        VaultInfo {
            id: Uuid::new_v4(),
            role: beebeeb_pass::api::Role::Owner,
            revision: 1,
            name: name.into(),
            icon: String::new(),
            color: String::new(),
        }
    }

    fn plan(account: Vec<VaultInfo>) -> UpgradePlan {
        UpgradePlan {
            vaults: vec![PlanVault {
                id: Uuid::new_v4(),
                name: "Personal".into(),
                items: 12,
                passkeys: 2,
                totp: 1,
                attachments: 1,
                attachment_bytes: 3 * 1_048_576,
                history_dropped: 4,
            }],
            account_vaults: account,
            same_root: true,
            already_in_account: vec![],
            duplicates: vec![],
        }
    }

    #[test]
    fn continue_is_disabled_until_a_card_is_chosen() {
        let (mut s, dir) = fresh();
        let two = vec![vault("Work"), vault("Home")];
        s.upgrade.active = true;
        s.upgrade.plan = Some(plan(two.clone()));
        s.upgrade.step = UpStep::Choose;
        assert!(!s.upgrade.choice_ready(), "neither card is preselected");
        s.up_choose_continue();
        assert_eq!(s.upgrade.step, UpStep::Choose);
        assert!(!s.busy);
        s.up_pick(Pick::Merge);
        assert!(
            !s.upgrade.choice_ready(),
            "Merge needs a vault from the picker"
        );
        s.up_pick_vault(two[1].id);
        assert!(s.upgrade.choice_ready());
        let mut s2 = fresh().0;
        s2.upgrade.plan = Some(plan(two));
        s2.up_pick(Pick::Separate);
        assert!(s2.upgrade.choice_ready());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_account_with_no_vault_skips_the_choice() {
        assert!(skips_choice(&plan(vec![])));
        assert!(!skips_choice(&plan(vec![vault("Work")])));
        let (mut s, dir) = fresh();
        s.upgrade.active = true;
        s.upgrade.plan = Some(plan(vec![]));
        s.upgrade.step = UpStep::Preview;
        s.up_preview_continue();
        assert_eq!(s.upgrade.step, UpStep::Running);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_empty_account_vault_skips_the_cards_and_one_with_items_shows_them() {
        let (mut s, dir) = fresh();
        s.upgrade.active = true;
        s.upgrade.plan = Some(plan(vec![vault("Personal")]));
        s.upgrade.step = UpStep::Preview;
        s.upgrade.only_empty = true;
        s.up_preview_continue();
        assert_eq!(s.upgrade.step, UpStep::Running);
        let (mut s2, dir2) = fresh();
        s2.upgrade.active = true;
        s2.upgrade.plan = Some(plan(vec![vault("Personal")]));
        s2.upgrade.step = UpStep::Preview;
        s2.up_preview_continue();
        assert_eq!(s2.upgrade.step, UpStep::Choose);
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(dir2);
    }

    fn write_journal(dir: &std::path::Path) {
        let dir = dir.join(crate::local::LOCAL_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        let j = Journal {
            target: Some(Target::Separate),
            ..Journal::default()
        };
        std::fs::write(
            dir.join(beebeeb_pass::upgrade::JOURNAL_FILE),
            serde_json::to_vec(&j).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn pending_journal_and_local_unlock_lands_on_the_intro_and_not_now_on_the_vault() {
        let mut s = local_vault();
        let dir = s.dir.clone();
        write_journal(&dir);
        s.lock();
        s.land_pending_upgrade(); // not local-open yet: nothing
        s.password.replace_text("correct horse battery staple 42");
        s.submit_unlock();
        for _ in 0..600 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            s.drain();
            if !s.busy && s.open.is_some() {
                break;
            }
        }
        assert!(s.open.is_some(), "{:?}", s.problem);
        assert_eq!(s.screen, Screen::Upgrade);
        assert_eq!(s.upgrade.step, UpStep::Intro);
        assert!(s.upgrade.pending(&dir).is_some());
        s.up_cancel();
        assert_eq!(s.screen, Screen::Vault);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn start_upgrade_after_a_cancelled_visit_shows_the_intro_with_no_plan() {
        let mut s = local_vault();
        let dir = s.dir.clone();
        s.upgrade.active = true;
        s.upgrade.step = UpStep::Choose;
        s.upgrade.plan = Some(plan(vec![vault("Work")]));
        s.upgrade.pick = Some(Pick::Separate);
        s.up_cancel();
        s.start_upgrade();
        assert_eq!(s.screen, Screen::Upgrade);
        assert_eq!(s.upgrade.step, UpStep::Intro);
        assert!(s.upgrade.plan.is_none() && s.upgrade.pick.is_none() && !s.upgrade.active);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn preview_says_what_goes_up_and_what_stays() {
        let (up, hist) = preview_lines(&plan(vec![]));
        assert!(
            up.starts_with("1 vault, 12 items, 2 passkeys, 3.0 MB attachments will be uploaded")
        );
        assert!(up.ends_with("Beebeeb can't read them."));
        assert_eq!(
            hist.as_deref(),
            Some("4 past versions stay on this computer only.")
        );
    }

    #[test]
    fn cancel_returns_to_the_local_vault_unchanged() {
        let mut s = local_vault();
        let dir = s.dir.clone();
        s.upgrade.active = true;
        s.upgrade.step = UpStep::Prove;
        s.signin_password = Some(Zeroizing::new("pw".into()));
        s.screen = Screen::Upgrade;
        s.up_cancel();
        assert_eq!(s.screen, Screen::Vault);
        assert!(s.is_local() && !s.upgrade.active && s.signin_password.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_pending_journal_shows_resume() {
        let (mut s, dir) = fresh();
        let j = Journal {
            target: Some(Target::Separate),
            ..Journal::default()
        };
        s.upgrade.probe = OnceCell::from(Some(j));
        assert!(s.upgrade.pending(&dir).is_some());
        s.upgrade.reset();
        assert!(s.upgrade.probe.get().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_wrong_account_phrase_says_nothing_was_uploaded() {
        let (mut s, dir) = fresh();
        s.upgrade.active = true;
        s.prove_done(Err(Fail::WrongKey));
        assert_eq!(s.problem, Some(WRONG_PHRASE));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_account_phrase_of_another_root_goes_on_to_the_plan() {
        let (mut s, dir) = fresh();
        s.upgrade.active = true;
        s.prove_done(Ok(()));
        assert_eq!(s.problem, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pass_on_goes_to_upgrade_only_while_upgrading_a_local_vault() {
        let mut s = local_vault();
        s.signin_password = Some(Zeroizing::new("pw".into()));
        s.pass_on();
        // The password copy is tried first (a job); without a usable copy the words step shows.
        settle(&mut s);
        assert_eq!(
            s.screen,
            Screen::Recovery,
            "not upgrading: the existing path"
        );
        s.upgrade.active = true;
        s.pass_on();
        assert_eq!(s.screen, Screen::Upgrade);
        assert_eq!(s.upgrade.step, UpStep::Prove);
        assert!(s.is_local());
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    fn settle(s: &mut State) {
        for _ in 0..1200 {
            s.drain();
            if !s.busy {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("the worker never finished");
    }

    #[test]
    fn cancel_and_leaving_the_second_step_keep_the_local_vault_working() {
        for second_step in [false, true] {
            let mut s = local_vault();
            let dir = s.dir.clone();
            s.upgrade.active = true;
            s.upgrade.step = UpStep::Prove;
            s.screen = Screen::Upgrade;
            if second_step {
                s.leave_second_step();
            } else {
                s.up_cancel();
            }
            settle(&mut s);
            let mut g = s.session.lock().unwrap();
            assert!(g.is_local(), "po-91 #3 (2fa: {second_step})");
            let v = g.vaults()[0].0;
            g.put(&v, Uuid::new_v4(), Item::new(ItemType::Note, "x", 1))
                .unwrap();
            drop(g);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn try_again_is_only_on_the_failed_step() {
        let mut s = local_vault();
        s.upgrade.step = UpStep::Preview;
        s.up_try_again();
        assert_eq!(s.upgrade.step, UpStep::Preview);
    }

    #[test]
    fn start_over_on_the_failed_screen_deletes_the_journal() {
        let mut s = local_vault();
        let dir = s.dir.clone();
        write_journal(&dir);
        s.check_pending_upgrade();
        s.upgrade.active = true;
        s.upgrade.plan = Some(plan(vec![]));
        s.upgrade.step = UpStep::Failed;
        s.screen = Screen::Upgrade;
        s.up_start_over();
        settle(&mut s);
        assert!(crate::flow::upgrade::pending(&dir).is_none());
        assert!(s.upgrade.pending(&dir).is_none());
        assert_eq!(s.upgrade.step, UpStep::Preview);
        assert!(s.is_local());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn start_over_is_only_on_the_failed_step() {
        let mut s = local_vault();
        let dir = s.dir.clone();
        write_journal(&dir);
        s.upgrade.step = UpStep::Preview;
        s.up_start_over();
        assert!(!s.busy && crate::flow::upgrade::pending(&dir).is_some());
        let _ = std::fs::remove_dir_all(dir);
    }
}
