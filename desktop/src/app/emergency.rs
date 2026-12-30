//! The emergency area of the window state: trusted contacts, the invite form, a contact's request with the
//! wait that is left (PM-24, PM-24b), and the grants where this account is the contact.

use beebeeb_pass::emergency::{EmergencyVault, Grant};

use super::*;
use crate::flow::emergency as fe;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    List,
    Add,
    /// A contact's request (grant id).
    Request(String),
    /// A contact of yours who is confirmed, or whose access is open (grant id).
    Contact(String),
    /// The grantor compares the grantee's safety number before confirming (grant id).
    Safety(String),
    /// As the contact: the number to read out to the grantor (grant id). With `EmergencyState::changed` it is the number of
    /// a new key, and accepting or opening goes on from here.
    Number(String),
}

/// The question that is open over the page of a contact, or over the list (`Remove` and `Stop`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// Include one-time codes?
    Include,
    /// Leave them out again?
    LeaveOut,
    /// Take open access back?
    Revoke,
    /// Remove a contact of yours?
    Remove,
    /// Stop being the contact of somebody?
    Stop,
}

/// A step for a grant that takes a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Confirm,
    Codes,
    Revoke,
    Deny,
    Allow,
    Accept,
    Open,
    Decline,
    Remove,
    Stop,
}

impl Step {
    /// What stands there when `Remove`, `Stop` or `Decline` went through.
    fn ended(self, who: Option<&str>) -> String {
        match (self, who) {
            (Step::Decline, _) => "Invite declined.".into(),
            (Step::Stop, who) => format!(
                "You are no longer a trusted contact for {}.",
                who.unwrap_or("this person")
            ),
            (_, Some(who)) => format!("{who} is no longer a trusted contact."),
            (_, None) => "This person is no longer a trusted contact.".into(),
        }
    }

    /// And when it did not. The reason comes after it.
    fn not_ended(self, who: Option<&str>) -> String {
        let person = who.unwrap_or("this person");
        match self {
            Step::Decline => format!("Couldn't decline the invite from {person}."),
            Step::Stop => format!("Couldn't stop being a contact for {person}."),
            _ => format!("Couldn't remove {}.", who.unwrap_or("this contact")),
        }
    }
}

pub struct EmergencyState {
    pub mode: Mode,
    pub grants: Vec<Grant>,
    pub loaded: bool,
    pub email: TextEdit,
    pub wait_days: u32,
    /// The page opened while another job ran: its list is read when that is done.
    pub(super) owed: bool,
    /// Names and item counts of a released grant's vaults; the items themselves are never kept.
    pub released: Option<Vec<(String, usize)>>,
    pub problem: Option<String>,
    /// What was just done, on the page of the contact.
    pub notice: Option<String>,
    /// Read it through `question`, which checks that it still fits the contact.
    pub asking: Option<Ask>,
    /// The grant that `Remove` or `Stop` asks about (its id).
    about: Option<String>,
    /// The step that runs now and the grant it is for. Set and cleared by `emergency_step`.
    pub running: Option<(Step, String)>,
    /// The safety number being compared: (grant id, groups). Set only by a successful read.
    pub safety: Option<(String, String)>,
    /// The grantor said the numbers match, for the grant in `safety`.
    pub safety_matched: bool,
    /// The contact's key is not the one pinned: the number shown is the new one, and confirming replaces the pin.
    pub safety_changed: bool,
    /// With `safety_changed`: the account the new key belongs to, for the re-pin.
    pub safety_user: String,
    /// The grantor's key is not the one pinned: what goes on once the number in `safety` is compared (`Accept` or `Open`),
    /// and the key it belongs to.
    pub changed: Option<(Step, fe::NewNumber)>,
}

impl EmergencyState {
    /// A confirm may go out only for the grant whose safety number was shown and said to match.
    pub fn may_confirm(&self, id: &str) -> bool {
        self.safety_matched && self.safety.as_ref().is_some_and(|(g, _)| g == id)
    }

    /// What goes on for this grant after a changed key, with the address and the compared number to pin. `None` before the
    /// person said that the number on the page matches.
    fn may_go_on(&self, id: &str) -> Option<(Step, String, fe::NewNumber)> {
        if !self.may_confirm(id) {
            return None;
        }
        let (step, n) = self.changed.clone()?;
        let email = fe::address(self.grant(id)?).unwrap_or_default();
        Some((step, email.to_string(), n))
    }

    /// Whether `step` runs now for this grant.
    pub fn runs(&self, step: Step, id: &str) -> bool {
        self.running
            .as_ref()
            .is_some_and(|(s, g)| *s == step && g == id)
    }

    fn clear_safety(&mut self) {
        self.safety = None;
        self.safety_matched = false;
        self.safety_changed = false;
        self.safety_user.clear();
        self.changed = None;
    }

    /// What the last step said or asked goes with the next one.
    fn fresh(&mut self) {
        self.problem = None;
        self.notice = None;
        self.asking = None;
        self.about = None;
    }

    /// The open question and the contact it is about. The list may have been read again under it: then it counts only while
    /// the contact is still in the state it asks about.
    pub fn question(&self) -> Option<(Ask, &Grant)> {
        let ask = self.asking?;
        // These two stand over the list as well, and hold for every state of the grant.
        if matches!(ask, Ask::Remove | Ask::Stop) {
            let g = self.grant(self.about.as_ref()?)?;
            return (g.mine == (ask == Ask::Remove)).then_some((ask, g));
        }
        let (Mode::Request(id) | Mode::Contact(id)) = &self.mode else {
            return None;
        };
        let g = self.grant(id).filter(|g| g.mine)?;
        let fits = match ask {
            Ask::Include => g.codes == Some(false),
            Ask::LeaveOut => g.codes == Some(true),
            Ask::Revoke => g.status == "released",
            Ask::Remove | Ask::Stop => false,
        };
        fits.then_some((ask, g))
    }

    pub fn new() -> Self {
        EmergencyState {
            mode: Mode::List,
            grants: Vec::new(),
            loaded: false,
            email: TextEdit::default(),
            wait_days: 7,
            owed: false,
            released: None,
            problem: None,
            notice: None,
            asking: None,
            about: None,
            running: None,
            safety: None,
            safety_matched: false,
            safety_changed: false,
            safety_user: String::new(),
            changed: None,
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

/// `error` for a step that writes in several vaults: some of it may have been stored, so the vaults are read again.
fn error_reload(f: &Fail) -> Apply {
    let say = error(f);
    Box::new(move |st| {
        say(st);
        st.reload_vaults();
    })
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

/// The invite is accepted. `None`: the list could not be read after it.
fn accepted(id: String, grants: Option<Vec<Grant>>) -> Apply {
    Box::new(move |st| {
        let e = &mut st.emergency;
        match grants {
            Some(grants) => {
                e.grants = grants;
                e.loaded = true;
            }
            None => {
                if let Some(g) = e.grants.iter_mut().find(|g| g.id == id) {
                    g.status = "accepted".into();
                }
                e.notice = Some("You accepted the invite.".into());
            }
        }
        e.clear_safety();
        e.mode = Mode::List;
    })
}

/// The vaults are open: only their names and how many items they hold stay in the window.
fn opened(vaults: Vec<EmergencyVault>) -> Apply {
    let seen = vaults
        .into_iter()
        .map(|v| {
            let n = v.items.iter().filter(|(_, i)| i.trashed.is_none()).count();
            (v.name, n)
        })
        .collect();
    Box::new(move |st| {
        st.emergency.released = Some(seen);
        st.emergency.clear_safety();
        st.emergency.mode = Mode::List;
    })
}

/// The grantor's key changed and nothing went through: the page with the new number, not compared yet.
fn compare_new(step: Step, id: String, n: fe::NewNumber) -> Apply {
    Box::new(move |st| {
        // Closed meanwhile: nothing of it stays, the next accept or open asks again.
        if st.screen != Screen::Emergency {
            return;
        }
        let e = &mut st.emergency;
        e.clear_safety();
        e.safety = Some((id.clone(), n.digits.clone()));
        e.changed = Some((step, n));
        e.mode = Mode::Number(id);
    })
}

impl State {
    /// `tools_job` for a step of a contact: its button says that it runs until the answer is there.
    fn emergency_step(
        &mut self,
        step: Step,
        id: &str,
        work: impl FnOnce(&Shared) -> Apply + Send + 'static,
    ) {
        if self.busy || self.is_local() {
            return;
        }
        self.emergency.running = Some((step, id.to_string()));
        self.tools_job(move |s| {
            let apply = work(s);
            Box::new(move |st| {
                st.emergency.running = None;
                apply(st);
            })
        });
        // No worker could start: no answer comes.
        if !self.busy {
            self.emergency.running = None;
        }
    }

    pub fn open_emergency(&mut self) {
        self.touch();
        self.emergency.mode = Mode::List;
        self.emergency.fresh();
        self.emergency.released = None;
        self.emergency.clear_safety();
        self.screen = Screen::Emergency;
        self.load_emergency();
    }

    /// Read the list; the person may have gone on to the form meanwhile, so the page stays what it is.
    pub(super) fn load_emergency(&mut self) {
        self.emergency.owed = self.busy;
        self.tools_job(|s| match fe::list(s) {
            Ok(grants) => Box::new(move |st| {
                st.emergency.grants = grants;
                st.emergency.loaded = true;
            }),
            Err(f) => error(&f),
        });
    }

    pub fn close_emergency(&mut self) {
        self.emergency.email.clear();
        self.emergency.fresh();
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
        self.emergency.fresh();
        self.emergency.clear_safety();
        self.emergency.email.clear();
    }

    pub fn emergency_add(&mut self) {
        self.emergency.mode = Mode::Add;
        self.emergency.fresh();
    }

    pub fn emergency_wait(&mut self, days: u32) {
        self.emergency.wait_days = days;
    }

    pub fn emergency_show(&mut self, id: String) {
        self.emergency.fresh();
        self.emergency.mode = Mode::Request(id);
    }

    /// The page of a contact of yours: one-time codes, and taking open access back.
    pub fn emergency_contact(&mut self, id: String) {
        self.touch();
        self.emergency.fresh();
        self.emergency.mode = Mode::Contact(id);
    }

    /// Open a question over the page of a contact. Nothing is written before the yes.
    pub fn emergency_ask(&mut self, ask: Ask) {
        self.touch();
        self.emergency.fresh();
        self.emergency.asking = Some(ask);
    }

    /// "Remove" and "Stop being a contact", on the list or on the page of the contact.
    pub fn emergency_ask_end(&mut self, ask: Ask, id: String) {
        self.emergency_ask(ask);
        self.emergency.about = Some(id);
    }

    pub fn emergency_ask_cancel(&mut self) {
        self.touch();
        self.emergency.asking = None;
    }

    /// The yes to the open question.
    pub fn emergency_ask_yes(&mut self) {
        // The question stays while another job runs: a yes never gets lost.
        if self.busy {
            return;
        }
        let Some((ask, id)) = self.emergency.question().map(|(a, g)| (a, g.id.clone())) else {
            self.emergency.asking = None;
            return;
        };
        match ask {
            Ask::Include => self.emergency_codes(id, true),
            Ask::LeaveOut => self.emergency_codes(id, false),
            Ask::Revoke => self.emergency_decide(id, false),
            Ask::Remove => self.emergency_end(id, Step::Remove),
            Ask::Stop => self.emergency_end(id, Step::Stop),
        }
    }

    /// Decline an invite. No question: nothing is lost, and they can invite you again.
    pub fn emergency_decline(&mut self, id: String) {
        self.touch();
        self.emergency_end(id, Step::Decline);
    }

    /// End a grant from your side of it. Once the server took it, it is over, whatever the list says that is read after it.
    fn emergency_end(&mut self, id: String, step: Step) {
        if self.busy {
            return;
        }
        self.emergency.fresh();
        let who = self
            .emergency
            .grant(&id)
            .and_then(fe::address)
            .map(str::to_string);
        let grant = id.clone();
        self.emergency_step(step, &grant, move |s| match fe::remove(s, &id) {
            Ok(()) => {
                let read = fe::list(s);
                Box::new(move |st| {
                    let e = &mut st.emergency;
                    match read {
                        Ok(grants) => e.grants = grants,
                        Err(f) => e.problem = Some(f.words().to_string()),
                    }
                    e.grants.retain(|g| g.id != id);
                    if step == Step::Stop {
                        // What their open vaults were called goes too.
                        e.released = None;
                    }
                    e.notice = Some(step.ended(who.as_deref()));
                    e.mode = Mode::List;
                })
            }
            Err(f) => {
                let words = format!(
                    "{} {}",
                    step.not_ended(who.as_deref()),
                    fe::remove_words(&f)
                );
                Box::new(move |st| st.emergency.problem = Some(words))
            }
        });
    }

    /// Include the one-time codes for a contact, or leave them out.
    pub fn emergency_codes(&mut self, id: String, allow: bool) {
        self.touch();
        self.emergency.fresh();
        let Some(who) = self.emergency.grant(&id).map(|g| g.email.clone()) else {
            return;
        };
        let grant = id.clone();
        self.emergency_step(Step::Codes, &grant, move |s| {
            match fe::codes(s, &id, allow) {
                Ok(grants) => Box::new(move |st| {
                    st.emergency.grants = grants;
                    st.emergency.notice = Some(if allow {
                        format!("One-time codes are included for {who}.")
                    } else {
                        format!("One-time codes are left out for {who}.")
                    });
                    st.reload_vaults();
                }),
                Err(f) => error_reload(&f),
            }
        });
    }

    pub fn emergency_invite(&mut self) {
        self.touch();
        let Some(email) = fe::clean_email(&self.emergency.email.text) else {
            self.emergency.problem = Some("Type the Beebeeb address of the person.".into());
            return;
        };
        // The server takes it and stores nothing.
        if email.eq_ignore_ascii_case(self.account_email().trim()) {
            self.emergency.problem =
                Some("That is your own address. Type the address of someone you trust.".into());
            return;
        }
        if self.busy {
            return;
        }
        self.emergency.problem = None;
        self.emergency.notice = None;
        let days = self.emergency.wait_days;
        self.tools_job(move |s| match fe::invite(s, &email, days) {
            Ok(Some(grants)) => Box::new(move |st| {
                st.emergency.grants = grants;
                st.emergency.email.clear();
                st.emergency.mode = Mode::List;
                st.emergency.notice = Some(format!("The invite was sent to {email}."));
            }),
            Ok(None) => Box::new(move |st| {
                st.emergency.email.clear();
                st.emergency.mode = Mode::List;
                st.emergency.notice =
                    Some("The invite was sent. Open this page again to see it.".into());
            }),
            Err(words) => Box::new(move |st| st.emergency.problem = Some(words.to_string())),
        });
    }

    /// Step one of the grantor's confirm: read the contact's safety number and show it.
    pub fn emergency_safety(&mut self, id: String) {
        self.touch();
        self.emergency.fresh();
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
        let grant = id.clone();
        self.emergency_step(Step::Confirm, &grant, move |s| match fe::confirm(s, &id, &email, repin.as_deref()) {
            Ok(grants) => Box::new(move |st| {
                st.emergency.clear_safety();
                st.emergency.grants = grants;
                st.emergency.loaded = true;
                // Confirmed, but the codes could not be included: the page of the contact asks for them.
                let no_codes = st.emergency.grant(&id).is_some_and(|g| g.codes == Some(false));
                st.emergency.mode = if no_codes {
                    Mode::Contact(id)
                } else {
                    Mode::List
                };
                st.reload_vaults();
            }),
            Err(fe::ConfirmFail::Changed { new_digits, user_id }) => Box::new(move |st| {
                st.emergency.safety = Some((id, new_digits));
                st.emergency.safety_matched = false;
                st.emergency.safety_changed = true;
                st.emergency.safety_user = user_id;
                st.emergency.problem = Some(format!("{email}'s key changed since you pinned it. Compare the new number with them before you trust it."));
                st.reload_vaults();
            }),
            Err(fe::ConfirmFail::Other(f)) => error_reload(&f),
        });
    }

    /// As the contact: accept an invite (this pins the grantor's key).
    pub fn emergency_accept(&mut self, id: String) {
        self.touch();
        self.emergency.fresh();
        self.emergency_go(Step::Accept, id, None);
    }

    /// Accept or open (`step`). `compared`: the address and the new number of the grantor, after the person compared it.
    fn emergency_go(&mut self, step: Step, id: String, compared: Option<(String, fe::NewNumber)>) {
        let grant = id.clone();
        self.emergency_step(step, &grant, move |s| {
            let compared = compared.as_ref().map(|(email, n)| (email.as_str(), n));
            let went = if step == Step::Open {
                fe::open(s, &id, compared).map(opened)
            } else {
                fe::accept(s, &id, compared).map(|grants| accepted(id.clone(), grants))
            };
            match went {
                Ok(apply) => apply,
                Err(fe::Stopped::Changed(n)) => compare_new(step, id, n),
                Err(fe::Stopped::Other(f)) => error(&f),
            }
        });
    }

    /// The new number was compared: trust that key, and do what stopped on it once more.
    pub fn emergency_go_on(&mut self, id: String) {
        self.touch();
        if self.busy {
            return;
        }
        let Some((step, email, n)) = self.emergency.may_go_on(&id) else {
            self.emergency.problem = Some("Compare the new number with them first.".into());
            return;
        };
        self.emergency.problem = None;
        self.emergency_go(step, id, Some((email, n)));
    }

    /// As the contact: read the number to say out loud to the grantor.
    pub fn emergency_number(&mut self, id: String) {
        self.touch();
        self.emergency.fresh();
        self.emergency.clear_safety();
        self.tools_job(move |s| match fe::safety_number(s, &id) {
            Ok(n) => Box::new(move |st| {
                st.emergency.safety = Some((id.clone(), n));
                st.emergency.mode = Mode::Number(id);
            }),
            Err(f) => error(&f),
        });
    }

    /// Deny or allow a contact's request, then back to the list. Denying open access takes it back: that stays on the page
    /// of the contact and says so there.
    pub fn emergency_decide(&mut self, id: String, approve: bool) {
        self.touch();
        self.emergency.fresh();
        let revoked = self
            .emergency
            .grant(&id)
            .filter(|g| !approve && g.status == "released")
            .map(|g| g.email.clone());
        let grant = id.clone();
        let Some(who) = revoked else {
            let step = if approve { Step::Allow } else { Step::Deny };
            return self.emergency_step(step, &grant, move |s| {
                listed(fe::decide(s, &id, approve), Mode::List)
            });
        };
        self.emergency_step(Step::Revoke, &grant, move |s| match fe::decide(s, &id, false) {
            Ok(grants) => Box::new(move |st| {
                st.emergency.grants = grants;
                st.emergency.notice = Some(format!(
                    "You revoked {who}'s access. They stay your trusted contact and can ask again."
                ));
            }),
            Err(f) => error(&f),
        });
    }

    /// As the contact: ask to open someone's vault.
    pub fn emergency_request(&mut self, id: String) {
        self.touch();
        self.emergency.fresh();
        self.tools_job(move |s| listed(fe::request(s, &id), Mode::List));
    }

    /// As the contact, once released: open the vaults read-only (only their names stay in the window).
    pub fn emergency_open(&mut self, id: String) {
        self.touch();
        self.emergency.fresh();
        self.emergency_go(Step::Open, id, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Backend, fake::Server};
    use beebeeb_core::kdf::MasterKey;
    use beebeeb_core::opaque::{derive_x25519_private, derive_x25519_public};
    use beebeeb_core::recovery::generate_recovery_phrase;
    use beebeeb_pass::api::b64;
    use beebeeb_pass::error::TransportError;
    use beebeeb_pass::peers::PeerStore;

    const ME: &str = "0b6f1c1e-5d52-4a2b-9a57-3f6b0c2a9d11";
    const GRANTOR: &str = "2b6f1c1e-5d52-4a2b-9a57-3f6b0c2a9d12";
    const GRANT: &str = "3b6f1c1e-5d52-4a2b-9a57-3f6b0c2a9d13";

    /// The fake server with one invite from `GRANTOR`, whose key can change.
    #[derive(Clone)]
    struct Invited {
        inner: Server,
        key: Arc<Mutex<String>>,
        accepts: Arc<Mutex<u32>>,
    }

    impl Invited {
        fn new_key(&self, seed: u8) {
            let private = derive_x25519_private(&MasterKey::from_bytes([seed; 32]));
            *self.key.lock().unwrap() = b64(&derive_x25519_public(&private));
        }

        fn accepts(&self) -> u32 {
            *self.accepts.lock().unwrap()
        }
    }

    impl Backend for Invited {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
            let answer = match (method, parts.as_slice()) {
                ("GET", ["v1", "auth", "me"]) => serde_json::json!({ "user_id": ME }),
                ("GET", ["v1", "auth", "public-key", _]) => {
                    serde_json::json!({ "public_key": *self.key.lock().unwrap() })
                }
                ("GET", ["v1", "pass", "emergency"]) => serde_json::json!({
                    "granted": [],
                    "received": [{
                        "id": GRANT,
                        "email": "mara@x.eu",
                        "status": "invited",
                        "wait_days": 7,
                        "grantor_id": GRANTOR,
                    }],
                }),
                ("POST", ["v1", "pass", "emergency", GRANT, "accept"]) => {
                    *self.accepts.lock().unwrap() += 1;
                    serde_json::json!({})
                }
                _ => return self.inner.call(method, path, body),
            };
            Ok((200, answer.to_string()))
        }

        fn set_token(&self, token: Option<&str>) {
            self.inner.set_token(token);
        }
    }

    /// `accept` on a store in memory: the real one stands in a folder that all tests share.
    fn accept(
        s: &State,
        store: &mut PeerStore,
        compared: Option<(&str, &fe::NewNumber)>,
    ) -> Result<(), fe::Stopped> {
        fe::accept_in(&mut s.session.lock().unwrap(), store, GRANT, compared)
    }

    fn changed(r: Result<(), fe::Stopped>) -> fe::NewNumber {
        match r {
            Err(fe::Stopped::Changed(n)) => n,
            r => panic!("no changed key: {r:?}"),
        }
    }

    /// Signed in on the page of the contacts, with the key of `GRANTOR` pinned; then that key changed and an accept stopped
    /// on it, so the new number is on the page.
    fn stopped_on_a_new_key() -> (State, Invited, PeerStore) {
        let inner = Server::default();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        inner.seed_phrase(&phrase);
        let server = Invited {
            inner,
            key: Arc::default(),
            accepts: Arc::default(),
        };
        server.new_key(9);
        let mut s = State::with(
            std::env::temp_dir().join(format!("bbpass-em-{}", Uuid::new_v4())),
            Net::new(server.clone()),
            "http://t/api".into(),
            false,
        );
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "guus@beebeeb.io".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::Recovery;
        s.phrase.text = phrase;
        s.submit_recovery();
        let end = std::time::Instant::now() + Duration::from_secs(120);
        while s.busy {
            assert!(std::time::Instant::now() < end, "the worker never finished");
            std::thread::sleep(Duration::from_millis(20));
            s.drain();
        }
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        let _ = std::fs::remove_dir_all(&s.dir);

        let mut store = PeerStore::default();
        accept(&s, &mut store, None).unwrap();
        assert_eq!(server.accepts(), 1);
        server.new_key(10);
        let n = changed(accept(&s, &mut store, None));
        assert_eq!(server.accepts(), 1, "nothing goes out on a changed key");
        assert_eq!((n.digits.len(), n.user_id.as_str()), (71, GRANTOR));

        s.screen = Screen::Emergency;
        s.emergency.grants = vec![Grant {
            id: GRANT.into(),
            email: "mara@x.eu".into(),
            mine: false,
            wait_days: 7,
            status: "invited".into(),
            requested_at: None,
            wait_started_at: None,
            release_at: None,
            mail_pending: false,
            codes: None,
            travel: false,
        }];
        compare_new(Step::Accept, GRANT.into(), n)(&mut s);
        (s, server, store)
    }

    #[test]
    fn accept_goes_on_after_the_new_number_is_compared() {
        let (mut s, server, mut store) = stopped_on_a_new_key();
        assert_eq!(s.emergency.mode, Mode::Number(GRANT.into()));
        s.emergency_safety_matches();
        let (step, email, n) = s.emergency.may_go_on(GRANT).expect("compared");
        assert_eq!((step, email.as_str()), (Step::Accept, "mara@x.eu"));
        assert_eq!(s.emergency.safety, Some((GRANT.into(), n.digits.clone())));
        accept(&s, &mut store, Some((&email, &n))).unwrap();
        assert_eq!(server.accepts(), 2);
        let pin = store.by_user_id(GRANTOR).unwrap();
        assert!(pin.compared && pin.key_fp == n.key_fp);
        accepted(GRANT.into(), None)(&mut s);
        assert_eq!(s.emergency.mode, Mode::List);
        assert!(s.emergency.safety.is_none() && s.emergency.changed.is_none());
        assert_eq!(s.emergency.grants[0].status, "accepted");
    }

    #[test]
    fn without_they_match_nothing_is_kept() {
        let (mut s, server, store) = stopped_on_a_new_key();
        let n = s.emergency.changed.clone().unwrap().1;
        s.emergency_go_on(GRANT.into());
        assert!(!s.busy, "no job started");
        assert!(s.emergency.problem.is_some(), "and it says why");
        assert_eq!(server.accepts(), 1);
        assert_ne!(store.by_user_id(GRANTOR).unwrap().key_fp, n.key_fp);
        // "Not now".
        s.emergency_back();
        assert_eq!(s.emergency.mode, Mode::List);
        assert!(s.emergency.safety.is_none() && s.emergency.changed.is_none());
        s.emergency_safety_matches();
        assert!(s.emergency.may_go_on(GRANT).is_none());
    }

    #[test]
    fn another_number_meanwhile_asks_again() {
        let (mut s, server, mut store) = stopped_on_a_new_key();
        let pinned = store.by_user_id(GRANTOR).unwrap().key_fp.clone();
        s.emergency_safety_matches();
        let (step, email, first) = s.emergency.may_go_on(GRANT).unwrap();
        server.new_key(11);
        let second = changed(accept(&s, &mut store, Some((&email, &first))));
        assert_ne!(second.digits, first.digits);
        assert_eq!(server.accepts(), 1);
        assert_eq!(store.by_user_id(GRANTOR).unwrap().key_fp, pinned);
        compare_new(step, GRANT.into(), second.clone())(&mut s);
        assert_eq!(s.emergency.safety, Some((GRANT.into(), second.digits)));
        assert!(s.emergency.may_go_on(GRANT).is_none(), "not compared yet");
    }

    #[test]
    fn a_question_counts_only_while_it_fits_the_contact() {
        let mut e = EmergencyState::new();
        e.grants = vec![Grant {
            id: "g1".into(),
            email: "mara@x.io".into(),
            mine: true,
            wait_days: 7,
            status: "active".into(),
            requested_at: None,
            wait_started_at: None,
            release_at: None,
            mail_pending: false,
            codes: Some(false),
            travel: false,
        }];
        e.asking = Some(Ask::Include);
        assert!(e.question().is_none(), "no page of a contact is open");
        e.mode = Mode::Contact("g1".into());
        assert_eq!(e.question().map(|(a, _)| a), Some(Ask::Include));
        e.grants[0].codes = Some(true);
        assert!(e.question().is_none(), "the codes are included already");
        e.asking = Some(Ask::Revoke);
        assert!(e.question().is_none(), "nothing is open");
        e.grants[0].status = "released".into();
        assert_eq!(e.question().map(|(a, _)| a), Some(Ask::Revoke));
        e.fresh();
        assert!(e.question().is_none());
        // Removing is asked over the list too, in every state, and only about a contact of yours.
        e.mode = Mode::List;
        for status in ["invited", "accepted", "requested", "released"] {
            e.grants[0].status = status.into();
            e.asking = Some(Ask::Remove);
            e.about = Some("g1".into());
            assert_eq!(e.question().map(|(a, _)| a), Some(Ask::Remove));
            e.asking = Some(Ask::Stop);
            assert!(e.question().is_none(), "this contact is yours");
        }
        e.grants[0].mine = false;
        assert_eq!(e.question().map(|(a, _)| a), Some(Ask::Stop));
        e.about = Some("gone".into());
        assert!(e.question().is_none(), "the grant is gone");
    }

    #[test]
    fn a_contact_without_a_known_address_is_still_a_sentence() {
        assert_eq!(
            Step::Remove.ended(None),
            "This person is no longer a trusted contact."
        );
        assert_eq!(
            Step::Remove.not_ended(None),
            "Couldn't remove this contact."
        );
        assert_eq!(
            Step::Stop.ended(Some("mara@x.io")),
            "You are no longer a trusted contact for mara@x.io."
        );
        assert_eq!(
            Step::Decline.not_ended(None),
            "Couldn't decline the invite from this person."
        );
    }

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
