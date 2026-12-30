//! The history area of the window state: the selected item's past versions, and restoring one.

#[allow(unused_imports)]
use super::*;

use beebeeb_pass::history::Revision;

/// What the history screen remembers. Holds decrypted past items, so it is cleared on lock.
#[derive(Default)]
pub struct Hist {
    /// Newest first; `None` while it loads.
    pub revisions: Option<Vec<Revision>>,
    pub loading: bool,
    pub failed: Option<String>,
    /// The revision whose Restore was pressed once.
    pub confirm: Option<u64>,
}

impl Hist {
    pub fn clear(&mut self) {
        *self = Hist::default();
    }
}

impl State {
    /// Open the selected item's history; the server keeps the last 30 versions for a year, an offline vault the last 20.
    pub fn open_history(&mut self) {
        self.touch();
        if self.entry_shown() || self.shown_in_trash() {
            return;
        }
        let Some(item) = self.selected_id() else {
            return;
        };
        self.hist.clear();
        self.screen = Screen::History;
        let Some(vault) = self.open.as_ref().filter(|o| o.online).map(|o| o.vault_id) else {
            let words = if self.plan_offline() {
                "Your plan has ended, so nothing syncs any more."
            } else {
                "History needs a connection. You're offline."
            };
            self.hist.failed = Some(words.into());
            return;
        };
        if self.busy {
            self.hist.failed = Some("Beebeeb is busy. Try again in a moment.".into());
            return;
        }
        self.hist.loading = true;
        let session = self.session.clone();
        self.spawn(move || {
            let result = flow::load_history(&session, vault, item);
            Done::Apply(Box::new(move |s: &mut State| {
                // Another item's page may be open by now.
                if !s.history_of(item) {
                    return;
                }
                s.hist.loading = false;
                match result {
                    Ok(list) => {
                        s.hist.failed = None;
                        s.hist.revisions = Some(list);
                    }
                    Err(words) => s.hist.failed = Some(words),
                }
            }))
        });
    }

    /// History is on screen, for this item.
    fn history_of(&self, item: Uuid) -> bool {
        self.screen == Screen::History && self.selected_id() == Some(item)
    }

    pub fn close_history(&mut self) {
        self.touch();
        self.hist.clear();
        self.screen = Screen::Vault;
    }

    /// Restore saves the old version as a new one, so nothing is lost; it still asks once.
    pub fn restore_revision(&mut self, revision: u64) {
        self.touch();
        if self.busy {
            return;
        }
        if self.hist.confirm != Some(revision) {
            self.hist.confirm = Some(revision);
            return;
        }
        let (Some(vault), Some(item)) = (self.writable(), self.selected_id()) else {
            return;
        };
        self.hist.confirm = None;
        self.hist.failed = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || {
            let result = flow::restore(&session, &dir, vault, item, revision);
            let pulled = result
                .is_err()
                .then(|| flow::after_failure(&session, vault))
                .flatten();
            Done::Apply(Box::new(move |s: &mut State| match result {
                // Locked meanwhile: the lock screen stays.
                Err(_) if s.open.is_none() => s.cut_off(CUT_SAVE),
                _ if s.open.is_none() => {}
                Ok((v, behind)) => {
                    // Left History meanwhile: what is on screen now stays, a half-typed item too.
                    let here = s.history_of(item);
                    s.apply_vault(v, item);
                    s.note = Some(if behind {
                        flow::SHARES_BEHIND.into()
                    } else {
                        "Restored an earlier version.".into()
                    });
                    if here {
                        s.hist.clear();
                        s.confirm_delete = None;
                        s.revealed.clear();
                        s.screen = Screen::Vault;
                        s.pane = Pane::Detail;
                    }
                }
                Err(words) => {
                    let here = s.history_of(item);
                    s.show_pulled(pulled);
                    if s.left_without_item() {
                        return;
                    }
                    if here {
                        s.hist.failed = Some(words);
                    } else {
                        s.note = Some(words);
                    }
                }
            }))
        });
    }
}
