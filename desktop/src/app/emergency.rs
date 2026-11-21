//! The emergency area of the window state: trusted contacts, the invite form, a contact's request with the
//! wait that is left (PM-24, PM-24b), and the grants where this account is the contact.

use beebeeb_pass::emergency::Grant;

use super::*;
use crate::flow::emergency as fe;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    List,
    Add,
    /// A contact's request (grant id).
    Request(String),
    /// The grantor compares the grantee's safety number before confirming (grant id).
    Safety(String),
    /// As the contact: the number to read out to the grantor (grant id).
    Number(String),
}

pub struct EmergencyState {
    pub mode: Mode,
    pub grants: Vec<Grant>,
    pub loaded: bool,
    pub email: TextEdit,
    pub wait_days: u32,
    /// Names and item counts of a released grant's vaults; the items themselves are never kept.
    pub released: Option<Vec<(String, usize)>>,
    pub problem: Option<String>,
    /// The safety number being compared: (grant id, groups). Set only by a successful read.
    pub safety: Option<(String, String)>,
    /// The grantor said the numbers match, for the grant in `safety`.
    pub safety_matched: bool,
    /// The contact's key is not the one pinned: the number shown is the new one, and confirming replaces the pin.
    pub safety_changed: bool,
    /// With `safety_changed`: the account the new key belongs to, for the re-pin.
    pub safety_user: String,
}

impl EmergencyState {
    /// A confirm may go out only for the grant whose safety number was shown and said to match.
    pub fn may_confirm(&self, id: &str) -> bool {
        self.safety_matched && self.safety.as_ref().is_some_and(|(g, _)| g == id)
    }

    fn clear_safety(&mut self) {
        self.safety = None;
        self.safety_matched = false;
        self.safety_changed = false;
        self.safety_user.clear();
    }

    pub fn new() -> Self {
        EmergencyState {
            mode: Mode::List,
            grants: Vec::new(),
            loaded: false,
            email: TextEdit::default(),
            wait_days: 7,
            released: None,
            problem: None,
            safety: None,
            safety_matched: false,
            safety_changed: false,
            safety_user: String::new(),
        }
    }

    pub fn mine(&self) -> impl Iterator<Item = &Grant> {
        self.grants.iter().filter(|g| g.mine)
    }

    pub fn theirs(&self) -> impl Iterator<Item = &Grant> {
        self.grants.iter().filter(|g| !g.mine)
    }

    pub fn grant(&self, id: &str) -> Option<&Grant> {
        self.grants.iter().find(|g| g.id == id)
    }
}

type Apply = Box<dyn FnOnce(&mut State) + Send>;

fn error(f: &Fail) -> Apply {
    let words = f.words().to_string();
    Box::new(move |st| st.emergency.problem = Some(words))
}

fn listed(r: Result<Vec<Grant>, Fail>, then: Mode) -> Apply {
    match r {
        Ok(grants) => Box::new(move |st| {
            st.emergency.grants = grants;
            st.emergency.loaded = true;
            st.emergency.mode = then;
        }),
        Err(f) => error(&f),
    }
}

impl State {
    pub fn open_emergency(&mut self) {
        self.touch();
        self.emergency.mode = Mode::List;
        self.emergency.problem = None;
        self.emergency.released = None;
        self.emergency.clear_safety();
        self.screen = Screen::Emergency;
        self.tools_job(|s| listed(fe::list(s), Mode::List));
    }

    pub fn close_emergency(&mut self) {
        self.emergency.email.clear();
        self.emergency.problem = None;
        self.emergency.released = None;
        self.emergency.clear_safety();
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }

    /// Back to the list from the form or a request.
    pub fn emergency_back(&mut self) {
        self.emergency.mode = Mode::List;
        self.emergency.problem = None;
        self.emergency.clear_safety();
        self.emergency.email.clear();
    }

    pub fn emergency_add(&mut self) {
        self.emergency.mode = Mode::Add;
        self.emergency.problem = None;
    }

    pub fn emergency_wait(&mut self, days: u32) {
        self.emergency.wait_days = days;
    }

    pub fn emergency_show(&mut self, id: String) {
        self.emergency.problem = None;
        self.emergency.mode = Mode::Request(id);
    }

    pub fn emergency_invite(&mut self) {
        self.touch();
        let Some(email) = fe::clean_email(&self.emergency.email.text) else {
            self.emergency.problem = Some("Type the Beebeeb address of the person.".into());
            return;
        };
        if self.busy {
            return;
        }
        self.emergency.problem = None;
        let days = self.emergency.wait_days;
        self.tools_job(move |s| match fe::invite(s, &email, days) {
            Ok(grants) => Box::new(move |st| {
                st.emergency.grants = grants;
                st.emergency.email.clear();
                st.emergency.mode = Mode::List;
            }),
            Err(f) => error(&f),
        });
    }

    /// Step one of the grantor's confirm: read the contact's safety number and show it.
    pub fn emergency_safety(&mut self, id: String) {
        self.touch();
        self.emergency.problem = None;
        self.emergency.clear_safety();
        self.tools_job(move |s| match fe::safety_number(s, &id) {
            Ok(n) => Box::new(move |st| {
                st.emergency.safety = Some((id.clone(), n));
                st.emergency.mode = Mode::Safety(id);
            }),
            Err(f) => error(&f),
        });
    }

    /// The grantor read the numbers out and they match.
    pub fn emergency_safety_matches(&mut self) {
        if self.emergency.safety.is_some() {
            self.emergency.safety_matched = true;
        }
    }

    /// Give an accepted contact the key (the grantor's confirm). Refused until the safety number was shown and
    /// said to match. A changed key shows the new number and asks again.
    pub fn emergency_confirm(&mut self, id: String) {
        self.touch();
        if !self.emergency.may_confirm(&id) {
            self.emergency.problem =
                Some("Compare the safety number with your contact first.".into());
            return;
        }
        let Some(email) = self.emergency.grant(&id).map(|g| g.email.clone()) else {
            return;
        };
        let repin = self
            .emergency
            .safety_changed
            .then(|| self.emergency.safety_user.clone());
        self.emergency.problem = None;
        self.tools_job(move |s| match fe::confirm(s, &id, &email, repin.as_deref()) {
            Ok(grants) => Box::new(move |st| {
                st.emergency.clear_safety();
                st.emergency.grants = grants;
                st.emergency.loaded = true;
                st.emergency.mode = Mode::List;
            }),
            Err(fe::ConfirmFail::Changed { new_digits, user_id }) => Box::new(move |st| {
                st.emergency.safety = Some((id, new_digits));
                st.emergency.safety_matched = false;
                st.emergency.safety_changed = true;
                st.emergency.safety_user = user_id;
                st.emergency.problem = Some(format!("{email}'s key changed since you pinned it. Compare the new number with them before you trust it."));
            }),
            Err(fe::ConfirmFail::Other(f)) => error(&f),
        });
    }

    /// As the contact: accept an invite (this pins the grantor's key).
    pub fn emergency_accept(&mut self, id: String) {
        self.touch();
        self.emergency.problem = None;
        self.tools_job(move |s| listed(fe::accept(s, &id), Mode::List));
    }

    /// As the contact: read the number to say out loud to the grantor.
    pub fn emergency_number(&mut self, id: String) {
        self.touch();
        self.emergency.problem = None;
        self.emergency.clear_safety();
        self.tools_job(move |s| match fe::safety_number(s, &id) {
            Ok(n) => Box::new(move |st| {
                st.emergency.safety = Some((id.clone(), n));
                st.emergency.mode = Mode::Number(id);
            }),
            Err(f) => error(&f),
        });
    }

    /// Deny or allow a contact's request, then back to the list.
    pub fn emergency_decide(&mut self, id: String, approve: bool) {
        self.touch();
        self.emergency.problem = None;
        self.tools_job(move |s| listed(fe::decide(s, &id, approve), Mode::List));
    }

    /// As the contact: ask to open someone's vault.
    pub fn emergency_request(&mut self, id: String) {
        self.touch();
        self.emergency.problem = None;
        self.tools_job(move |s| listed(fe::request(s, &id), Mode::List));
    }

    /// As the contact, once released: open the vaults read-only (only their names stay in the window).
    pub fn emergency_open(&mut self, id: String) {
        self.touch();
        self.emergency.problem = None;
        self.tools_job(move |s| match fe::open(s, &id) {
            Ok(vaults) => {
                let seen = vaults
                    .into_iter()
                    .map(|v| (v.name, v.items.len()))
                    .collect();
                Box::new(move |st| st.emergency.released = Some(seen))
            }
            Err(f) => error(&f),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_is_refused_without_the_safety_step() {
        let mut e = EmergencyState::new();
        assert!(!e.may_confirm("g1"), "nothing shown yet");
        e.safety = Some(("g1".into(), "11111 22222".into()));
        assert!(!e.may_confirm("g1"), "shown but not said to match");
        e.safety_matched = true;
        assert!(e.may_confirm("g1"));
        e.safety_changed = true;
        e.clear_safety();
        assert!(
            !e.safety_changed,
            "leaving the step forgets a key-changed warning"
        );
        e.safety = Some(("g1".into(), "1".into()));
        e.safety_matched = true;
        assert!(
            !e.may_confirm("g2"),
            "a match for one grant never confirms another"
        );
        e.clear_safety();
        assert!(!e.may_confirm("g1"), "leaving the step forgets the match");
    }
}
