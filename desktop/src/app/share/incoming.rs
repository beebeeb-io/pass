//! Shared with me in the window state: reading the page, accepting, opening a vault or one item, and leaving.

use beebeeb_pass::share::Invite;
use beebeeb_pass::totp::Totp;

use super::*;
use crate::flow::share::{LeaveFail, SharedEntry};

/// What the open question, or the job behind it, leaves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Leave {
    Vault {
        id: Uuid,
        name: String,
    },
    /// An accepted invite (its id). The server gives an invite no name.
    Invite(String),
    /// An invite that was not accepted (its id).
    Decline(String),
}

impl Leave {
    fn done(&self) -> String {
        match self {
            Leave::Vault { name, .. } => format!("You left {name}."),
            Leave::Invite(_) => "You left the vault.".into(),
            Leave::Decline(_) => "Invite declined.".into(),
        }
    }

    fn failed(&self, why: LeaveFail) -> String {
        match (why, self) {
            (LeaveFail::Lost, Leave::Decline(_)) => "The connection was lost. We don't know yet whether the invite was declined. Open this page again to see.".into(),
            (LeaveFail::Lost, _) => "The connection was lost. We don't know yet whether you left. Open this page again to see.".into(),
            (LeaveFail::Travelling, _) => Fail::TravelMode.words().into(),
            (LeaveFail::NeedsPlan, Leave::Vault { name, .. }) => {
                format!("Couldn't leave {name}. {}", Fail::NoPlan.words())
            }
            (LeaveFail::NeedsPlan, Leave::Invite(_)) => {
                format!("Couldn't leave the vault. {}", Fail::NoPlan.words())
            }
            (LeaveFail::NeedsPlan, Leave::Decline(_)) => {
                format!("Couldn't decline the invite. {}", Fail::NoPlan.words())
            }
            (LeaveFail::Refused, Leave::Vault { name, .. }) => {
                format!("Couldn't leave {name}. You still have access.")
            }
            (LeaveFail::Refused, Leave::Invite(_)) => {
                "Couldn't leave the vault. The invite is still here. Try again.".into()
            }
            (LeaveFail::Refused, Leave::Decline(_)) => {
                "Couldn't decline the invite. It is still here. Try again.".into()
            }
        }
    }
}

/// Shared with me, beside what the page lists (`ShareState::incoming`).
#[derive(Default)]
pub struct Page {
    /// Goes up when the page opens or closes: what a job says is for the page that started it.
    visit: u32,
    /// Goes up when a job changes or reads the page: a quiet reading that began before it is dropped.
    turn: u32,
    /// The question that is open.
    pub asking: Option<Leave>,
    /// What is being left now. It goes on when the page closes.
    pub leaving: Option<Leave>,
    /// How the last action went.
    pub said: Option<String>,
    /// The shared item that is open to look at (share id).
    shown: Option<String>,
    /// The clock of its one-time code runs.
    clock: bool,
    /// A quiet reading of the page is on its way.
    quiet: bool,
    /// The 60-second check of the page runs.
    watch: bool,
}

/// The page as it was read, with what the window shows of the open vault after it.
type Read = (Result<Incoming, ShareFail>, Option<list::LivePulled>);

fn landing(s: &Shared, open_id: Uuid, mut read: Result<Incoming, ShareFail>, left: bool) -> Read {
    let first = read.as_mut().ok().and_then(|i| i.loaded.take());
    let now = (left || first.is_some()).then(|| list::shown_now(s, open_id, first));
    (read, now)
}

impl State {
    pub fn open_incoming(&mut self) {
        self.touch();
        self.leave_page();
        self.share.incoming = None;
        self.share.compare = None;
        self.share.problem = None;
        self.share.mode = Mode::Incoming;
        self.screen = Screen::Share;
        self.read_incoming();
    }

    fn read_incoming(&mut self) {
        self.watch_incoming();
        self.incoming_job(fs::incoming);
    }

    /// Nothing of the page stays that belongs to one visit.
    pub(super) fn leave_page(&mut self) {
        let page = &mut self.share.page;
        page.visit = page.visit.wrapping_add(1);
        page.asking = None;
        page.said = None;
        page.quiet = false;
        page.watch = false;
        if page.shown.take().is_some() {
            self.revealed.clear();
        }
    }

    /// A live message came: read the open page again, quietly.
    pub(in crate::app) fn incoming_changed(&mut self) {
        if self.screen != Screen::Share || self.share.mode != Mode::Incoming {
            return;
        }
        if self.share.incoming.is_none() && self.share.page.shown.is_none() {
            return;
        }
        self.watch_incoming();
        self.quiet_incoming();
    }

    /// Every 60 seconds while the page is open, read its list again, quietly.
    fn watch_incoming(&mut self) {
        if cfg!(test) || self.share.page.watch {
            return;
        }
        if self.screen != Screen::Share || self.share.mode != Mode::Incoming {
            return;
        }
        let visit = self.share.page.visit;
        self.share.page.watch = true;
        let started = self.start_worker(move || {
            std::thread::sleep(Duration::from_secs(60));
            Done::Quiet(Box::new(move |s: &mut State| {
                if s.screen != Screen::Share
                    || s.share.mode != Mode::Incoming
                    || s.share.page.visit != visit
                {
                    return;
                }
                s.share.page.watch = false;
                s.watch_incoming();
                s.quiet_incoming();
            }))
        });
        if !started {
            self.share.page.watch = false;
        }
    }

    /// Read the open page again without saying anything of the reading itself.
    fn quiet_incoming(&mut self) {
        if cfg!(test) || self.busy || self.is_local() || self.share.page.quiet {
            return;
        }
        if self.screen != Screen::Share || self.share.mode != Mode::Incoming {
            return;
        }
        let Some(open_id) = self.open.as_ref().map(|o| o.vault_id) else {
            return;
        };
        let visit = self.share.page.visit;
        let turn = self.share.page.turn;
        let generation = self.live_gen;
        let dir = self.dir.clone();
        let session = self.session.clone();
        self.share.page.quiet = true;
        let started = self.start_worker(move || {
            let (read, now) = landing(&session, open_id, fs::incoming(&session, &dir), false);
            Done::Quiet(Box::new(move |s: &mut State| {
                if s.share.page.visit != visit {
                    return;
                }
                s.share.page.quiet = false;
                if s.screen != Screen::Share
                    || s.share.mode != Mode::Incoming
                    || s.locked_since(generation)
                {
                    return;
                }
                // A job read or changed the page meanwhile: that is newer.
                if s.share.page.turn != turn {
                    return;
                }
                s.vaults_landed(open_id, now);
                if !s.busy {
                    s.quiet_landed(read);
                }
            }))
        });
        if !started {
            self.share.page.quiet = false;
        }
    }

    /// A quiet reading landed: the list is replaced. An item that is no longer in it closes and says so. A reading that
    /// failed closes nothing.
    fn quiet_landed(&mut self, read: Result<Incoming, ShareFail>) {
        let Ok(mut i) = read else { return };
        if let Some(id) = self.share.page.shown.clone() {
            // The shared items could not be read: what is open stays.
            if i.items_unread {
                return;
            }
            let mut old = self.share.incoming.take().and_then(|mut o| {
                let at = o.items.iter().position(|e| e.share.share_id == id)?;
                Some(o.items.swap_remove(at))
            });
            match i.items.iter_mut().find(|e| e.share.share_id == id) {
                // The sender has another key now: the row says so, the item closes.
                Some(now) if now.key_changed.is_some() => {
                    self.share.page.shown = None;
                    self.revealed.clear();
                }
                Some(now) => {
                    // This one request failed: what was read before stays open.
                    if now.item.is_none() {
                        now.item = old.as_mut().and_then(|e| e.item.take());
                    }
                }
                None => {
                    let name = old
                        .as_ref()
                        .and_then(|e| e.item.as_ref())
                        .map(|it| it.title.clone())
                        .unwrap_or_else(|| "This item".to_string());
                    self.share.page.shown = None;
                    self.revealed.clear();
                    self.share.page.said = Some(format!("{name} is no longer shared with you."));
                }
            }
        }
        self.share.incoming = Some(i);
    }

    /// Run `work`, which ends with reading the page, and show that.
    pub(super) fn incoming_job(
        &mut self,
        work: impl FnOnce(&Shared, &std::path::Path) -> Result<Incoming, ShareFail> + Send + 'static,
    ) {
        let Some(open_id) = self.open.as_ref().map(|o| o.vault_id) else {
            return;
        };
        let dir = self.dir.clone();
        self.share.page.turn = self.share.page.turn.wrapping_add(1);
        self.share_job(move |s| {
            let read = work(s, &dir);
            let (read, now) = landing(s, open_id, read, false);
            Box::new(move |st| {
                st.vaults_landed(open_id, now);
                match read {
                    Ok(i) => {
                        st.share.incoming = Some(i);
                        st.share.compare = None;
                    }
                    Err(f) => st.share.problem = Some(f.words().to_string()),
                }
            })
        });
    }

    fn vaults_landed(&mut self, open_id: Uuid, now: Option<list::LivePulled>) {
        if let Some(now) = now {
            self.live_landed(open_id, now);
        }
    }

    /// Accept (or finish) the invite at `index` of the list.
    pub fn accept_invite(&mut self, index: usize) {
        self.touch();
        let Some(invite) = self
            .share
            .incoming
            .as_ref()
            .and_then(|i| i.invites.get(index))
            .cloned()
        else {
            return;
        };
        let Some(open_id) = self.open.as_ref().map(|o| o.vault_id) else {
            return;
        };
        let dir = self.dir.clone();
        self.share.page.turn = self.share.page.turn.wrapping_add(1);
        self.share_job(move |s| match fs::accept(s, &invite) {
            Ok(()) => {
                let (read, now) = landing(s, open_id, fs::incoming(s, &dir), true);
                Box::new(move |st| {
                    st.vaults_landed(open_id, now);
                    st.accepted(&invite, read);
                })
            }
            // Compare the new number here; after that Accept goes on.
            Err(ShareFail::PeerChanged {
                user_id,
                old_digits,
                new,
            }) => Box::new(move |st| {
                let who = fs::known(&invite.inviter_email).unwrap_or("this person");
                st.share.compare = Some(CompareCard {
                    for_: CompareFor::Receive { user_id },
                    who: who.to_string(),
                    digits: new.digits,
                    key_fp: new.key_fp,
                    old_digits: Some(old_digits),
                    user_id: String::new(),
                    matched: false,
                });
            }),
            Err(f) => Self::share_error(&f),
        });
    }

    /// It went through, also when the lists could not be read after it.
    fn accepted(&mut self, invite: &Invite, read: Result<Incoming, ShareFail>) {
        self.share.compare = None;
        match read {
            Ok(i) => self.share.incoming = Some(i),
            Err(f) => {
                let finished = invite.status == "ready";
                if let Some(i) = &mut self.share.incoming {
                    if finished {
                        i.invites.retain(|v| v.id != invite.id);
                    } else if let Some(v) = i.invites.iter_mut().find(|v| v.id == invite.id) {
                        v.status = "accepted".into();
                        v.accepted_here = true;
                    }
                }
                self.share.page.said = Some(
                    if finished {
                        "You joined the vault. Open this page again to see it."
                    } else {
                        "You accepted the invite. The owner approves it next."
                    }
                    .into(),
                );
                self.share.problem = Some(f.words().to_string());
            }
        }
    }

    /// A press on a vault of the list: like its row in the sidebar.
    pub fn open_shared_vault(&mut self, id: Uuid) {
        if self.busy {
            return;
        }
        self.close_share();
        self.switch_vault(id);
    }

    // -- one item -------------------------------------------------------------------------------------------

    /// A press on an item of the list. One that could not be opened stays closed.
    pub fn show_shared(&mut self, share_id: String) {
        self.touch();
        self.revealed.clear();
        self.share.problem = None;
        self.share.page.said = None;
        self.share.page.shown = Some(share_id);
        if self.shared_item().is_none() {
            self.share.page.shown = None;
        }
        self.shared_clock();
        self.watch_incoming();
    }

    /// Back to the list.
    pub fn hide_shared(&mut self) {
        self.touch();
        self.revealed.clear();
        self.share.page.shown = None;
    }

    /// The shared item that is open to look at, with who shared it.
    pub fn shared_item(&self) -> Option<(&SharedEntry, &Item)> {
        let id = self.share.page.shown.as_ref()?;
        let items = &self.share.incoming.as_ref()?.items;
        let e = items.iter().find(|e| e.share.share_id == *id)?;
        Some((e, e.item.as_ref()?))
    }

    /// Its one-time code now, and the seconds that are left. `Err`: it has one, but the secret can't be read.
    pub fn shared_code(&self) -> Option<Result<(String, u64), ()>> {
        let secret = self.shared_item()?.1.first_code()?;
        Some(match Totp::parse(secret) {
            Ok(t) => Ok((t.code_at(self.unix), t.remaining(self.unix))),
            Err(_) => Err(()),
        })
    }

    /// The window's own clock follows only an item of the open vault: this one draws the code of a shared item again every
    /// second, for as long as that item is on screen.
    fn shared_clock(&mut self) {
        let on_screen = self.screen == Screen::Share
            && self.share.mode == Mode::Incoming
            && self.shared_code().is_some();
        if !on_screen || self.share.page.clock || cfg!(test) {
            return;
        }
        self.share.page.clock = self.start_worker(|| {
            std::thread::sleep(Duration::from_secs(1));
            Done::Quiet(Box::new(|s: &mut State| {
                s.share.page.clock = false;
                s.shared_clock();
            }))
        });
    }

    // -- leaving --------------------------------------------------------------------------------------------

    /// Leave only asks. Nothing starts while another job runs.
    pub fn leave_ask(&mut self, what: Leave) {
        self.touch();
        if self.busy {
            return;
        }
        self.share.problem = None;
        self.share.page.said = None;
        self.share.page.asking = Some(what);
    }

    pub fn leave_cancel(&mut self) {
        self.touch();
        self.share.page.asking = None;
    }

    /// The yes to the open question. It stays while another job runs: a yes never gets lost.
    pub fn leave_yes(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        let (Some(what), Some(open_id)) = (
            self.share.page.asking.take(),
            self.open.as_ref().map(|o| o.vault_id),
        ) else {
            return;
        };
        let visit = self.share.page.visit;
        let dir = self.dir.clone();
        self.share.page.leaving = Some(what.clone());
        self.share.page.turn = self.share.page.turn.wrapping_add(1);
        self.share_job(move |s| {
            let left = match &what {
                Leave::Vault { id, .. } => fs::leave_vault(s, &dir, *id),
                Leave::Invite(id) | Leave::Decline(id) => fs::leave_invite(s, id),
            };
            let read = left.map(|()| landing(s, open_id, fs::incoming(s, &dir), true));
            Box::new(move |st| {
                st.share.page.leaving = None;
                let here = st.share.page.visit == visit;
                match read {
                    Ok((read, now)) => {
                        st.vaults_landed(open_id, now);
                        st.left(&what, read, here);
                    }
                    Err(why) if here => st.share.problem = Some(what.failed(why)),
                    Err(_) => st.read_if_waiting(),
                }
            })
        });
        // No worker could start: no answer comes.
        if !self.busy {
            self.share.page.leaving = None;
        }
    }

    /// You left, whatever the lists say that were read after it.
    fn left(&mut self, what: &Leave, read: Result<Incoming, ShareFail>, here: bool) {
        // The vault of the invite, as the page knew it before it is read again.
        let vault = match what {
            Leave::Invite(id) | Leave::Decline(id) => self
                .share
                .incoming
                .as_ref()
                .and_then(|i| i.invites.iter().find(|v| v.id == *id))
                .map(|v| v.vault_id),
            Leave::Vault { .. } => None,
        };
        if let Ok(i) = read {
            self.share.incoming = Some(i);
        }
        // Finished on another device meanwhile: the invite is gone, but this person is in the vault.
        let joined = vault.is_some_and(|id| {
            self.share
                .incoming
                .as_ref()
                .is_some_and(|i| i.vaults.iter().any(|v| v.id == id))
        });
        if let Some(i) = &mut self.share.incoming {
            match what {
                Leave::Vault { id, .. } => i.vaults.retain(|v| v.id != *id),
                Leave::Invite(id) | Leave::Decline(id) => i.invites.retain(|v| v.id != *id),
            }
        }
        if here {
            self.share.page.said = Some(if joined {
                "You are in this vault already: the invite was finished on another device. To leave it, press Leave at the vault below.".to_string()
            } else {
                what.done()
            });
        } else {
            self.read_if_waiting();
        }
    }

    /// The page was opened while another job ran, and still waits for its lists.
    pub(in crate::app) fn read_if_waiting(&mut self) {
        let waits = self.screen == Screen::Share
            && self.share.mode == Mode::Incoming
            && self.share.problem.is_none()
            && self.share.incoming.is_none();
        if waits {
            self.read_incoming();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_leaving_says_never_promises_more_than_is_known() {
        let vault = Leave::Vault {
            id: Uuid::nil(),
            name: "Studio team".into(),
        };
        let invite = Leave::Invite("i".into());
        assert_eq!(vault.done(), "You left Studio team.");
        assert_eq!(
            vault.failed(LeaveFail::Refused),
            "Couldn't leave Studio team. You still have access."
        );
        assert!(!invite.failed(LeaveFail::Refused).contains("access"));
        assert_eq!(
            vault.failed(LeaveFail::Lost),
            invite.failed(LeaveFail::Lost)
        );
    }

    #[test]
    fn declining_never_says_that_you_left() {
        let decline = Leave::Decline("i".into());
        assert_eq!(decline.done(), "Invite declined.");
        for why in [LeaveFail::Lost, LeaveFail::NeedsPlan, LeaveFail::Refused] {
            let words = decline.failed(why);
            assert!(
                !words.contains("leave") && !words.contains("left"),
                "{words}"
            );
        }
    }
}
