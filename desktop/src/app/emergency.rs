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
    /// A contact of yours who is confirmed, or whose access is open (grant id).
    Contact(String),
    /// The grantor compares the grantee's safety number before confirming (grant id).
    Safety(String),
    /// As the contact: the number to read out to the grantor (grant id).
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
}

impl EmergencyState {
    /// A confirm may go out only for the grant whose safety number was shown and said to match.
    pub fn may_confirm(&self, id: &str) -> bool {
        self.safety_matched && self.safety.as_ref().is_some_and(|(g, _)| g == id)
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
        let grant = id.clone();
        self.emergency_step(Step::Accept, &grant, move |s| match fe::accept(s, &id) {
            Ok(Some(grants)) => listed(Ok(grants), Mode::List),
            Ok(None) => Box::new(move |st| {
                if let Some(g) = st.emergency.grants.iter_mut().find(|g| g.id == id) {
                    g.status = "accepted".into();
                }
                st.emergency.notice = Some("You accepted the invite.".into());
                st.emergency.mode = Mode::List;
            }),
            Err(words) => Box::new(move |st| st.emergency.problem = Some(words.to_string())),
        });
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
        self.tools_job(move |s| match fe::open(s, &id) {
            Ok(vaults) => {
                let seen = vaults
                    .into_iter()
                    .map(|v| {
                        let n = v.items.iter().filter(|(_, i)| i.trashed.is_none()).count();
                        (v.name, n)
                    })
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
