//! The item area of the window state.

#[allow(unused_imports)]
use super::*;

impl State {
    // -- create, edit, delete ------------------------------------------------------------------------------

    pub fn new_item(&mut self) {
        self.touch();
        self.draft = Draft::new_of(self.filter.unwrap_or(ItemType::Login));
        self.problem = None;
        self.pane = Pane::Edit;
    }

    pub fn edit_item(&mut self) {
        let Some(open) = &self.open else { return };
        let Some((id, item)) = self.selected.and_then(|i| open.items.get(i)) else {
            return;
        };
        self.draft = Draft::from_item(*id, item);
        self.touch();
        self.problem = None;
        self.pane = Pane::Edit;
    }

    pub fn cancel_edit(&mut self) {
        self.touch();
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
        let id = self.draft.id.unwrap_or_else(Uuid::new_v4);
        self.problem = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || Done::Changed {
            result: flow::save(&session, &dir, vault, id, item),
            note: None,
            select: Some(id),
            saved: true,
        });
    }

    /// Delete asks twice: the first press arms it, the second removes the item.
    pub fn delete_item(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        if !self.confirm_delete {
            self.confirm_delete = true;
            return;
        }
        let Some(id) = self.selected_id() else { return };
        let Some(vault) = self.writable() else { return };
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || Done::Changed {
            result: flow::delete(&session, &dir, vault, id),
            note: None,
            select: None,
            saved: false,
        });
    }
}
