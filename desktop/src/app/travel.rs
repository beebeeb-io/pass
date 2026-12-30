//! The travel area of the window state: the mode, the vaults safe for travel, and the password asked again
//! before it turns off (PM-26).

use std::collections::HashSet;

use beebeeb_pass::api::Role;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::travel::travel_state;

use super::*;
use crate::flow::travel as ft;
use crate::net::block_on;

/// How often the server is asked whether another device turned travel mode on; also when the window gets the focus.
const LOOK_EVERY_SECS: f64 = 60.0;

pub struct TravelState {
    pub loaded: bool,
    pub on: bool,
    /// Offline plan: travel mode is off on the server, but the hidden vaults did not come yet.
    pub owed: bool,
    /// With what this account may do there: only the owner marks a vault as safe.
    pub vaults: Vec<(Uuid, String, Role)>,
    /// Vaults marked safe, as the server says. While travel mode is on it lists only these.
    pub safe: HashSet<Uuid>,
    /// How many vaults `vaults` misses while travel mode is on. None: not known, the list was never read with it off.
    hidden: Option<usize>,
    /// `vaults` was read with travel mode off: nothing is missing from it.
    whole: bool,
    /// Turning it off asks for the password first.
    pub asking: bool,
    pub password: TextEdit,
    pub problem: Option<String>,
    /// Frame clock (`State::now`) of the next look at the server.
    look_next: f64,
}

impl TravelState {
    pub fn new() -> Self {
        TravelState {
            loaded: false,
            on: false,
            owed: false,
            vaults: Vec::new(),
            safe: HashSet::new(),
            hidden: None,
            whole: false,
            asking: false,
            password: TextEdit::default().secure(),
            problem: None,
            look_next: 0.0,
        }
    }

    /// How many vaults travel mode took off this device, when that is known.
    pub fn hidden(&self) -> Option<usize> {
        self.hidden
    }

    /// While travel mode is on the server lists only the vaults marked safe.
    pub fn is_safe(&self, vault: &Uuid) -> bool {
        self.on || self.safe.contains(vault)
    }

    /// Travel mode went on and the new list did not come: the names of the hidden vaults leave the page.
    fn forget_list(&mut self) {
        self.vaults.clear();
        self.hidden = None;
        self.whole = false;
    }

    /// What the server says now.
    fn read(&mut self, info: ft::TravelInfo) {
        let now: Vec<Uuid> = info.vaults.iter().map(|(id, ..)| *id).collect();
        let before: Vec<Uuid> = self.vaults.iter().map(|(id, ..)| *id).collect();
        let known = if self.whole { Some(0) } else { self.hidden };
        self.hidden = known
            .filter(|_| info.on)
            .and_then(|n| Some(n + ft::hidden_since(&before, &now)?));
        self.whole = !info.on;
        if info.on {
            self.safe = now.into_iter().collect();
        } else if let Some(safe) = info.safe {
            self.safe = safe;
        }
        self.on = info.on;
        self.vaults = info.vaults;
        self.loaded = true;
    }
}

type Apply = Box<dyn FnOnce(&mut State) + Send>;

impl State {
    /// Run `work` off the UI thread; what it returns is applied to the state when it is done.
    pub(crate) fn tools_job(&mut self, work: impl FnOnce(&Shared) -> Apply + Send + 'static) {
        if self.is_local() {
            return;
        }
        self.tools_job_any(work);
    }

    /// Like `tools_job`, also in local mode: only for work that makes no request.
    pub(crate) fn tools_job_any(&mut self, work: impl FnOnce(&Shared) -> Apply + Send + 'static) {
        if self.busy {
            return;
        }
        let (session, generation) = (self.session.clone(), self.live_gen);
        self.spawn(move || {
            let apply = work(&session);
            Done::Tools(Box::new(move |s: &mut State| {
                // Locked meanwhile: nothing of the answer stays. The page asks again when it opens.
                if !s.locked_since(generation) {
                    apply(s);
                }
            }))
        });
    }

    pub fn open_travel(&mut self) {
        self.touch();
        self.travel.asking = false;
        self.travel.password.clear();
        self.travel.problem = None;
        // While another job runs `drain` reads it after that one.
        self.travel.loaded = false;
        self.screen = Screen::Travel;
        self.load_travel();
    }

    /// Ask the server whether travel mode is on and which vaults it hides, without leaving the screen.
    pub(super) fn load_travel(&mut self) {
        let open = self.open.as_ref().map(|o| o.vault_id);
        self.tools_job(move |s| match ft::follow(s, open) {
            Ok((info, left)) => Box::new(move |st| {
                st.travel_followed(open, info, left);
                st.travel.on |= st.travel.owed && st.plan_offline();
            }),
            Err(f) => {
                let words = f.words().to_string();
                Box::new(move |st| st.travel.problem = Some(words))
            }
        });
    }

    /// Seconds until the server is asked about travel mode again. None: it is not asked now.
    pub(super) fn travel_due(&self) -> Option<f64> {
        let asks = !cfg!(test) && !self.is_local() && self.open.as_ref().is_some_and(|o| o.online);
        asks.then_some(self.travel.look_next - self.now)
    }

    /// The window has the focus again: ask at the next frame.
    pub(super) fn travel_look_now(&mut self) {
        self.travel.look_next = self.now;
    }

    /// Another device may have turned travel mode on: the server sends nothing about it. Runs beside everything else, like a
    /// live pull. Not while "Go offline" is open: that asks about travel mode itself.
    pub(super) fn travel_look(&mut self) {
        if self.travel_due().is_none_or(|secs| secs > 0.0) || self.busy || self.live_running {
            return;
        }
        self.travel.look_next = self.now + LOOK_EVERY_SECS;
        if self.screen == Screen::Downgrade {
            return;
        }
        let open = self.open.as_ref().map(|o| o.vault_id);
        let (session, wire, generation) = (self.session.clone(), self.wire.clone(), self.live_gen);
        self.live_running = true;
        let started = self.start_worker(move || {
            // Asked without the session, so nobody waits for this one.
            let on = matches!(block_on(travel_state(&AuthSession::new(wire))), Ok(true));
            let said = on.then(|| ft::follow(&session, open).ok()).flatten();
            Done::Quiet(Box::new(move |s: &mut State| {
                if s.locked_since(generation) {
                    return;
                }
                s.live_running = false;
                if let Some((info, left)) = said {
                    s.travel_followed(open, info, left);
                }
            }))
        });
        if !started {
            self.live_running = false;
        }
    }

    /// What `ft::follow` found, asked while `asked` was open.
    fn travel_followed(
        &mut self,
        asked: Option<Uuid>,
        info: ft::TravelInfo,
        left: Option<ft::Left>,
    ) {
        let now = self.open.as_ref().map(|o| o.vault_id);
        let listed = info.vaults.iter().any(|(id, ..)| Some(*id) == now);
        self.travel.read(info);
        let Some(ft::Left { vault, snap }) = left else {
            return;
        };
        if snap.is_empty() || snap.save(&self.dir).is_err() {
            Snapshot::erase(&self.dir);
        }
        if let Some(asked) = asked.filter(|id| now != Some(*id) && listed) {
            // The person went to another vault meanwhile, and that one stays: only the sidebar is read again.
            self.live_landed(asked, list::LivePulled::Items(vault, Snapshot::default()));
            return;
        }
        self.vaults_hidden(vault);
    }

    /// Vaults left this device because travel mode is on, and `vault` is what is open now. When that is another one, the
    /// open pages of the vault that left close, as for a deleted vault.
    fn vaults_hidden(&mut self, vault: OpenVault) {
        let Some(open_id) = self.open.as_ref().map(|o| o.vault_id) else {
            return;
        };
        let stays = vault.vault_id == open_id;
        // This page lists the vaults and items of others: `drain` reads it again when it is on screen.
        self.share.incoming = None;
        let none = Snapshot::default();
        if stays {
            self.live_landed(open_id, list::LivePulled::Items(vault, none));
            return;
        }
        self.live_landed(open_id, list::LivePulled::Gone(vault, none));
        self.health.report = None;
        self.health.detail = None;
        if self.screen == Screen::Health {
            self.close_health();
            self.note = Some(Fail::VaultGone.words().into());
        }
    }

    pub fn close_travel(&mut self) {
        self.travel.password.clear();
        self.travel.asking = false;
        self.travel.problem = None;
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }

    /// The big switch: on at once, off after the password.
    pub fn travel_toggle(&mut self) {
        self.touch();
        self.travel.problem = None;
        if self.travel.on {
            self.travel.asking = true;
            return;
        }
        if self.not_while_ended() {
            return;
        }
        // The vault it belongs to may leave this device now.
        if self.still_editing() {
            self.travel.problem = Some(item::SAVE_FIRST.into());
            return;
        }
        let dir = self.dir.clone();
        let open = self.open.as_ref().map(|o| o.vault_id);
        self.tools_job(move |s| match ft::set_mode(s, true, None) {
            Ok(()) => match ft::hide_after_on(s, &dir, open) {
                Ok(vault) => {
                    let info = ft::load(s);
                    Box::new(move |st: &mut State| {
                        st.travel.on = true;
                        match info {
                            Ok(info) => st.travel.read(info),
                            Err(f) => {
                                st.travel.forget_list();
                                st.travel.problem = Some(f.words().to_string());
                            }
                        }
                        st.vaults_hidden(vault);
                    })
                }
                Err(f) => {
                    let words = f.words();
                    Box::new(move |st| {
                        st.travel.on = true;
                        st.travel.forget_list();
                        st.open = None;
                        st.selected = None;
                        st.pane = Pane::Detail;
                        st.draft = Draft::blank();
                        st.revealed.clear();
                        st.screen = Screen::Locked;
                        // Said on the lock screen: the travel page is gone.
                        st.problem = Some(words);
                    })
                }
            },
            Err(f) => {
                let words = f.words().to_string();
                Box::new(move |st| st.travel.problem = Some(words))
            }
        });
    }

    pub fn travel_cancel_off(&mut self) {
        self.travel.asking = false;
        self.travel.password.clear();
        self.travel.problem = None;
    }

    /// The password step-up before travel mode turns off. The typed password is wiped at once.
    pub fn travel_confirm_off(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        let pw = Zeroizing::new(self.travel.password.text.clone());
        self.travel.password.clear();
        self.travel.problem = None;
        let dir = self.dir.clone();
        let open = self.open.as_ref().map(|o| o.vault_id);
        self.tools_job(move |s| match ft::set_mode(s, false, Some(pw)) {
            Ok(()) => match ft::show_after_off(s, &dir, open) {
                Ok(vault) => Box::new(move |st: &mut State| {
                    st.travel.on = false;
                    st.travel.owed = false;
                    st.travel.asking = false;
                    st.show_reloaded(vault);
                    if st.open.is_some() && st.screen != Screen::Locked {
                        st.load_travel();
                    }
                }),
                Err(f) => {
                    // Travel mode is off: only the list of vaults did not come. The next pull asks again.
                    let words = f.words().to_string();
                    let offline = s
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .pass_state()
                        == Some(beebeeb_pass::access::PassState::Offline);
                    Box::new(move |st: &mut State| {
                        st.travel.on = offline;
                        st.travel.owed = offline;
                        st.travel.asking = false;
                        st.travel.problem = Some(words);
                        if !offline {
                            st.plan.fresh = true;
                            st.refresh_all();
                        }
                    })
                }
            },
            Err(f) => {
                let words = f.words().to_string();
                Box::new(move |st| st.travel.problem = Some(words))
            }
        });
    }

    pub fn travel_safe_toggle(&mut self, vault: Uuid) {
        if self.not_while_ended() {
            return;
        }
        self.touch();
        let safe = !self.travel.is_safe(&vault);
        self.travel.problem = None;
        // While travel mode is on this takes the vault off this device at once.
        if self.travel.on && !safe && self.still_editing() {
            self.travel.problem = Some(item::SAVE_FIRST.into());
            return;
        }
        self.tools_job(move |s| match ft::set_safe(s, vault, safe) {
            Ok(()) => Box::new(move |st| {
                if safe {
                    st.travel.safe.insert(vault);
                } else {
                    st.travel.safe.remove(&vault);
                }
                if st.travel.on && !safe {
                    // It is hidden from now on: it leaves this device and this page.
                    st.refresh_all();
                    st.load_travel();
                }
            }),
            Err(f) => {
                let words = f.words().to_string();
                Box::new(move |st| st.travel.problem = Some(words))
            }
        });
    }
}
