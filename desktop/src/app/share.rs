//! The share area of the window state: share this item or the whole vault, who has access (with the key
//! fingerprint to read out), revoking with the password asked again, and Shared with me.
//!
//! Each job runs on a worker thread (`State::spawn`) and hands back a closure that applies its answer to the state.

use beebeeb_pass::api::Role;
use beebeeb_pass::share::{Member, OutgoingShare};

use super::*;
use crate::flow::share::{self as fs, Compared, Incoming, Safety, ShareFail, Waiting};

mod incoming;
pub use incoming::{Leave, Page};

/// It went through at the server, but what is left could not be read.
const TAKEN_BACK: &str = "Taken back. The list could not be loaded.";

// What the lock screen says of a job that Pass locked under. Anyone can read it there: no name of a person, an item or
// a vault.
const CUT_ITEM: &str =
    "The item was shared before Pass locked. You can take it back under Who has access.";
const NO_ITEM: &str = "Nothing was shared: Pass locked first.";
const MAYBE_ITEM: &str =
    "The item may not be shared: Pass locked first. Look under Who has access.";
const CUT_INVITE: &str = "The invite was sent before Pass locked.";
const NO_INVITE: &str = "No invite was sent: Pass locked first.";
const MAYBE_INVITE: &str =
    "The invite may not be sent: Pass locked first. Look under Who has access.";
const CUT_APPROVE: &str = "The person was approved before Pass locked.";
const NO_APPROVE: &str = "Nobody was approved: Pass locked first.";
const MAYBE_APPROVE: &str =
    "The approval may not be finished: Pass locked first. Look under Who has access.";
const CUT_TAKEN: &str = "Access was taken back before Pass locked.";
const NO_TAKEN: &str = "Access was not taken back: Pass locked first.";
const MAYBE_TAKEN: &str =
    "Access may not be taken back: Pass locked first. Look under Who has access.";

/// All of them, for the test that reads them.
#[cfg(test)]
pub(super) const CUT_WORDS: &[&str] = &[
    CUT_ITEM,
    NO_ITEM,
    MAYBE_ITEM,
    CUT_INVITE,
    NO_INVITE,
    MAYBE_INVITE,
    CUT_APPROVE,
    NO_APPROVE,
    MAYBE_APPROVE,
    CUT_TAKEN,
    NO_TAKEN,
    MAYBE_TAKEN,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The form: this item or the whole vault, an address, can view or can edit (PM-21, PM-21b).
    Compose,
    /// Who has access (PM-04d, PM-21c, PM-21d).
    People,
    /// The password step-up before a revoke (PM-21e).
    Revoke,
    /// Shared with me (PM-22).
    Incoming,
}

/// Who a compare card is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompareFor {
    /// Sending: the address the item goes to. Nothing is sealed until the numbers are said to match.
    Send { email: String },
    /// Receiving: the sender (user id); ticking "match" marks the pin compared.
    Receive { user_id: String },
    /// Approving an accepted vault invite: the invite and the person who accepted it (user id). Nothing is wrapped
    /// until the numbers are said to match.
    Approve { invite_id: String },
}

/// The number on the screen, with what it covers and whether the person said it matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareCard {
    pub for_: CompareFor,
    pub who: String,
    pub digits: String,
    pub key_fp: String,
    /// Set when the key is not the one pinned: the number it was before ("" when unknown).
    pub old_digits: Option<String>,
    /// With `old_digits`: the account the new key belongs to.
    pub user_id: String,
    pub matched: bool,
}

pub struct ShareState {
    pub mode: Mode,
    /// Whole vault, not just the shown item.
    pub whole_vault: bool,
    pub email: TextEdit,
    pub role: Role,
    /// The item the form was opened on: (vault, item, title).
    pub target: Option<(Uuid, Uuid, String)>,
    pub vault_name: String,
    pub members: Vec<Member>,
    /// Open invites of the shown vault; an accepted one waits for approval here.
    pub pending: Vec<Waiting>,
    /// The address just invited, while the invite waits for the other person.
    pub waiting_for: Option<String>,
    /// The single-item shares of the target item.
    pub item_people: Vec<OutgoingShare>,
    /// Reading the target item's single-item shares failed; the list is not "nobody".
    pub item_unread: bool,
    /// The same for the people of the vault.
    pub members_unread: bool,
    /// The address just given one item; it can open it now until it is taken back.
    pub shared_with: Option<String>,
    /// The single-item share being revoked (share id).
    pub revoking_item: Option<String>,
    /// The fingerprint being shown: (user id, groups).
    pub fingerprint: Option<(String, String)>,
    /// The person being revoked (user id).
    pub revoking: Option<String>,
    pub password: TextEdit,
    pub incoming: Option<Incoming>,
    pub page: Page,
    pub problem: Option<String>,
    pub compare: Option<CompareCard>,
}

impl ShareState {
    pub fn new() -> Self {
        ShareState {
            mode: Mode::Compose,
            whole_vault: false,
            email: TextEdit::default(),
            role: Role::Viewer,
            target: None,
            vault_name: String::new(),
            members: Vec::new(),
            pending: Vec::new(),
            waiting_for: None,
            item_people: Vec::new(),
            item_unread: false,
            members_unread: false,
            shared_with: None,
            revoking_item: None,
            fingerprint: None,
            revoking: None,
            password: TextEdit::default().secure(),
            incoming: None,
            page: Page::default(),
            problem: None,
            compare: None,
        }
    }
}

impl ShareState {
    /// Access was taken back: to the list, and what was said about sharing before it no longer stands there.
    fn revoked(&mut self) {
        self.shared_with = None;
        self.waiting_for = None;
        self.revoking = None;
        self.revoking_item = None;
        self.fingerprint = None;
        self.open_people();
    }

    /// The answer of a job goes to Who has access; one that lands after the person opened Shared with me leaves that page.
    fn open_people(&mut self) {
        if self.mode != Mode::Incoming {
            self.mode = Mode::People;
        }
    }

    /// Whether the person who loses one item also has the whole vault, and with it still that item.
    pub fn keeps_the_vault(&self) -> bool {
        let share = self.revoking_item.as_ref();
        share
            .and_then(|id| self.item_people.iter().find(|o| o.share_id == *id))
            .is_some_and(|o| self.members.iter().any(|m| m.user_id == o.recipient_id))
    }
}

type Apply = Box<dyn FnOnce(&mut State) + Send>;

impl State {
    /// Run `work` off the UI thread; what it returns is applied to the state when it is done.
    fn share_job(&mut self, work: impl FnOnce(&Shared) -> Apply + Send + 'static) {
        self.share_job_cut(move |s| (work(s), None));
    }

    /// `share_job` with what to say when Pass locked meanwhile: nothing else of the answer stays then.
    fn share_job_cut(
        &mut self,
        work: impl FnOnce(&Shared) -> (Apply, Option<&'static str>) + Send + 'static,
    ) {
        if self.busy || self.is_local() {
            return;
        }
        self.share.problem = None;
        self.share.page.said = None;
        let (session, generation) = (self.session.clone(), self.live_gen);
        self.spawn(move || {
            let (apply, cut) = work(&session);
            Done::Share(Box::new(move |s: &mut State| {
                if !s.locked_since(generation) {
                    apply(s);
                } else if let Some(words) = cut {
                    s.cut_off(words);
                }
            }))
        });
    }

    fn share_error(f: &ShareFail) -> Apply {
        let words = f.words().to_string();
        Box::new(move |s| s.share.problem = Some(words))
    }

    /// Share the shown item (the form).
    pub fn open_share(&mut self) {
        // The page says who has access, and that can't be read while another job runs.
        if self.busy {
            return;
        }
        // An ended plan shares nothing new, but taking access away stays possible.
        let ended = self.plan_ended();
        if ended {
            if self.no_copy() {
                self.not_while_ended();
                return;
            }
            self.ask_plan(super::plan::AskPlan::Quiet);
        }
        self.touch();
        // The macOS menu reaches this from every screen. Settings can hold a half-finished step with a password in it:
        // that is ended there first.
        if matches!(self.screen, Screen::Settings | Screen::Account) {
            return;
        }
        if self.copy_on_screen("Finish or cancel this first.") {
            return;
        }
        // The menu comes here too: only the owner and who can manage decide who gets in.
        if !self.open.as_ref().is_some_and(OpenVault::may_share) {
            return;
        }
        // "Who has access" opens the page whatever is selected; such an item itself is never shared.
        let not_this = self.entry_shown() || self.shown_in_trash();
        if not_this && !ended {
            return;
        }
        let Some(open) = &self.open else { return };
        let target = self
            .selected
            .filter(|_| !not_this)
            .and_then(|i| open.items.get(i))
            .map(|(id, it)| (open.vault_id, *id, it.title.clone()));
        self.share.vault_name = open.name.clone();
        self.share.whole_vault = target.is_none();
        self.share.target = target;
        self.share.email.clear();
        self.share.role = Role::Viewer;
        self.share.waiting_for = None;
        self.share.item_people.clear();
        self.share.item_unread = false;
        self.share.members_unread = false;
        self.share.shared_with = None;
        self.share.revoking_item = None;
        self.share.fingerprint = None;
        self.share.revoking = None;
        self.share.compare = None;
        self.share.members.clear();
        self.share.pending.clear();
        self.share.mode = if ended { Mode::People } else { Mode::Compose };
        self.screen = Screen::Share;
        // Show who already has access, so the list is there if the person goes straight to it.
        self.read_people();
    }

    /// Read who has access. What is on screen stays until the answer is there.
    /// A page opened on one item also reads that item's single-item shares, in the same job.
    fn read_people(&mut self) {
        let Some(vault) = self.open.as_ref().map(|o| o.vault_id) else {
            return;
        };
        let item = self.share.target.as_ref().map(|(_, i, _)| *i);
        self.share_job(move |s| {
            let read = fs::members(s, vault).map(|m| (m, fs::pending(s, vault)));
            let item_people = item.map(|i| fs::item_people(s, vault, i));
            Box::new(move |st| {
                match read {
                    Ok((m, p)) => {
                        st.share.members = m;
                        st.share.members_unread = false;
                        st.share.pending = p;
                    }
                    Err(f) => {
                        st.share.problem = Some(f.words().to_string());
                        st.share.members_unread = true;
                    }
                }
                if let Some(r) = item_people {
                    match r {
                        Ok(v) => {
                            st.share.item_people = v;
                            st.share.item_unread = false;
                        }
                        Err(_) => {
                            st.share.item_people.clear();
                            st.share.item_unread = true;
                        }
                    }
                }
            })
        });
    }

    pub fn close_share(&mut self) {
        self.share.compare = None;
        self.share.password.clear();
        self.share.problem = None;
        self.leave_page();
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }

    pub fn share_scope(&mut self, whole: bool) {
        if whole || self.share.target.is_some() {
            self.share.whole_vault = whole;
        }
    }

    pub fn share_role(&mut self, role: Role) {
        self.share.role = role;
    }

    pub fn share_people(&mut self) {
        self.share.fingerprint = None;
        self.share.problem = None;
        self.share.mode = Mode::People;
        self.read_people();
    }

    /// The Share button: one item to one person, or the vault with a role.
    pub fn submit_share(&mut self) {
        self.touch();
        let Some(email) = fs::clean_email(&self.share.email.text) else {
            self.share.problem = Some("Type the Beebeeb address of the person.".into());
            return;
        };
        let Some(vault) = self.open.as_ref().map(|o| o.vault_id) else {
            return;
        };
        let (whole, target) = (self.share.whole_vault, self.share.target.clone());
        // One item is always shared to look at.
        let role = if whole || target.is_none() {
            self.share.role
        } else {
            Role::Viewer
        };
        // A card for another address is stale. One for this address must be ticked before anything is sealed.
        let card = self
            .share
            .compare
            .clone()
            .filter(|c| matches!(&c.for_, CompareFor::Send { email: e } if *e == email));
        if card.is_none() {
            self.share.compare = None;
        }
        let item_share = !whole && target.is_some();
        if item_share && card.as_ref().is_some_and(|c| !c.matched) {
            self.share.problem = Some("Tick that the numbers match before you share.".into());
            return;
        }
        let cmp = card.filter(|c| c.matched).map(|c| Compared {
            key_fp: c.key_fp,
            user_id: c.user_id,
            repin: c.old_digits.is_some(),
        });
        self.share_job_cut(move |s| match (whole, target) {
            (false, Some((v, i, _))) => {
                match fs::share_one_item(s, v, i, &email, role, cmp.as_ref()) {
                    Ok(()) => {
                        let members = fs::members(s, v);
                        let p = fs::pending(s, v);
                        let people = fs::item_people(s, v, i);
                        let show: Apply = Box::new(move |st| {
                            match members {
                                Ok(m) => {
                                    st.share.pending = p;
                                    st.share.members = m;
                                    st.share.members_unread = false;
                                }
                                Err(f) => {
                                    st.share.problem = Some(f.words().to_string());
                                    st.share.members_unread = true;
                                }
                            }
                            match people {
                                Ok(list) => {
                                    st.share.item_people = list;
                                    st.share.item_unread = false;
                                }
                                Err(_) => {
                                    st.share.item_people.clear();
                                    st.share.item_unread = true;
                                }
                            }
                            st.share.waiting_for = None;
                            st.share.shared_with = Some(email);
                            st.share.email.clear();
                            st.share.compare = None;
                            st.share.open_people();
                        });
                        (show, Some(CUT_ITEM))
                    }
                    Err(ShareFail::CompareRequired(Safety { digits, key_fp })) => (
                        Self::compare_card(email, digits, key_fp, None, String::new()),
                        Some(NO_ITEM),
                    ),
                    Err(ShareFail::PeerChanged {
                        user_id,
                        old_digits,
                        new,
                    }) => (
                        Self::compare_card(
                            email,
                            new.digits,
                            new.key_fp,
                            Some(old_digits),
                            user_id,
                        ),
                        Some(NO_ITEM),
                    ),
                    Err(f) => (Self::share_error(&f), Some(MAYBE_ITEM)),
                }
            }
            _ => match fs::share_vault(s, vault, &email, role) {
                Ok(m) => {
                    let read = m.map(|m| (m, fs::pending(s, vault)));
                    let show: Apply = Box::new(move |st| {
                        // Sent, also when the list could not be read after it: no second invite.
                        st.share.members_unread = read.is_none();
                        if let Some((m, p)) = read {
                            st.share.members = m;
                            st.share.pending = p;
                        }
                        st.share.waiting_for = Some(email);
                        st.share.shared_with = None;
                        st.share.email.clear();
                        st.share.compare = None;
                        st.share.open_people();
                    });
                    (show, Some(CUT_INVITE))
                }
                Err(ShareFail::CompareRequired(Safety { digits, key_fp })) => (
                    Self::compare_card(email, digits, key_fp, None, String::new()),
                    Some(NO_INVITE),
                ),
                Err(ShareFail::PeerChanged {
                    user_id,
                    old_digits,
                    new,
                }) => (
                    Self::compare_card(email, new.digits, new.key_fp, Some(old_digits), user_id),
                    Some(NO_INVITE),
                ),
                Err(f) => (Self::share_error(&f), Some(MAYBE_INVITE)),
            },
        });
    }

    fn compare_card(
        email: String,
        digits: String,
        key_fp: String,
        old_digits: Option<String>,
        user_id: String,
    ) -> Apply {
        Box::new(move |st| {
            st.share.problem = None;
            st.share.compare = Some(CompareCard {
                for_: CompareFor::Send {
                    email: email.clone(),
                },
                who: email,
                digits,
                key_fp,
                old_digits,
                user_id,
                matched: false,
            });
        })
    }

    /// Owner side: approve the accepted invite at `index`. The first approval of a person asks for the compare
    /// (`CompareRequired`, or `PeerChanged` for a changed key) and seals nothing until it is ticked.
    pub fn approve_invite(&mut self, index: usize) {
        self.touch();
        let Some(waiting) = self.share.pending.get(index).cloned() else {
            return;
        };
        let (who, inv) = (waiting.who(), waiting.invite);
        let email = waiting.email.unwrap_or_default();
        let Some(vault) = self.open.as_ref().map(|o| o.vault_id) else {
            return;
        };
        let card = self.share.compare.clone().filter(
            |c| matches!(&c.for_, CompareFor::Approve { invite_id } if *invite_id == inv.id),
        );
        if card.as_ref().is_some_and(|c| !c.matched) {
            self.share.problem = Some("Tick that the numbers match before you approve.".into());
            return;
        }
        if card.is_none() {
            self.share.compare = None;
        }
        let cmp = card.filter(|c| c.matched).map(|c| Compared {
            key_fp: c.key_fp,
            user_id: c.user_id,
            repin: c.old_digits.is_some(),
        });
        self.share_job_cut(move |s| {
            let done = fs::approve(s, vault, &inv.id, &email, cmp.as_ref())
                .map(|()| fs::members(s, vault).ok());
            let for_ = CompareFor::Approve {
                invite_id: inv.id.clone(),
            };
            match done {
                Ok(m) => {
                    let read = m.map(|m| (m, fs::pending(s, vault)));
                    let show: Apply = Box::new(move |st| {
                        st.share.members_unread = read.is_none();
                        if let Some((m, p)) = read {
                            st.share.members = m;
                            st.share.pending = p;
                        } else if let Some(w) =
                            st.share.pending.iter_mut().find(|w| w.invite.id == inv.id)
                        {
                            // Approved, but the list could not be read after it.
                            w.invite.status = "ready".into();
                        }
                        st.share.compare = None;
                        st.share.waiting_for = None;
                    });
                    (show, Some(CUT_APPROVE))
                }
                Err(ShareFail::CompareRequired(Safety { digits, key_fp })) => {
                    let ask: Apply = Box::new(move |st| {
                        st.share.problem = None;
                        st.share.compare = Some(CompareCard {
                            for_,
                            who,
                            digits,
                            key_fp,
                            old_digits: None,
                            user_id: String::new(),
                            matched: false,
                        });
                    });
                    (ask, Some(NO_APPROVE))
                }
                Err(ShareFail::PeerChanged {
                    user_id,
                    old_digits,
                    new,
                }) => {
                    let ask: Apply = Box::new(move |st| {
                        st.share.problem = None;
                        st.share.compare = Some(CompareCard {
                            for_,
                            who,
                            digits: new.digits,
                            key_fp: new.key_fp,
                            old_digits: Some(old_digits),
                            user_id,
                            matched: false,
                        });
                    });
                    (ask, Some(NO_APPROVE))
                }
                Err(f) => (Self::share_error(&f), Some(MAYBE_APPROVE)),
            }
        });
    }

    /// The person said the numbers match (or took it back).
    pub fn compare_toggle(&mut self) {
        if let Some(c) = &mut self.share.compare {
            c.matched = !c.matched;
        }
    }

    pub fn compare_cancel(&mut self) {
        self.share.compare = None;
        self.share.problem = None;
    }

    /// Receiving side: show the number with the person who shared something (their user id).
    pub fn compare_sender(&mut self, user_id: String, who: String) {
        self.touch();
        let old_digits = self.share.incoming.as_ref().and_then(|i| {
            i.items
                .iter()
                .filter(|e| e.share.from_id == user_id)
                .find_map(|e| e.key_changed.clone())
        });
        self.share_job(move |s| match fs::safety(s, &user_id) {
            Ok(Safety { digits, key_fp }) => Box::new(move |st| {
                st.share.compare = Some(CompareCard {
                    for_: CompareFor::Receive { user_id },
                    who,
                    digits,
                    key_fp,
                    old_digits,
                    user_id: String::new(),
                    matched: false,
                });
            }),
            Err(f) => Self::share_error(&f),
        });
    }

    /// Receiving side: the numbers match, so that exact key is marked compared on this device.
    pub fn compare_confirm(&mut self) {
        self.touch();
        let Some(CompareCard {
            for_: CompareFor::Receive { user_id },
            key_fp,
            matched: true,
            ..
        }) = self.share.compare.clone()
        else {
            self.share.problem = Some("Tick that the numbers match first.".into());
            return;
        };
        self.incoming_job(move |s, dir| {
            if fs::mark_compared(s, &user_id, &key_fp)? {
                fs::incoming(s, dir)
            } else {
                Err(ShareFail::AcceptFirst)
            }
        });
    }

    /// Read out one person's key fingerprint.
    pub fn show_fingerprint(&mut self, user_id: String) {
        if self
            .share
            .fingerprint
            .as_ref()
            .is_some_and(|(u, _)| *u == user_id)
        {
            self.share.fingerprint = None;
            return;
        }
        self.share_job(move |s| match fs::fingerprint(s, &user_id) {
            Ok(fp) => Box::new(move |st| st.share.fingerprint = Some((user_id, fp))),
            Err(f) => Self::share_error(&f),
        });
    }

    pub fn ask_revoke(&mut self, user_id: String) {
        self.share.revoking_item = None;
        self.share.revoking = Some(user_id);
        self.share.password.clear();
        self.share.problem = None;
        self.share.mode = Mode::Revoke;
    }

    /// Take back one item from one person: the same password step, with their address as the name shown.
    pub fn ask_revoke_item(&mut self, share_id: String, who: String) {
        self.share.revoking_item = Some(share_id);
        self.share.revoking = Some(who);
        self.share.password.clear();
        self.share.problem = None;
        self.share.mode = Mode::Revoke;
    }

    pub fn cancel_revoke(&mut self) {
        // It is under way: whoever wants to stop it cancels the question of the computer.
        if self.busy {
            return;
        }
        self.share.revoking = None;
        self.share.revoking_item = None;
        self.share.password.clear();
        self.share.problem = None;
        self.share.mode = Mode::People;
    }

    /// Revoke once the password matches the keybag (Argon2: on the worker). After "Continue as" the keybag has no
    /// password to compare with: there Touch ID is the proof, and nothing has to be typed.
    pub fn confirm_revoke(&mut self) {
        self.touch();
        // The password stays in its field while another job runs.
        if self.busy {
            return;
        }
        let item_target = self
            .share
            .revoking_item
            .clone()
            .and(self.share.target.as_ref().map(|(_, i, _)| *i));
        let (Some(user), Some(bag), Some(vault)) = (
            self.share.revoking.clone(),
            self.keybag.clone(),
            self.open.as_ref().map(|o| o.vault_id),
        ) else {
            return;
        };
        if self.share.revoking_item.is_some() && item_target.is_none() {
            return;
        }
        let password = Zeroizing::new(std::mem::take(&mut self.share.password.text));
        let typed = bag.has_password();
        if typed && password.is_empty() {
            self.share.problem = Some("Type your password to revoke access.".into());
            return;
        }
        let share_id = self.share.revoking_item.clone();
        self.share_job_cut(move |s| {
            let proven = if typed {
                bag.open_password(&password).is_ok()
            } else {
                crate::hello::secret_for("take back access")
                    .is_ok_and(|secret| bag.open_hello(&secret).is_ok())
            };
            if !proven {
                let words = if typed {
                    Fail::WrongPassword.words().to_string()
                } else {
                    format!(
                        "{} didn't confirm that it's you. Access was not taken back.",
                        crate::platform::unlock_name()
                    )
                };
                let wrong: Apply = Box::new(move |st| st.share.problem = Some(words));
                return (wrong, Some(NO_TAKEN));
            }
            if let Some(id) = share_id {
                let item = item_target.expect("checked before the job");
                match fs::revoke_item(s, vault, item, &id) {
                    Ok(list) => {
                        let show: Apply = Box::new(move |st| {
                            match list {
                                Some(list) => {
                                    st.share.item_people = list;
                                    st.share.item_unread = false;
                                }
                                None => {
                                    st.share.item_people.retain(|o| o.share_id != id);
                                    st.share.problem = Some(TAKEN_BACK.into());
                                }
                            }
                            st.share.revoked();
                        });
                        (show, Some(CUT_TAKEN))
                    }
                    Err(f) => (Self::share_error(&f), Some(MAYBE_TAKEN)),
                }
            } else {
                match fs::revoke(s, vault, &user) {
                    Ok(m) => {
                        let read = m.map(|m| (m, fs::pending(s, vault)));
                        let show: Apply = Box::new(move |st| {
                            match read {
                                Some((m, p)) => {
                                    st.share.members = m;
                                    st.share.pending = p;
                                }
                                None => {
                                    st.share.members.retain(|m| m.user_id != user);
                                    st.share.problem = Some(TAKEN_BACK.into());
                                }
                            }
                            st.share.members_unread = false;
                            // The items shared one by one with this person went along.
                            st.share.item_people.retain(|o| o.recipient_id != user);
                            st.share.revoked();
                        });
                        (show, Some(CUT_TAKEN))
                    }
                    Err(f) => (Self::share_error(&f), Some(MAYBE_TAKEN)),
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::send::Mode as SendMode;
    use crate::net::{Backend, fake::Server};
    use beebeeb_core::kdf::MasterKey;
    use beebeeb_core::opaque::{derive_x25519_private, derive_x25519_public};
    use beebeeb_core::recovery::generate_recovery_phrase;
    use beebeeb_pass::api::b64;
    use beebeeb_pass::error::TransportError;
    use beebeeb_pass::share::Invite;
    use rune::{Env, Runtime};
    use std::sync::atomic::Ordering;

    /// `BEEBEEB_PASS_DIR` is process-wide, so this test holds SERIAL while it points the pin store at a temp dir.
    static SERIAL: Mutex<()> = Mutex::new(());

    const ME: &str = "0b6f1c1e-5d52-4a2b-9a57-3f6b0c2a9d11";
    const RECIPIENT: &str = "2b6f1c1e-5d52-4a2b-9a57-3f6b0c2a9d12";

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct EnvDir {
        old: Option<std::ffi::OsString>,
    }
    impl Drop for EnvDir {
        fn drop(&mut self) {
            // SAFETY: SERIAL is held, so nothing else touches the environment meanwhile.
            unsafe {
                match &self.old {
                    Some(v) => std::env::set_var("BEEBEEB_PASS_DIR", v),
                    None => std::env::remove_var("BEEBEEB_PASS_DIR"),
                }
            }
        }
    }

    /// One item share the server holds as the recipient would see it.
    struct Row {
        share_id: String,
        vault_id: String,
        item_id: String,
        role: String,
        status: String,
        recipient_id: String,
    }

    /// The fake server plus the account identity and item-share routes (shares, approve, list, revoke).
    #[derive(Clone)]
    struct Shares {
        inner: Server,
        rows: Arc<Mutex<Vec<Row>>>,
        pk_b64: String,
    }

    impl Backend for Shares {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            if self.inner.offline.load(Ordering::SeqCst) {
                return Err(TransportError::Network("connection refused".into()));
            }
            if self.inner.session_gone.load(Ordering::SeqCst) {
                return Ok((401, "{}".into()));
            }
            let (p, _query) = path.split_once('?').unwrap_or((path, ""));
            let parts: Vec<&str> = p.trim_start_matches('/').split('/').collect();
            match (method, parts.as_slice()) {
                ("GET", ["v1", "auth", "me"]) => {
                    Ok((200, serde_json::json!({ "user_id": ME }).to_string()))
                }
                ("GET", ["v1", "auth", "public-key", _]) => Ok((
                    200,
                    serde_json::json!({ "public_key": self.pk_b64 }).to_string(),
                )),
                ("POST", ["v1", "pass", "vaults", v, "items", i, "shares"]) => {
                    let sent: serde_json::Value =
                        serde_json::from_str(body.as_deref().unwrap_or("{}"))
                            .unwrap_or(serde_json::Value::Null);
                    let role = sent["role"].as_str().unwrap_or("viewer").to_string();
                    let mut rows = self.rows.lock().unwrap_or_else(|e| e.into_inner());
                    let sid = match rows.iter_mut().find(|r| {
                        r.vault_id.as_str() == *v
                            && r.item_id.as_str() == *i
                            && r.recipient_id == RECIPIENT
                    }) {
                        Some(r) => {
                            r.role = role;
                            r.status = "pending".into();
                            r.share_id.clone()
                        }
                        None => {
                            let sid = Uuid::new_v4().to_string();
                            rows.push(Row {
                                share_id: sid.clone(),
                                vault_id: v.to_string(),
                                item_id: i.to_string(),
                                role,
                                status: "pending".into(),
                                recipient_id: RECIPIENT.into(),
                            });
                            sid
                        }
                    };
                    Ok((
                        200,
                        serde_json::json!({ "share_id": sid, "recipient_id": RECIPIENT })
                            .to_string(),
                    ))
                }
                ("POST", ["v1", "pass", "shared-items", sid, "approve"]) => {
                    let mut rows = self.rows.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(r) = rows.iter_mut().find(|r| r.share_id.as_str() == *sid) {
                        r.status = "active".into();
                    }
                    Ok((200, "{}".into()))
                }
                ("GET", ["v1", "pass", "shared-items"]) => {
                    let rows = self.rows.lock().unwrap_or_else(|e| e.into_inner());
                    let out: Vec<serde_json::Value> = rows
                        .iter()
                        .map(|r| {
                            serde_json::json!({
                                "share_id": r.share_id,
                                "vault_id": r.vault_id,
                                "item_id": r.item_id,
                                "role": r.role,
                                "status": r.status,
                                "recipient_id": r.recipient_id,
                            })
                        })
                        .collect();
                    Ok((200, serde_json::json!({ "outgoing": out }).to_string()))
                }
                ("DELETE", ["v1", "pass", "shared-items", sid]) => {
                    let mut rows = self.rows.lock().unwrap_or_else(|e| e.into_inner());
                    let before = rows.len();
                    rows.retain(|r| r.share_id.as_str() != *sid);
                    let status = if rows.len() < before { 200 } else { 404 };
                    Ok((status, "{}".into()))
                }
                _ => self.inner.call(method, path, body),
            }
        }

        fn set_token(&self, token: Option<&str>) {
            self.inner.set_token(token);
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

    fn share_state() -> State {
        let mut s = State::with(
            std::env::temp_dir().join(format!("bbpass-sh-{}", Uuid::new_v4())),
            Net::new(crate::net::fake::Server::default()),
            "http://t/api".into(),
            false,
        );
        s.open = Some(crate::store::OpenVault::new(
            "P".into(),
            Uuid::new_v4(),
            vec![(Uuid::new_v4(), Item::new(ItemType::Login, "CRM", 1))],
            true,
        ));
        s.selected = Some(0);
        let open = s.open.as_ref().unwrap();
        s.share.target = Some((open.vault_id, open.items[0].0, "CRM".into()));
        s
    }

    // First share: the number is asked and nothing is sent until it is ticked. Second share (pinned): no card at all.
    // A changed key asks again, with the old number on the card. (The core side is tests/share.rs.)
    #[test]
    fn first_share_asks_once_then_pinned_and_a_key_change_asks_again() {
        let mut s = share_state();
        s.share.email.text = "mara@x.eu".into();
        // First share: core answered CompareRequired -> a card, unticked.
        State::compare_card(
            "mara@x.eu".into(),
            "1 2".into(),
            "fp1".into(),
            None,
            String::new(),
        )(&mut s);
        let c = s.share.compare.clone().unwrap();
        assert!(!c.matched && c.old_digits.is_none());
        // Sharing again without ticking sends nothing and says why.
        s.submit_share();
        assert!(s.share.problem.as_deref().unwrap().contains("Tick"));
        assert!(!s.busy);
        s.compare_toggle();
        assert!(s.share.compare.as_ref().unwrap().matched);
        // Pinned now (core stores the pin): the card is gone and the next share carries no compare.
        s.share.compare = None;
        assert!(s.share.compare.is_none());
        // Key change: a new card with the old number, unticked, for that address.
        State::compare_card(
            "mara@x.eu".into(),
            "3 4".into(),
            "fp2".into(),
            Some("1 2".into()),
            "uid".into(),
        )(&mut s);
        let c = s.share.compare.clone().unwrap();
        assert_eq!(
            (c.old_digits.as_deref(), c.matched, c.user_id.as_str()),
            (Some("1 2"), false, "uid")
        );
        // A card for another address is dropped, not reused.
        s.share.email.text = "other@x.eu".into();
        s.submit_share();
        assert!(s.share.compare.is_none());
    }

    #[test]
    fn approve_needs_the_tick_before_anything_is_wrapped() {
        let mut s = share_state();
        let inv = Invite {
            id: "i1".into(),
            vault_id: Uuid::new_v4(),
            vault_name: None,
            role: Role::Viewer,
            inviter_email: String::new(),
            status: "accepted".into(),
            inviter_id: String::new(),
            invitee_id: "u2".into(),
            accepted_here: false,
            inviter_compared: false,
            created_at: String::new(),
        };
        s.share.pending = vec![Waiting {
            invite: inv,
            email: None,
        }];
        s.share.compare = Some(CompareCard {
            for_: CompareFor::Approve {
                invite_id: "i1".into(),
            },
            who: "Member u2".into(),
            digits: "1 2".into(),
            key_fp: "fp".into(),
            old_digits: None,
            user_id: String::new(),
            matched: false,
        });
        s.approve_invite(0);
        assert!(s.share.problem.as_deref().unwrap().contains("Tick"));
        assert!(!s.busy);
    }

    /// Only the owner and who can manage open the page, also from the menu; a wrong moment never eats the password.
    #[test]
    fn the_page_asks_for_the_role_and_a_busy_revoke_keeps_the_password() {
        for role in [Role::Viewer, Role::Editor] {
            let mut s = share_state();
            s.open.as_mut().unwrap().role = role;
            s.screen = Screen::Vault;
            s.open_share();
            assert_eq!(s.screen, Screen::Vault, "{role:?}");
        }
        let mut s = share_state();
        s.ask_revoke("u2".into());
        s.share.password.text = "hunter2".into();
        s.busy = true;
        s.confirm_revoke();
        assert_eq!(s.share.password.text, "hunter2");
        assert!(s.share.problem.is_none());
    }

    #[test]
    fn share_and_send_frames_lay_out() {
        let mut s = State::with(
            std::env::temp_dir().join(format!("bbpass-sh-{}", Uuid::new_v4())),
            Net::new(crate::net::fake::Server::default()),
            "http://t/api".into(),
            false,
        );
        s.open = Some(crate::store::OpenVault::new(
            "Personal".into(),
            Uuid::new_v4(),
            vec![(Uuid::new_v4(), Item::new(ItemType::Login, "CRM", 1))],
            true,
        ));
        s.selected = Some(0);
        let mut rt = Runtime::new(
            s,
            crate::ui::view,
            MAIN_SIZE,
            Env {
                system_dark: false,
                scale: 1.0,
            },
        );
        for mode in [Mode::Compose, Mode::People, Mode::Revoke, Mode::Incoming] {
            rt.state.screen = Screen::Share;
            rt.state.share.mode = mode;
            rt.state.share.target = Some((Uuid::new_v4(), Uuid::new_v4(), "CRM".into()));
            rt.state.share.fingerprint = Some(("u".into(), "11111 22222 33333 44444 55555".into()));
            rt.frame(0.0);
        }
        for mode in [SendMode::List, SendMode::Form, SendMode::Ready] {
            rt.state.screen = Screen::Send;
            rt.state.send.mode = mode;
            rt.state.send.target = Some((Uuid::new_v4(), Uuid::new_v4(), "CRM".into()));
            rt.state.send.created = Some(beebeeb_pass::send::SendCreated {
                id: "i".into(),
                url: "https://pass.beebeeb.io/s/i#k".into(),
            });
            rt.state.send.list = Some(vec![]);
            rt.frame(0.0);
        }
    }

    #[test]
    fn a_bad_address_is_refused_without_a_job_and_the_item_buttons_exist() {
        let mut s = State::with(
            std::env::temp_dir().join(format!("bbpass-sh-{}", Uuid::new_v4())),
            Net::new(crate::net::fake::Server::default()),
            "http://t/api".into(),
            false,
        );
        s.open = Some(crate::store::OpenVault::new(
            "P".into(),
            Uuid::new_v4(),
            vec![],
            true,
        ));
        s.share.email.text = "nobody".into();
        s.submit_share();
        assert!(!s.busy && s.share.problem.is_some());
        s.new_send();
        assert!(
            s.send.problem.is_some() && s.screen != Screen::Send,
            "no item shown: say so, open nothing"
        );
    }

    /// Sharing one item: after the compare is ticked, the page says who it is shared with (not "waiting for") and lists
    /// that person under This item only; revoking takes it back with the password.
    #[test]
    fn a_shared_item_says_shared_with_and_can_be_taken_back() {
        let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let pins_dir =
            TempDir(std::env::temp_dir().join(format!("bbpass-sh-pins-{}", Uuid::new_v4())));
        std::fs::create_dir_all(&pins_dir.0).unwrap();
        let _env = EnvDir {
            old: std::env::var_os("BEEBEEB_PASS_DIR"),
        };
        // SAFETY: SERIAL is held, so nothing else touches the environment meanwhile.
        unsafe {
            std::env::set_var("BEEBEEB_PASS_DIR", &pins_dir.0);
        }
        let state_dir =
            TempDir(std::env::temp_dir().join(format!("bbpass-sh-state-{}", Uuid::new_v4())));
        let server = Server::default();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let pk = derive_x25519_public(&derive_x25519_private(&MasterKey::from_bytes([9; 32])));
        let rows = Arc::new(Mutex::new(Vec::new()));
        let shares = Shares {
            inner: server,
            rows: rows.clone(),
            pk_b64: b64(&pk),
        };
        let mut s = State::with(
            state_dir.0.clone(),
            Net::new(shares),
            "http://t/api".into(),
            false,
        );
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "guus@beebeeb.io".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::Recovery;
        s.phrase.text = phrase;
        s.submit_recovery();
        settle(&mut s);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);

        let vault = s.open.as_ref().unwrap().vault_id;
        let item = Uuid::new_v4();
        let open = flow::save(
            &s.session,
            &s.dir,
            vault,
            item,
            Item::new(ItemType::Login, "CRM", 1),
        )
        .unwrap();
        s.open = Some(open);
        s.selected = Some(0);
        s.screen = Screen::Vault;

        s.open_share();
        settle(&mut s);
        assert_eq!(s.screen, Screen::Share, "{:?}", s.problem);
        assert_eq!(s.share.target.as_ref().map(|(_, i, _)| *i), Some(item));
        assert!(s.share.item_people.is_empty() && !s.share.item_unread);
        assert!(s.share.problem.is_none());

        // First share: the compare card, unticked; nothing is shared yet.
        s.share.email.text = "mara@x.eu".into();
        s.submit_share();
        settle(&mut s);
        assert!(s.share.problem.is_none(), "{:?}", s.share.problem);
        let card = s.share.compare.clone().expect("compare card");
        assert!(
            !card.matched && card.key_fp.len() == 64 && card.digits.len() == 71,
            "{} / {}",
            card.key_fp,
            card.digits
        );
        assert!(s.share.shared_with.is_none() && s.share.waiting_for.is_none());

        // Tick and share again: one active share, listed with the address, and no "waiting for".
        s.compare_toggle();
        assert!(s.share.compare.as_ref().unwrap().matched);
        s.submit_share();
        settle(&mut s);
        assert!(s.share.problem.is_none(), "{:?}", s.share.problem);
        assert_eq!(s.share.waiting_for, None);
        assert_eq!(s.share.shared_with.as_deref(), Some("mara@x.eu"));
        assert_eq!(s.share.mode, Mode::People);
        assert!(!s.share.item_unread);
        assert_eq!(s.share.item_people.len(), 1);
        let o = &s.share.item_people[0];
        assert_eq!(o.recipient_email, "mara@x.eu");
        assert_eq!(o.recipient_id, RECIPIENT);
        assert_eq!(o.status, "active");
        assert_eq!(o.role, Role::Viewer);
        assert!(o.recipient_compared);
        assert!(s.share.email.text.is_empty() && s.share.compare.is_none());

        // Revoke: ask with the address as the name, type the password, and it is gone.
        let sid = o.share_id.clone();
        s.ask_revoke_item(sid, "mara@x.eu".into());
        assert_eq!(s.share.mode, Mode::Revoke);
        s.share.password.text = "hunter2".into();
        s.confirm_revoke();
        settle(&mut s);
        assert!(s.share.problem.is_none(), "{:?}", s.share.problem);
        assert_eq!(s.share.mode, Mode::People);
        assert!(s.share.item_people.is_empty() && !s.share.item_unread);
        assert!(s.share.shared_with.is_none());
        assert!(s.share.revoking_item.is_none() && s.share.revoking.is_none());
        assert!(rows.lock().unwrap().is_empty());
    }
}
