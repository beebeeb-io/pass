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
}

impl EmergencyState {
    pub fn new() -> Self {
        EmergencyState {
            mode: Mode::List,
            grants: Vec::new(),
            loaded: false,
            email: TextEdit::default(),
            wait_days: 7,
            released: None,
            problem: None,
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
        self.screen = Screen::Emergency;
        self.tools_job(|s| listed(fe::list(s), Mode::List));
    }

    pub fn close_emergency(&mut self) {
        self.emergency.email.clear();
        self.emergency.problem = None;
        self.emergency.released = None;
        self.screen = if self.open.is_some() { Screen::Vault } else { Screen::Locked };
    }

    /// Back to the list from the form or a request.
    pub fn emergency_back(&mut self) {
        self.emergency.mode = Mode::List;
        self.emergency.problem = None;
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

    /// Give an accepted contact the key (the grantor's confirm).
    pub fn emergency_confirm(&mut self, id: String) {
        self.touch();
        self.emergency.problem = None;
        self.tools_job(move |s| listed(fe::confirm(s, &id), Mode::List));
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
                let seen = vaults.into_iter().map(|v| (v.name, v.items.len())).collect();
                Box::new(move |st| st.emergency.released = Some(seen))
            }
            Err(f) => error(&f),
        });
    }
}
