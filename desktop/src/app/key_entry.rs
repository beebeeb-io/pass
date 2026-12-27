//! The key entry ("Beebeeb Pass") in the window. The screens hold it without its words and password; showing or
//! copying them asks who you are, every time. They are dropped on Hide, on leaving the item, on lock and when
//! the window loses the front.

use beebeeb_pass::entry_guard::{self, KeyEntrySecrets, LOCKED, is_protected};
use beebeeb_pass::model::EARLIER_WORDS;

use super::*;
use crate::flow::key_entry::{self as fk, KeyFail, Proof};

/// What the confirmation is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Show,
    /// Copy without showing.
    CopyWords,
    CopyPassword,
}

pub struct Ask {
    pub vault: Uuid,
    pub item: Uuid,
    pub want: Want,
}

pub struct Shown {
    pub vault: Uuid,
    pub item: Uuid,
    pub secrets: KeyEntrySecrets,
}

pub struct KeyUi {
    pub ask: Option<Ask>,
    pub password: TextEdit,
    /// The eye in the password box of the card.
    pub peek: bool,
    pub problem: Option<String>,
    /// A check is running on a worker.
    pub checking: bool,
    /// The running check is a Touch ID or Hello prompt, which takes the focus itself.
    platform: bool,
    pub shown: Option<Shown>,
    /// Confirmed copy waiting for the next poll (only there is a clipboard).
    to_copy: Option<Zeroizing<String>>,
    /// A check that started before the last reset is thrown away when it lands.
    epoch: u64,
}

impl Default for KeyUi {
    fn default() -> Self {
        Self {
            ask: None,
            password: TextEdit::default().secure(),
            peek: false,
            problem: None,
            checking: false,
            platform: false,
            shown: None,
            to_copy: None,
            epoch: 0,
        }
    }
}

impl KeyUi {
    pub fn asking(&self) -> bool {
        self.ask.is_some()
    }

    /// Forget the card, what was typed and what was shown.
    pub fn reset(&mut self) {
        let epoch = self.epoch.wrapping_add(1);
        self.password.clear();
        *self = Self {
            epoch,
            ..Self::default()
        };
    }
}

/// The id of the key entry in these items that holds the 12 words (not one in Trash).
fn words_entry_in(items: &[(Uuid, Item)]) -> Option<Uuid> {
    items.iter().find_map(|(id, i)| {
        let names = i
            .extra
            .get(entry_guard::WITHHELD)
            .and_then(|v| v.as_array());
        (i.trashed.is_none()
            && is_protected(i)
            && names.is_some_and(|names| names.iter().any(|n| n.as_str() == Some("Master key"))))
        .then_some(*id)
    })
}

impl State {
    pub fn is_entry(&self, index: usize) -> bool {
        self.open
            .as_ref()
            .and_then(|o| o.items.get(index))
            .is_some_and(|(_, i)| is_protected(i))
    }

    /// The selected item is the key entry (no Edit, Share, Send or History for it).
    pub fn entry_shown(&self) -> bool {
        self.shown_item().is_some_and(is_protected)
    }

    /// Does the shown entry hold the words / a saved password? (By the names of what was taken out.)
    pub fn entry_holds(&self, field: &str) -> bool {
        self.shown_item()
            .and_then(|i| i.extra.get(entry_guard::WITHHELD))
            .and_then(|v| v.as_array())
            .is_some_and(|names| names.iter().any(|n| n.as_str() == Some(field)))
    }

    /// The "Beebeeb Pass" entry that holds the 12 words, in the open vault or another owned one.
    pub fn words_entry(&self) -> Option<(Uuid, Uuid)> {
        if self.is_local() {
            return None;
        }
        let open = self.open.as_ref()?;
        if !open.received
            && let Some(id) = words_entry_in(&open.items)
        {
            return Some((open.vault_id, id));
        }
        let sess = self.session.try_lock().ok()?;
        for (vault, _, _) in sess.vaults() {
            if vault == open.vault_id {
                continue;
            }
            if let Ok(v) = sess.view_vault(&vault)
                && let Some(id) = words_entry_in(&v.items)
            {
                return Some((vault, id));
            }
        }
        None
    }

    /// "See your 12 words first": the question goes away and the entry opens with the confirm card, as Quick
    /// access does.
    pub fn sign_out_words_first(&mut self) {
        self.touch();
        let found = self.words_entry();
        self.cancel_confirm();
        let Some((vault, id)) = found else {
            return;
        };
        if self.copy_on_screen("Finish or cancel this first, then open Beebeeb Pass.") {
            return;
        }
        if self.pane == Pane::Edit && !self.draft.is_untouched() {
            self.note = Some(item::EDIT_FIRST.into());
            return;
        }
        if self.open.as_ref().map(|o| o.vault_id) != Some(vault) {
            let loaded = {
                let sess = self
                    .session
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                sess.view_vault(&vault).ok()
            };
            let Some(v) = loaded else {
                self.note = Some("Beebeeb couldn't open the vault. Try again.".into());
                return;
            };
            self.list.vault = Some(vault);
            self.list.view = View::All;
            self.list.menu = None;
            self.filter = None;
            self.selected = None;
            self.revealed.clear();
            self.confirm_delete = None;
            self.note = None;
            self.open = Some(v);
        }
        self.screen = Screen::Vault;
        if let Some(index) = self.place_of(id) {
            self.pick(index);
            self.key_open(Want::Show);
        }
    }

    /// The shown entry also keeps 12 words that are locked with the key of another account.
    pub fn entry_locked(&self) -> bool {
        self.shown_item()
            .and_then(|i| i.extra.get(LOCKED))
            .and_then(|v| v.as_bool())
            == Some(true)
    }

    /// The secrets on screen, when they belong to the shown item.
    pub fn entry_secrets(&self) -> Option<&KeyEntrySecrets> {
        let shown = self.key_ui.shown.as_ref()?;
        (self.selected_id() == Some(shown.item)).then_some(&shown.secrets)
    }

    /// "Turn on sync" or "Go offline" is on screen: nothing else may take its place, the copy would be lost. `words` say
    /// so there. The first page of "Turn on sync" has nothing under way yet.
    pub(super) fn copy_on_screen(&mut self, words: &'static str) -> bool {
        let on = match self.screen {
            Screen::Upgrade => self.upgrade.step != upgrade::UpStep::Intro,
            Screen::Downgrade => true,
            _ => false,
        };
        if on && self.problem.is_none() {
            self.problem = Some(words);
        }
        on
    }

    /// Quick access, or a password shortcut: open the entry with the confirm card. Copies nothing.
    pub fn ask_for_entry(&mut self, index: usize) {
        if self.copy_on_screen("Finish or cancel this first, then open Beebeeb Pass.") {
            return;
        }
        self.screen = Screen::Vault;
        // Nor of what is being typed.
        if self.pane == Pane::Edit && !self.draft.is_untouched() {
            self.note = Some(item::EDIT_FIRST.into());
            return;
        }
        if self.selected != Some(index) {
            self.pick(index);
        }
        self.pane = Pane::Detail;
        self.key_open(Want::Show);
    }

    /// Open the confirm card for the shown entry.
    pub fn key_open(&mut self, want: Want) {
        self.touch();
        let (Some(vault), Some(item)) =
            (self.open.as_ref().map(|o| o.vault_id), self.selected_id())
        else {
            return;
        };
        // With nothing taken out of the entry there is nothing to ask for.
        let holds = ["Master key", EARLIER_WORDS, "Password"];
        if !self.entry_shown() || !holds.iter().any(|n| self.entry_holds(n)) {
            return;
        }
        self.key_ui.reset();
        self.key_ui.ask = Some(Ask { vault, item, want });
    }

    pub fn key_cancel(&mut self) {
        self.touch();
        self.key_ui.reset();
    }

    pub fn key_hide(&mut self) {
        self.touch();
        self.key_ui.reset();
    }

    pub fn key_peek(&mut self) {
        self.touch();
        self.key_ui.peek = !self.key_ui.peek;
        let peek = self.key_ui.peek;
        self.key_ui.password.set_secure(!peek);
    }

    /// Touch ID or Windows Hello is set up for the vault that is open.
    pub fn key_platform(&self) -> bool {
        if self.is_local() {
            self.local_hello_on()
        } else {
            self.hello_ok && self.keybag.as_ref().is_some_and(|k| k.has_hello())
        }
    }

    pub fn key_submit_password(&mut self) {
        if self.key_ui.password.text.is_empty() || self.busy {
            return;
        }
        let password = Zeroizing::new(self.key_ui.password.text.clone());
        self.key_ui.password.clear();
        self.key_check(Proof::Password(password));
    }

    pub fn key_use_platform(&mut self) {
        if self.busy || !self.key_platform() {
            return;
        }
        self.key_ui.password.clear();
        let Some(want) = self.key_ui.ask.as_ref().map(|a| a.want) else {
            return;
        };
        let words = self.entry_holds("Master key");
        let earlier = !words && self.entry_holds(EARLIER_WORDS);
        let password = self.entry_holds("Password");
        let reason = match want {
            Want::Show if words && password => "Show your master key and saved password",
            Want::Show if earlier && password => "Show your earlier master key and saved password",
            Want::Show if password => "Show your saved password",
            Want::Show if earlier => "Show your earlier master key",
            Want::Show => "Show your master key",
            Want::CopyWords => "Copy your master key",
            Want::CopyPassword => "Copy your saved password",
        };
        self.key_check(Proof::Platform(reason));
    }

    fn key_check(&mut self, proof: Proof) {
        self.touch();
        let Some((vault, item)) = self.key_ui.ask.as_ref().map(|a| (a.vault, a.item)) else {
            return;
        };
        self.key_ui.problem = None;
        self.key_ui.checking = true;
        self.key_ui.platform = matches!(proof, Proof::Platform(_));
        let epoch = self.key_ui.epoch;
        let (session, dir, bag) = (self.session.clone(), self.dir.clone(), self.keybag.clone());
        self.spawn(move || {
            let result = fk::reveal(&session, &dir, bag.as_ref(), proof, vault, item);
            Done::Apply(Box::new(move |s: &mut State| s.key_landed(epoch, result)))
        });
    }

    fn key_landed(&mut self, epoch: u64, result: Result<KeyEntrySecrets, KeyFail>) {
        if self.key_ui.epoch != epoch || self.open.is_none() {
            return;
        }
        self.key_ui.checking = false;
        let Some((vault, item, want)) = self.key_ui.ask.as_ref().map(|a| (a.vault, a.item, a.want))
        else {
            return;
        };
        match result {
            Ok(secrets) => {
                self.key_ui.reset();
                match want {
                    Want::Show => {
                        self.key_ui.shown = Some(Shown {
                            vault,
                            item,
                            secrets,
                        });
                    }
                    Want::CopyWords => self.key_ui.to_copy = Some(secrets.words),
                    Want::CopyPassword => self.key_ui.to_copy = secrets.password,
                }
            }
            Err(KeyFail::Wrong) => {
                self.key_ui.problem = Some(
                    if want == Want::Show {
                        "Incorrect password. Nothing was shown."
                    } else {
                        "Incorrect password. Nothing was copied."
                    }
                    .into(),
                );
            }
            // Back to the card as it was.
            Err(KeyFail::Cancelled) => {}
            Err(KeyFail::Other(words)) => self.key_ui.problem = Some(words),
        }
    }

    /// Copy a secret that is on screen (already confirmed).
    pub fn key_copy_shown(&mut self, tx: &mut Tx, password: bool) {
        self.touch();
        let value = self.entry_secrets().and_then(|s| {
            if password {
                s.password.as_ref().map(|p| p.to_string())
            } else {
                Some(s.words.to_string())
            }
        });
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            copy_secret(tx, v);
        }
    }

    /// Copy one set of the earlier 12 words that are on screen.
    pub fn key_copy_earlier(&mut self, tx: &mut Tx, set: usize) {
        self.touch();
        let value = self
            .entry_secrets()
            .and_then(|s| s.earlier.get(set))
            .map(|w| w.to_string());
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            copy_secret(tx, v);
        }
    }

    /// The window left or returned to the front. Leaving hides what was shown; a password check still running
    /// is thrown away (a Touch ID or Hello prompt takes the focus itself, so that one stays).
    pub fn key_focus(&mut self, focused: bool) {
        if focused {
            return;
        }
        self.key_ui.shown = None;
        self.key_ui.to_copy = None;
        if self.key_ui.peek {
            self.key_peek();
        }
        if self.key_ui.checking && !self.key_ui.platform {
            self.key_ui.epoch = self.key_ui.epoch.wrapping_add(1);
            self.key_ui.checking = false;
            // Say so, or a copy that never happened looks done.
            self.key_ui.problem = self.key_ui.ask.as_ref().map(|a| {
                if a.want == Want::Show {
                    "Nothing was shown.".into()
                } else {
                    "Nothing was copied.".into()
                }
            });
        }
    }

    /// Every frame: hand a confirmed copy to the clipboard, and drop the card and the secrets once their item
    /// is no longer the one on screen. True when something changed.
    pub fn key_sweep(&mut self, tx: &mut Tx) -> bool {
        if let Some(v) = self.key_ui.to_copy.take()
            && self.open.is_some()
        {
            copy_secret(tx, v.to_string());
        }
        let on = (self.screen == Screen::Vault && !self.quick && self.pane == Pane::Detail)
            .then(|| Some((self.open.as_ref()?.vault_id, self.selected_id()?)))
            .flatten();
        let ask = self.key_ui.ask.as_ref().map(|a| (a.vault, a.item));
        let shown = self.key_ui.shown.as_ref().map(|a| (a.vault, a.item));
        let left = |x: Option<(Uuid, Uuid)>| x.is_some() && x != on;
        if left(ask) || left(shown) {
            self.key_ui.reset();
            return true;
        }
        false
    }
}
