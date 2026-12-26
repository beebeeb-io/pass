//! What the window knows about the plan state, and the one request that asks the server for it.

#[allow(unused_imports)]
use super::*;

use beebeeb_pass::access::{PassAccess, PassState, pass_access};

use crate::net::block_on;

pub const SAVE_REFUSED: &str = "Your plan has ended. What you typed is still here: copy it, or choose a plan and save again.";

/// The plans page of the account, the one place to pay outside the iPhone. `GET_BEEBEEB_URL` is for new people.
const PLANS_URL: &str = "https://app.beebeeb.io/settings/billing?view=change";

/// What a refused change says, wherever the line is gone.
const CANNOT: &str = "Your plan has ended. You can open, copy and fill everything, but not add or change.";

/// What the window knows about the plan request.
pub struct PlanUi {
    asking: bool,
    /// "Check again" was pressed while another question ran: its answer speaks for both.
    again: bool,
    /// Frame clock (`State::now`) of the last refusal: the server is asked at most once a minute after one.
    refused_at: Option<f64>,
    /// The last pull started over from scratch: a vault had been held when the list would not come.
    pub(super) fresh: bool,
    /// The two rows behind the line's dots are open.
    pub menu: bool,
    /// The page without a copy asks for the account password.
    pub asking_copy: bool,
    pub password: TextEdit,
}

impl Default for PlanUi {
    fn default() -> Self {
        Self {
            asking: false,
            again: false,
            refused_at: None,
            fresh: false,
            menu: false,
            asking_copy: false,
            password: TextEdit::default().secure(),
        }
    }
}

#[derive(Clone, Copy)]
pub enum AskPlan {
    Quiet,
    Opened,
    Again,
}

impl State {
    pub fn pass_state(&self) -> Option<PassState> {
        if self.is_local() {
            None
        } else {
            self.wire.pass_state()
        }
    }

    pub fn plan_ended(&self) -> bool {
        matches!(
            self.pass_state(),
            Some(PassState::ReadOnly | PassState::Offline)
        )
    }

    pub fn plan_offline(&self) -> bool {
        self.pass_state() == Some(PassState::Offline)
    }

    /// The plans page of the account, in the default browser.
    pub fn open_plans(&mut self) {
        self.touch();
        self.plan.menu = false;
        super::local::open_url(PLANS_URL);
    }

    pub fn plan_menu(&mut self) {
        self.touch();
        self.plan.menu = true;
    }

    pub fn check_plan_again(&mut self) {
        self.plan.menu = false;
        self.ask_plan(AskPlan::Again);
    }

    /// When syncing stops, as the server said it (ms since the epoch).
    pub fn sync_ends_ms(&self) -> Option<i64> {
        self.wire.access()?.sync_ends_ms()
    }

    /// A change while the plan has ended: says why, and asks once whether a plan is back.
    pub(super) fn not_while_ended(&mut self) -> bool {
        if !self.plan_ended() {
            return false;
        }
        self.note = Some(CANNOT.to_string());
        self.ask_plan(AskPlan::Quiet);
        true
    }

    /// Offline with no copy of this account on the device: the page that asks for a plan or a copy.
    pub fn no_copy(&self) -> bool {
        self.plan_offline() && self.open.as_ref().is_some_and(|o| o.vault_id.is_nil())
    }

    /// Signing out takes a copy from this device. While locked only its file says whether there is one.
    pub fn copy_goes(&self) -> bool {
        self.plan_offline()
            && if self.open.is_some() {
                !self.no_copy()
            } else {
                Snapshot::on_disk(&self.dir)
            }
    }

    pub fn ask_copy(&mut self) {
        self.touch();
        self.plan.asking_copy = true;
        self.plan.password.clear();
        self.problem = None;
    }

    /// One copy of the vaults, read with the account password on a worker. The state stays Offline.
    pub fn get_copy(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        if self.plan.password.text.is_empty() {
            self.problem = Some("Enter your account password.");
            return;
        }
        let pw = Zeroizing::new(self.plan.password.text.clone());
        self.plan.password.clear();
        self.problem = None;
        let (session, dir, generation) = (self.session.clone(), self.dir.clone(), self.live_gen);
        self.spawn(move || {
            let r = flow::get_copy(&session, &dir, &pw);
            Done::Apply(Box::new(move |s: &mut State| {
                if s.locked_since(generation) {
                    return;
                }
                match r {
                    Ok(v) => {
                        s.plan.asking_copy = false;
                        s.plan.password.clear();
                        s.problem = None;
                        if v.vault_id.is_nil() {
                            // Still no copy: the row shows when travel mode hides vaults from this state.
                            if !v.nothing {
                                s.travel.on = true;
                            }
                        } else {
                            // The vaults that turning travel mode off still owed came along.
                            if std::mem::take(&mut s.travel.owed) {
                                s.travel.on = false;
                            }
                            s.changed(Ok(v), None, None, false);
                        }
                    }
                    Err(f) => s.problem = Some(f.words()),
                }
            }))
        });
    }

    /// The vault just opened: Trash waits while the plan has ended, and the server is asked once about the state.
    pub(super) fn plan_opened(&mut self) {
        if self.plan_ended() {
            crate::session::pause_trash(&self.dir);
        }
        if self.no_copy() {
            self.load_travel();
        }
        self.ask_plan(AskPlan::Opened);
    }

    /// Ask the server for the plan state, on a worker that never sets `busy`.
    pub(super) fn ask_plan(&mut self, why: AskPlan) {
        self.plan.again |= self.plan.asking && matches!(why, AskPlan::Again);
        if self.open.is_none() || self.is_local() || self.plan.asking || cfg!(test) {
            return;
        }
        self.plan.asking = true;
        let wire = self.wire.clone();
        let generation = self.live_gen;
        let started = self.start_worker(move || {
            let r = block_on(pass_access(&wire));
            Done::Quiet(Box::new(move |s: &mut State| {
                s.plan.asking = false;
                let again = std::mem::take(&mut s.plan.again) || matches!(why, AskPlan::Again);
                if s.live_gen != generation || s.open.is_none() {
                    return;
                }
                match r {
                    Ok(Some(access)) => s.plan_known(Some(access)),
                    Ok(None) => {
                        if again
                            || (matches!(why, AskPlan::Opened)
                                && s.open.as_ref().is_some_and(|o| o.online))
                        {
                            s.plan_known(None);
                        }
                    }
                    Err(e) => {
                        if again {
                            let f = if crate::session::is_unauthorized(&e) {
                                Fail::Expired
                            } else {
                                Fail::NoNetwork
                            };
                            s.note = Some(f.words().to_string());
                        }
                    }
                }
            }))
        });
        if !started {
            self.plan.asking = false;
        }
    }

    /// The server refused a call: remember what the answer said, at most once a minute of asking it again.
    pub(super) fn plan_refused(&mut self, said: PassState) {
        if self.open.is_none() || self.is_local() {
            return;
        }
        let next = flow::after_refusal(self.wire.access(), said);
        if Some(next.state) == self.pass_state() {
            return;
        }
        let recent = self.plan.refused_at.is_some_and(|t| self.now - t < 60.0);
        self.plan_known(Some(next));
        if !recent {
            self.plan.refused_at = Some(self.now);
            self.ask_plan(AskPlan::Quiet);
        }
    }

    /// The state is now `access`: remember it, and follow what it means for the open vault.
    fn plan_known(&mut self, access: Option<PassAccess>) {
        if access == self.wire.access() {
            return;
        }
        let before = self.pass_state();
        let email = self.account_email().to_string();
        flow::remember_plan(&self.wire, &self.dir, &email, access);
        let after = self.pass_state();
        if self.plan_ended() {
            crate::session::pause_trash(&self.dir);
        }
        if self.plan_offline() {
            // Not `live_stop`: that raises `live_gen`, and a pull already running may still land.
            self.live = None;
            self.live_deferred.clear();
            self.live_resync = false;
            if let Some(open) = self.open.as_mut() {
                open.online = false;
            }
            self.offline_why = None;
        }
        let was_ended = matches!(
            before,
            Some(PassState::ReadOnly | PassState::Offline)
        );
        if (was_ended && !self.plan_ended())
            || (before == Some(PassState::Offline) && after == Some(PassState::ReadOnly))
        {
            self.plan.fresh = true;
            self.refresh_all();
            self.live_start();
        }
    }
}
