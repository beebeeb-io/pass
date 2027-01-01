//! The item area of the window state.

use super::list::RowAction;
#[allow(unused_imports)]
use super::*;
use beebeeb_pass::entry_guard::is_protected;

/// Why the Beebeeb Pass entry has no way into Trash.
pub(super) const ENTRY_STAYS: &str = "This entry holds your 12 words, so it can't be deleted.";

/// A row action or a delete on an item that was deleted for good meanwhile.
pub(super) const ALREADY_GONE: &str = "This item was already deleted.";

/// The two lines about an item that is being typed.
pub(super) const SAVE_FIRST: &str = "Save or cancel this item first.";
pub(super) const EDIT_FIRST: &str = "Save or cancel your edit first, then open Beebeeb Pass.";

/// The delete question that is open. It names one item, so it can never act on another one after a refresh moved the
/// list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeleteAsk {
    pub vault: Uuid,
    pub item: Uuid,
    /// The item was in Trash when asked: "Delete forever". Otherwise "Move to Trash".
    pub forever: bool,
}

impl State {
    // -- create, edit, delete ------------------------------------------------------------------------------

    /// An item is being typed: say so and leave it alone, a new draft would replace it. Said above the list: the
    /// editor's own line is next to Save, which can be scrolled away.
    pub(super) fn still_editing(&mut self) -> bool {
        let editing = self.pane == Pane::Edit && !self.draft.is_untouched();
        if editing {
            self.note = Some(SAVE_FIRST.into());
        }
        editing
    }

    /// `still_editing` for a page that would take the vault away for good ("Turn on sync", "Go offline"): back to the
    /// editor, where the line says why.
    pub(super) fn back_to_editor(&mut self) -> bool {
        let editing = self.open.is_some() && self.still_editing();
        if editing {
            self.acct.reset();
            self.problem = None;
            self.screen = Screen::Vault;
        }
        editing
    }

    pub fn new_item(&mut self) {
        if self.not_while_ended() {
            return;
        }
        self.touch();
        if self.still_editing() || self.not_in_a_viewed_vault() {
            return;
        }
        self.drop_note();
        self.draft = Draft::new_of(self.filter.unwrap_or(ItemType::Login));
        self.draft.vault = self.open.as_ref().map(|o| o.vault_id);
        self.problem = None;
        self.pane = Pane::Edit;
    }

    pub fn edit_item(&mut self) {
        if self.not_while_ended() {
            return;
        }
        if self.still_editing()
            || self.entry_shown()
            || self.shown_in_trash()
            || self.not_in_a_viewed_vault()
        {
            return;
        }
        let Some(open) = &self.open else { return };
        let Some((id, item)) = self.selected.and_then(|i| open.items.get(i)) else {
            return;
        };
        self.draft = Draft::from_item(*id, item);
        self.draft.vault = Some(open.vault_id);
        self.touch();
        self.problem = None;
        self.pane = Pane::Edit;
    }

    pub fn cancel_edit(&mut self) {
        self.touch();
        self.drop_note();
        self.draft = Draft::blank();
        self.problem = None;
        self.pane = Pane::Detail;
    }

    pub fn save_item(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        let item = match self.draft.to_item(now_ms()) {
            Ok(i) => i,
            Err(words) => {
                self.problem = Some(words);
                return;
            }
        };
        let Some(vault) = self.writable() else { return };
        // Another vault came on screen under the editor: what was typed never lands in that one.
        if self.draft.vault.is_some_and(|v| v != vault) {
            self.problem = Some(Fail::VaultGone.words());
            return;
        }
        let id = self.draft.id.unwrap_or_else(Uuid::new_v4);
        let base = self.draft.base.clone();
        let edited = base.is_some();
        self.problem = None;
        let (session, dir, generation) = (self.session.clone(), self.dir.clone(), self.live_gen);
        let (inbox, waker) = (self.inbox.clone(), self.waker.clone());
        // Known from the last read of "Who has access", before a lock can wipe it.
        let shared = item_shared(self, vault, id);
        self.spawn(move || {
            let result = match &base {
                Some(base) => flow::update_now(&session, &dir, vault, id, item, base),
                None => flow::save_now(&session, &dir, vault, id, item),
            };
            // The saved item goes to the list at once, after this one request; the shared copies and the copy on disk
            // come after, on this same worker.
            let post = |done: Done| {
                inbox
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(done);
                if let Some(w) = waker.clone() {
                    w();
                }
            };
            match result {
                Err(f) => {
                    post(Done::Changed {
                        result: Err(f),
                        note: None,
                        select: Some(id),
                        saved: true,
                    });
                    Done::Link
                }
                Ok(view) => {
                    post(Done::Changed {
                        result: Ok(view),
                        note: None,
                        select: Some(id),
                        saved: true,
                    });
                    let after = after_save(&session, &dir, vault, id, edited);
                    Done::Quiet(Box::new(move |s: &mut State| {
                        // The item itself was saved, also when Pass locked since.
                        if s.live_gen != generation {
                            if edited && after.is_some() && shared {
                                s.cut_off(flow::SHARES_BEHIND);
                            }
                            s.left_behind();
                            return;
                        }
                        if after == Some(Fail::Unfinished) {
                            s.note = Some(flow::SHARES_BEHIND.to_string());
                        }
                    }))
                }
            }
        });
    }

    /// Delete (the button, the menu, the shortcut): only opens the question. Pressing it again changes nothing; the
    /// button inside the question is the only way on (`delete_confirmed`).
    pub fn delete_item(&mut self) {
        if self.not_while_ended() {
            return;
        }
        self.touch();
        if self.busy
            || self.screen != Screen::Vault
            || self.quick
            || self.pane != Pane::Detail
            || self.delete_question().is_some()
        {
            return;
        }
        let (Some(item), Some(id)) = (self.shown_item(), self.selected_id()) else {
            return;
        };
        let (forever, entry) = (item.trashed.is_some(), is_protected(item));
        let Some(vault) = self.writable() else { return };
        if entry {
            self.note = Some(ENTRY_STAYS.into());
            return;
        }
        self.confirm_delete = Some(DeleteAsk {
            vault,
            item: id,
            forever,
        });
    }

    /// The open question, when it still is about the item on screen and that item is still where it was when asked
    /// (in Trash, or not). Anything else shows no question and deletes nothing.
    pub fn delete_question(&self) -> Option<DeleteAsk> {
        let ask = self.confirm_delete?;
        let on_screen = self.screen == Screen::Vault && !self.quick && self.pane == Pane::Detail;
        let same = self.open.as_ref()?.vault_id == ask.vault
            && self.selected_id() == Some(ask.item)
            && self.shown_item()?.trashed.is_some() == ask.forever;
        (on_screen && same).then_some(ask)
    }

    /// Every frame: forget a question whose item is no longer the one on screen, and close a browser sign-out question
    /// that no longer applies (a lock signs out right then). True when something changed.
    pub(super) fn delete_sweep(&mut self) -> bool {
        let cut = self.browser_sign_out_sweep();
        let stale = self.confirm_delete.is_some() && self.delete_question().is_none();
        if stale {
            self.confirm_delete = None;
        }
        stale || cut
    }

    /// "Keep it", or Escape.
    pub fn delete_keep(&mut self) {
        self.touch();
        self.confirm_delete = None;
    }

    /// The button inside the question: to Trash, or out of Trash for good.
    pub fn delete_confirmed(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        let Some(ask) = self.delete_question() else {
            self.confirm_delete = None;
            return;
        };
        self.confirm_delete = None;
        let Some(item) = self.shown_item().cloned() else {
            return;
        };
        if is_protected(&item) || self.writable().is_none() {
            return;
        }
        let DeleteAsk {
            vault,
            item: id,
            forever,
        } = ask;
        if !forever {
            self.move_item(vault, id, item, RowAction::Trash);
            return;
        }
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let before = self.selected_id();
        self.spawn(move || {
            let (result, gone) = match flow::delete_forever(&session, &dir, vault, id) {
                Ok((v, gone)) => (Ok(v), gone),
                Err(f) => (Err((f, flow::after_failure(&session, vault))), false),
            };
            let note = if gone {
                RowAction::DeleteForever.done()
            } else {
                "This item was changed on another device. Nothing was deleted."
            };
            Done::Apply(Box::new(move |s: &mut State| {
                s.item_moved(result, note, id, !gone, before)
            }))
        });
    }

    /// Save one row action on the item, made from the copy on screen.
    pub(super) fn move_item(&mut self, vault: Uuid, id: Uuid, item: Item, action: RowAction) {
        let changed = list::apply(&item, action, now_ms());
        let keep = matches!(action, RowAction::Favorite | RowAction::Unfavorite);
        let before = self.selected_id();
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || {
            let (result, there) = match flow::move_item(&session, &dir, vault, id, &changed, &item)
            {
                Ok((v, there)) => (Ok(v), there),
                Err(f) => (Err((f, flow::after_failure(&session, vault))), true),
            };
            let note = if there { action.done() } else { ALREADY_GONE };
            Done::Apply(Box::new(move |s: &mut State| {
                s.item_moved(result, note, id, keep, before)
            }))
        });
    }

    /// A row action or a delete came back. `keep`: the item stays on screen. An item that was picked while the job ran
    /// (`before` was selected when it started) stays selected. A failure brings the vault as it was pulled before it.
    fn item_moved(
        &mut self,
        result: Result<OpenVault, (Fail, Option<OpenVault>)>,
        note: &str,
        id: Uuid,
        keep: bool,
        before: Option<Uuid>,
    ) {
        let now = self.selected_id();
        let select = if keep && now == before {
            Some(id)
        } else {
            now.filter(|n| keep || *n != id)
        };
        if self.open.is_none() && result.is_err() {
            return self.cut_off(CUT_SAVE);
        }
        let result = result.map_err(|(f, pulled)| {
            self.show_pulled(pulled);
            f
        });
        self.changed(result, Some(note.into()), select, false);
    }

    /// A write failed: show what was pulled before it. What is selected stays selected.
    pub(super) fn show_pulled(&mut self, pulled: Option<OpenVault>) {
        let now = self.selected_id();
        if let Some(v) = pulled.filter(|v| self.shows(v.vault_id)) {
            self.open = Some(v);
            self.selected = now.and_then(|n| self.place_of(n));
        }
    }

    /// After `show_pulled` or a live pull on a page about one item: that item is gone, so the page closes and the list
    /// says why. False when the page can stay.
    pub(super) fn left_without_item(&mut self) -> bool {
        let gone = self.open.is_some()
            && self.selected_id().is_none()
            && matches!(self.screen, Screen::Attachments | Screen::History);
        if gone {
            self.files.clear();
            self.hist.clear();
            self.screen = Screen::Vault;
            self.note = Some(ALREADY_GONE.into());
        }
        gone
    }

    fn shows(&self, vault: Uuid) -> bool {
        self.open.as_ref().is_some_and(|o| o.vault_id == vault)
    }

    /// "Restore" on an item in Trash.
    pub fn restore_item(&mut self) {
        if let Some(id) = self.selected_id().filter(|_| self.shown_in_trash()) {
            self.row_action(id, RowAction::Restore);
        }
    }

    /// The item on screen is in Trash: it is not edited, shared or sent.
    pub fn shown_in_trash(&self) -> bool {
        self.shown_item().is_some_and(|i| i.trashed.is_some())
    }
}

/// The item stands in what this account shares, as the last read of "Who has access" showed it: the vault is shared with
/// people, or the item is shared with people.
fn item_shared(s: &State, vault: Uuid, id: Uuid) -> bool {
    let sh = &s.share;
    let vault_read = match &sh.target {
        Some((v, _, _)) => *v == vault,
        None => {
            sh.whole_vault
                && s.open
                    .as_ref()
                    .is_some_and(|o| o.vault_id == vault && o.name == sh.vault_name)
        }
    };
    let in_shared_vault =
        vault_read && sh.members.iter().any(|m| m.role != beebeeb_pass::api::Role::Owner);
    let as_one_item = sh
        .target
        .as_ref()
        .is_some_and(|(v, i, _)| *v == vault && *i == id)
        && !sh.item_people.is_empty();
    in_shared_vault || as_one_item
}

/// After the saved item is on screen: bring the shared copies up (an edit) and write the copy on disk, while the
/// session is held. None when all is done; `Some(Fail::Unfinished)` when the shared copies could not follow; any other
/// `Some` when the session was locked under the worker or the copy could not be read (the save is cut off then).
pub(super) fn after_save(
    session: &Shared,
    dir: &std::path::Path,
    vault: Uuid,
    id: Uuid,
    edited: bool,
) -> Option<Fail> {
    let mut sess = session
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !sess.is_local() && !sess.auth().is_unlocked() {
        return Some(Fail::Expired);
    }
    let behind = edited && flow::refresh_shares(&mut sess, &vault, &id);
    let snap = match sess.current_of(&vault, true) {
        Ok((_, snap)) => snap,
        Err(_) => return Some(Fail::Expired),
    };
    if !snap.is_empty() {
        let _ = snap.save(dir);
    }
    behind.then_some(Fail::Unfinished)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::fake::Server;
    use beebeeb_core::recovery::generate_recovery_phrase;
    use std::sync::Condvar;

    /// Wait for the worker thread, as the frame loop would.
    fn settle(s: &mut State) {
        for _ in 0..1200 {
            if !s.busy {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
            s.drain();
        }
        panic!("the worker never finished");
    }

    /// A backend that holds the "shared copies" request until the test lets it go: the worker is then between the
    /// saving request and the copy on disk.
    #[derive(Clone)]
    struct Gate(Server, Arc<(Mutex<bool>, Condvar)>);

    impl crate::net::Backend for Gate {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), beebeeb_pass::error::TransportError> {
            if method == "GET" && path.contains("/v1/pass/shared-items") {
                let (open, cv) = &*self.1;
                let go = open.lock().unwrap();
                let _go = cv.wait_while(go, |go| !*go).unwrap();
            }
            self.0.call(method, path, body)
        }
        fn set_token(&self, t: Option<&str>) {
            self.0.set_token(t)
        }
    }

    #[test]
    fn the_list_has_the_item_before_the_copy_is_written() {
        let dir = std::env::temp_dir().join(format!("bbpass-item-{}", Uuid::new_v4()));
        let server = Server::default();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let gate = Arc::new((Mutex::new(true), Condvar::new()));
        let mut s = State::with(
            dir.clone(),
            Net::new(Gate(server.clone(), gate.clone())),
            "http://test/api".into(),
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
        let item = Item::new(ItemType::Login, "First", 1);
        s.open = Some(flow::save(&s.session, &s.dir, vault, Uuid::new_v4(), item).unwrap());
        let old = std::fs::read(dir.join("cache.json")).ok();
        s.selected = Some(0);
        s.edit_item();
        assert_eq!(s.pane, Pane::Edit);
        s.draft.title.replace_text("Edited");
        *gate.0.lock().unwrap() = false;
        s.save_item();
        // After the one request that saves it, the item stands in the list; the copy on disk is still the old one.
        for _ in 0..1200 {
            s.drain();
            let shown = s
                .open
                .as_ref()
                .is_some_and(|o| o.items.iter().any(|(_, it)| it.title == "Edited"));
            if shown && !s.busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            s.open
                .as_ref()
                .is_some_and(|o| o.items.iter().any(|(_, it)| it.title == "Edited")),
            "the saved item is not in the list"
        );
        assert_eq!(
            std::fs::read(dir.join("cache.json")).ok(),
            old,
            "the copy on disk was written before the list showed the item"
        );
        // Let the worker go on: the copy is written then.
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        for _ in 0..1200 {
            if std::fs::read(dir.join("cache.json")).ok() != old {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_ne!(
            std::fs::read(dir.join("cache.json")).ok(),
            old,
            "the copy was never written"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
