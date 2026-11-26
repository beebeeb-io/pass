//! The travel area of the window state: the mode, the vaults safe for travel, and the password asked again
//! before it turns off (PM-26).

use std::collections::HashSet;

use super::*;
use crate::flow::travel as ft;

pub struct TravelState {
    pub loaded: bool,
    pub on: bool,
    pub vaults: Vec<(Uuid, String)>,
    /// Vaults marked safe in this session: the server does not return the flag, so it is what was set here.
    pub safe: HashSet<Uuid>,
    /// Turning it off asks for the password first.
    pub asking: bool,
    pub password: TextEdit,
    pub problem: Option<String>,
}

impl TravelState {
    pub fn new() -> Self {
        TravelState {
            loaded: false,
            on: false,
            vaults: Vec::new(),
            safe: HashSet::new(),
            asking: false,
            password: TextEdit::default().secure(),
            problem: None,
        }
    }

    pub fn hidden(&self) -> usize {
        let ids: Vec<Uuid> = self.vaults.iter().map(|(id, _)| *id).collect();
        ft::hidden_count(&ids, &self.safe)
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
        let session = self.session.clone();
        self.spawn(move || Done::Tools(work(&session)));
    }

    pub fn open_travel(&mut self) {
        self.touch();
        self.travel.asking = false;
        self.travel.password.clear();
        self.travel.problem = None;
        self.screen = Screen::Travel;
        self.tools_job(|s| match ft::load(s) {
            Ok(info) => Box::new(move |st| {
                st.travel.on = info.on;
                st.travel.vaults = info
                    .vaults
                    .into_iter()
                    .map(|(id, name, _)| (id, name))
                    .collect();
                st.travel.loaded = true;
            }),
            Err(f) => {
                let words = f.words().to_string();
                Box::new(move |st| st.travel.problem = Some(words))
            }
        });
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
        let dir = self.dir.clone();
        self.tools_job(move |s| match ft::set_mode(s, true, None) {
            Ok(()) => match ft::hide_after_on(s, &dir) {
                Ok(vault) => Box::new(move |st| {
                    st.travel.on = true;
                    if st.open.is_some() {
                        st.open = Some(vault);
                        st.selected = None;
                        st.revealed.clear();
                    }
                }),
                Err(f) => {
                    let words = f.words().to_string();
                    Box::new(move |st| {
                        st.travel.on = true;
                        st.open = None;
                        st.selected = None;
                        st.revealed.clear();
                        st.screen = Screen::Locked;
                        st.travel.problem = Some(words);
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
        self.tools_job(move |s| match ft::set_mode(s, false, Some(pw)) {
            Ok(()) => Box::new(|st| {
                st.travel.on = false;
                st.travel.asking = false;
            }),
            Err(f) => {
                let words = f.words().to_string();
                Box::new(move |st| st.travel.problem = Some(words))
            }
        });
    }

    pub fn travel_safe_toggle(&mut self, vault: Uuid) {
        self.touch();
        let safe = !self.travel.safe.contains(&vault);
        self.travel.problem = None;
        self.tools_job(move |s| match ft::set_safe(s, vault, safe) {
            Ok(()) => Box::new(move |st| {
                if safe {
                    st.travel.safe.insert(vault);
                } else {
                    st.travel.safe.remove(&vault);
                }
            }),
            Err(f) => {
                let words = f.words().to_string();
                Box::new(move |st| st.travel.problem = Some(words))
            }
        });
    }
}
