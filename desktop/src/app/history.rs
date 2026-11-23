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
    /// Open the selected item's history; the server keeps the last 30 versions for a year.
    pub fn open_history(&mut self) {
        self.touch();
        let Some(item) = self.selected_id() else {
            return;
        };
        self.hist.clear();
        self.screen = Screen::History;
        let Some(vault) = self.open.as_ref().filter(|o| o.online).map(|o| o.vault_id) else {
            self.hist.failed = Some("History needs a connection. You're offline.".into());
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
                if s.screen != Screen::History {
                    return;
                }
                s.hist.loading = false;
                match result {
                    Ok(list) => s.hist.revisions = Some(list),
                    Err(words) => s.hist.failed = Some(words),
                }
            }))
        });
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
            Done::Apply(Box::new(move |s: &mut State| match result {
                Ok(v) => {
                    s.apply_vault(v, item);
                    s.hist.clear();
                    s.confirm_delete = false;
                    s.revealed.clear();
                    s.note = Some("Restored an earlier version.".into());
                    s.screen = Screen::Vault;
                    s.pane = Pane::Detail;
                }
                Err(words) => s.hist.failed = Some(words),
            }))
        });
    }
}
