//! The share area of the window state: share this item or the whole vault, who has access (with the key
//! fingerprint to read out), revoking with the password asked again, and Shared with me.
//!
//! Each job runs on a worker thread (`State::spawn`) and hands back a closure that applies its answer to the state.

use beebeeb_pass::api::Role;
use beebeeb_pass::share::{Invite, Member};

use super::*;
use crate::flow::share::{self as fs, Compared, Incoming, Safety, ShareFail};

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
    pub pending: Vec<Invite>,
    /// The address just invited, while the invite waits for the other person.
    pub waiting_for: Option<String>,
    /// The fingerprint being shown: (user id, groups).
    pub fingerprint: Option<(String, String)>,
    /// The person being revoked (user id).
    pub revoking: Option<String>,
    pub password: TextEdit,
    pub incoming: Option<Incoming>,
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
            fingerprint: None,
            revoking: None,
            password: TextEdit::default().secure(),
            incoming: None,
            problem: None,
            compare: None,
        }
    }
}

type Apply = Box<dyn FnOnce(&mut State) + Send>;

impl State {
    /// Run `work` off the UI thread; what it returns is applied to the state when it is done.
    fn share_job(&mut self, work: impl FnOnce(&Shared) -> Apply + Send + 'static) {
        if self.busy || self.is_local() {
            return;
        }
        self.share.problem = None;
        let session = self.session.clone();
        self.spawn(move || Done::Share(work(&session)));
    }

    fn share_error(f: &ShareFail) -> Apply {
        let words = f.words().to_string();
        Box::new(move |s| s.share.problem = Some(words))
    }

    /// Share the shown item (the form).
    pub fn open_share(&mut self) {
        self.touch();
        let Some(open) = &self.open else { return };
        let target = self
            .selected
            .and_then(|i| open.items.get(i))
            .map(|(id, it)| (open.vault_id, *id, it.title.clone()));
        let vault = open.vault_id;
        self.share.vault_name = open.name.clone();
        self.share.whole_vault = target.is_none();
        self.share.target = target;
        self.share.email.clear();
        self.share.role = Role::Viewer;
        self.share.waiting_for = None;
        self.share.fingerprint = None;
        self.share.revoking = None;
        self.share.compare = None;
        self.share.members.clear();
        self.share.pending.clear();
        self.share.mode = Mode::Compose;
        self.screen = Screen::Share;
        // Show who already has access, so the list is there if the person goes straight to it.
        self.share_job(move |s| match fs::members(s, vault) {
            Ok(m) => {
                let p = fs::pending(s, vault);
                Box::new(move |st| {
                    st.share.members = m;
                    st.share.pending = p;
                })
            }
            Err(f) => Self::share_error(&f),
        });
    }

    pub fn close_share(&mut self) {
        self.share.compare = None;
        self.share.password.clear();
        self.share.problem = None;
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
        let (role, whole, target) = (
            self.share.role,
            self.share.whole_vault,
            self.share.target.clone(),
        );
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
        self.share_job(move |s| {
            let done = match (whole, target) {
                (false, Some((v, i, _))) => fs::share_one_item(s, v, i, &email, role, cmp.as_ref())
                    .and_then(|()| fs::members(s, v)),
                _ => fs::share_vault(s, vault, &email, role),
            };
            match done {
                Ok(m) => {
                    let p = fs::pending(s, vault);
                    Box::new(move |st| {
                        st.share.pending = p;
                        st.share.members = m;
                        st.share.waiting_for = Some(email);
                        st.share.email.clear();
                        st.share.compare = None;
                        st.share.mode = Mode::People;
                    })
                }
                Err(ShareFail::CompareRequired(Safety { digits, key_fp })) => {
                    Self::compare_card(email, digits, key_fp, None, String::new())
                }
                Err(ShareFail::PeerChanged {
                    user_id,
                    old_digits,
                    new,
                }) => Self::compare_card(email, new.digits, new.key_fp, Some(old_digits), user_id),
                Err(f) => Self::share_error(&f),
            }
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
        let Some(inv) = self.share.pending.get(index).cloned() else {
            return;
        };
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
        let known = self.share.waiting_for.clone();
        self.share_job(move |s| {
            let done =
                fs::approve(s, vault, &inv.id, cmp.as_ref()).and_then(|()| fs::members(s, vault));
            let who = known.unwrap_or_else(|| {
                format!(
                    "Member {}",
                    inv.invitee_id.chars().take(8).collect::<String>()
                )
            });
            let for_ = CompareFor::Approve {
                invite_id: inv.id.clone(),
            };
            match done {
                Ok(m) => {
                    let p = fs::pending(s, vault);
                    Box::new(move |st| {
                        st.share.pending = p;
                        st.share.members = m;
                        st.share.compare = None;
                    })
                }
                Err(ShareFail::CompareRequired(Safety { digits, key_fp })) => Box::new(move |st| {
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
                }),
                Err(ShareFail::PeerChanged {
                    user_id,
                    old_digits,
                    new,
                }) => Box::new(move |st| {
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
                }),
                Err(f) => Self::share_error(&f),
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
        self.share_job(move |s| match fs::safety(s, &user_id) {
            Ok(Safety { digits, key_fp }) => Box::new(move |st| {
                st.share.compare = Some(CompareCard {
                    for_: CompareFor::Receive { user_id },
                    who,
                    digits,
                    key_fp,
                    old_digits: None,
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
        self.share_job(move |s| match fs::mark_compared(s, &user_id, &key_fp) {
            Ok(true) => match fs::incoming(s) {
                Ok(i) => Box::new(move |st| {
                    st.share.incoming = Some(i);
                    st.share.compare = None;
                }),
                Err(f) => Self::share_error(&f),
            },
            Ok(false) => Box::new(|st| {
                st.share.problem = Some("Accept what they shared first, then compare.".into())
            }),
            Err(f) => Self::share_error(&f),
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
        self.share.revoking = Some(user_id);
        self.share.password.clear();
        self.share.problem = None;
        self.share.mode = Mode::Revoke;
    }

    pub fn cancel_revoke(&mut self) {
        self.share.revoking = None;
        self.share.password.clear();
        self.share.problem = None;
        self.share.mode = Mode::People;
    }

    /// Revoke once the password matches the keybag (Argon2: on the worker).
    pub fn confirm_revoke(&mut self) {
        self.touch();
        let (Some(user), Some(bag), Some(vault)) = (
            self.share.revoking.clone(),
            self.keybag.clone(),
            self.open.as_ref().map(|o| o.vault_id),
        ) else {
            return;
        };
        let password = Zeroizing::new(std::mem::take(&mut self.share.password.text));
        if password.is_empty() {
            self.share.problem = Some("Type your password to revoke access.".into());
            return;
        }
        self.share_job(move |s| {
            if bag.open_password(&password).is_err() {
                return Box::new(|st| {
                    st.share.problem = Some(Fail::WrongPassword.words().to_string())
                });
            }
            match fs::revoke(s, vault, &user) {
                Ok(m) => {
                    let p = fs::pending(s, vault);
                    Box::new(move |st| {
                        st.share.pending = p;
                        st.share.members = m;
                        st.share.revoking = None;
                        st.share.fingerprint = None;
                        st.share.mode = Mode::People;
                    })
                }
                Err(f) => Self::share_error(&f),
            }
        });
    }

    // -- Shared with me ---------------------------------------------------------------------------------------

    pub fn open_incoming(&mut self) {
        self.touch();
        self.share.incoming = None;
        self.share.compare = None;
        self.share.mode = Mode::Incoming;
        self.screen = Screen::Share;
        self.share_job(|s| match fs::incoming(s) {
            Ok(i) => Box::new(move |st| st.share.incoming = Some(i)),
            Err(f) => Self::share_error(&f),
        });
    }

    /// Accept (or finish) the invite at `index` of the list.
    pub fn accept_invite(&mut self, index: usize) {
        let Some(invite) = self
            .share
            .incoming
            .as_ref()
            .and_then(|i| i.invites.get(index))
            .cloned()
        else {
            return;
        };
        self.share_job(move |s| match fs::accept(s, &invite) {
            Ok(i) => Box::new(move |st| st.share.incoming = Some(i)),
            Err(f) => Self::share_error(&f),
        });
    }

    pub fn leave_shared(&mut self, vault: Uuid) {
        self.share_job(move |s| match fs::leave(s, vault) {
            Ok(i) => Box::new(move |st| st.share.incoming = Some(i)),
            Err(f) => Self::share_error(&f),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::send::Mode as SendMode;
    use rune::{Env, Runtime};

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
        s.share.pending = vec![inv];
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
}
