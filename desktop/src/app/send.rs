//! The send area of the window state: the Send links list, the new-link form, and the link once it is made.
//! The key stays in the link's `#` part; the sealing is `beebeeb_pass::send`.

use beebeeb_pass::send::{SendCreated, SendInfo};

use super::*;
use crate::flow::send as fsend;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Active and finished links (PM-23c).
    List,
    /// The form (PM-23).
    Form,
    /// The link, ready to copy (PM-23b).
    Ready,
}

pub struct SendState {
    pub mode: Mode,
    /// `None` until the first answer.
    pub list: Option<Vec<SendInfo>>,
    /// Indexes into `flow::send::EXPIRES` and `VIEWS`.
    pub expires: usize,
    pub views: usize,
    pub ask_password: bool,
    pub password: TextEdit,
    /// What the form sends: (vault, item, title).
    pub target: Option<(Uuid, Uuid, String)>,
    pub created: Option<SendCreated>,
    /// The words for "Link created", fixed when the link is made.
    pub created_words: String,
    pub problem: Option<String>,
}

impl SendState {
    pub fn new() -> Self {
        SendState {
            mode: Mode::List,
            list: None,
            expires: 1,
            views: 0,
            ask_password: false,
            password: TextEdit::default().secure(),
            target: None,
            created: None,
            created_words: String::new(),
            problem: None,
        }
    }
}

type Apply = Box<dyn FnOnce(&mut State) + Send>;

/// A link was made, but the page that shows it is gone.
const CUT_SEND: &str = "A Send link was made when Pass locked. You can remove it under Send links.";
/// The answer of making a link was lost: it may be there.
const MAYBE_SEND: &str = "A Send link may have been made when Pass locked. Look under Send links.";
const CUT_REVOKED: &str = "The Send link was revoked before Pass locked.";
const MAYBE_REVOKED: &str =
    "The Send link may not be revoked: Pass locked first. Look under Send links.";

impl State {
    fn send_job(&mut self, work: impl FnOnce(&Shared) -> Apply + Send + 'static) {
        self.send_job_cut(move |s| (work(s), None));
    }

    /// `send_job` with what to say when Pass locked meanwhile: nothing else of the answer stays then.
    fn send_job_cut(
        &mut self,
        work: impl FnOnce(&Shared) -> (Apply, Option<&'static str>) + Send + 'static,
    ) {
        if self.busy || self.is_local() {
            return;
        }
        self.send.problem = None;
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

    fn send_error(f: Fail) -> Apply {
        let words = f.words().to_string();
        Box::new(move |s| s.send.problem = Some(words))
    }

    /// Open the Send links list.
    pub fn open_send(&mut self) {
        self.touch();
        self.send.mode = Mode::List;
        self.send.created = None;
        self.screen = Screen::Send;
        self.send_job(|s| match fsend::list(s) {
            Ok(l) => Box::new(move |st| st.send.list = Some(l)),
            Err(f) => Self::send_error(f),
        });
    }

    pub fn close_send(&mut self) {
        self.send.password.clear();
        self.send.created = None;
        self.send.problem = None;
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }

    /// New Send link for the shown item; with nothing shown, say so.
    pub fn new_send(&mut self) {
        if self.not_while_ended() {
            return;
        }
        self.touch();
        if self.entry_shown() {
            self.send.problem =
                Some("The Beebeeb Pass entry can't be sent. Pick another item.".into());
            return;
        }
        if self.shown_in_trash() {
            self.send.problem = Some("This item is in Trash. Pick another item.".into());
            return;
        }
        let Some(open) = &self.open else { return };
        let Some((id, item)) = self.selected.and_then(|i| open.items.get(i)) else {
            self.send.problem = Some("Pick an item in your vault first, then choose Send.".into());
            return;
        };
        self.send.target = Some((open.vault_id, *id, item.title.clone()));
        self.send.password.clear();
        self.send.ask_password = false;
        self.send.problem = None;
        self.send.mode = Mode::Form;
        self.screen = Screen::Send;
    }

    pub fn send_cancel_form(&mut self) {
        self.send.password.clear();
        self.send.problem = None;
        self.send.mode = Mode::List;
        // The list was never read, or is stale since a link was made: ask for it.
        if self.send.list.is_none() {
            self.open_send();
        }
    }

    pub fn send_expires(&mut self, i: usize) {
        if i < fsend::EXPIRES.len() {
            self.send.expires = i;
        }
    }

    pub fn send_views(&mut self, i: usize) {
        if i < fsend::VIEWS.len() {
            self.send.views = i;
        }
    }

    pub fn send_toggle_password(&mut self) {
        self.send.ask_password = !self.send.ask_password;
        if !self.send.ask_password {
            self.send.password.clear();
        }
    }

    pub fn create_send(&mut self) {
        self.touch();
        let Some((vault, item, _)) = self.send.target.clone() else {
            return;
        };
        let password = Zeroizing::new(self.send.password.text.clone());
        if self.send.ask_password && password.is_empty() {
            self.send.problem = Some("Type the password the recipient will need.".into());
            return;
        }
        let ask = self.send.ask_password;
        let (expires, views) = (self.send.expires, self.send.views);
        self.send_job_cut(move |s| {
            match fsend::create(
                s,
                vault,
                item,
                expires,
                views,
                ask.then_some(password.as_str()),
            ) {
                Ok(made) => {
                    let show: Apply = Box::new(move |st| {
                        st.send.created_words = fsend::created_words(expires, views);
                        st.send.created = Some(made);
                        st.send.password.clear();
                        st.send.mode = Mode::Ready;
                        // The list behind it is stale now.
                        st.send.list = None;
                    });
                    (show, Some(CUT_SEND))
                }
                Err(f) => {
                    let cut = matches!(f, Fail::NotSaved | Fail::NoNetwork).then_some(MAYBE_SEND);
                    (Self::send_error(f), cut)
                }
            }
        });
    }

    /// Leave the "link ready" frame for the list, asking for the fresh list.
    pub fn send_done(&mut self) {
        self.send.created = None;
        self.send.mode = Mode::List;
        self.send_job(|s| match fsend::list(s) {
            Ok(l) => Box::new(move |st| st.send.list = Some(l)),
            Err(f) => Self::send_error(f),
        });
    }

    pub fn revoke_send(&mut self, id: String) {
        self.send_job_cut(move |s| match fsend::revoke(s, &id) {
            Ok(fresh) => (
                Box::new(move |st| match (fresh, &mut st.send.list) {
                    (Some(l), _) => st.send.list = Some(l),
                    (None, Some(shown)) => shown.retain(|x| x.id != id),
                    (None, None) => {}
                }),
                Some(CUT_REVOKED),
            ),
            Err(f) => (Self::send_error(f), Some(MAYBE_REVOKED)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lock screen shows these words to whoever stands there.
    #[test]
    fn what_a_lock_cut_off_names_nobody() {
        let own = [CUT_SEND, MAYBE_SEND, CUT_REVOKED, MAYBE_REVOKED];
        for words in own.iter().chain(share::CUT_WORDS) {
            assert!(!words.is_empty());
            assert!(!words.contains(['{', '@']), "{words}");
        }
    }
}
