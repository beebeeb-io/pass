//! The list area of the window state.

#[allow(unused_imports)]
use super::*;

impl State {
    /// Retry the server from an offline copy.
    pub fn resync(&mut self) {
        if self.busy {
            return;
        }
        self.touch();
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let select = self.selected_id();
        self.spawn(move || {
            Done::Changed { result: flow::resync(&session, &dir), note: None, select, saved: false }
        });
    }

    pub(super) fn selected_id(&self) -> Option<Uuid> {
        self.open.as_ref()?.items.get(self.selected?).map(|(id, _)| *id)
    }

    /// Writes need the server: an offline copy is read-only.
    pub(super) fn writable(&mut self) -> Option<Uuid> {
        let open = self.open.as_ref()?;
        if !open.online {
            self.problem = Some(Fail::NotSaved.words());
            self.note = Some(Fail::NotSaved.words().to_string());
            return None;
        }
        Some(open.vault_id)
    }
    // -- list ----------------------------------------------------------------------------------------------

    /// Indices into the open vault's items that pass the type filter.
    pub fn visible(&self) -> Vec<usize> {
        let Some(open) = &self.open else { return vec![] };
        open.items
            .iter()
            .enumerate()
            .filter(|(_, (_, item))| self.filter.is_none_or(|f| f == item.item_type))
            .filter(|(_, (_, item))| {
                let q = self.search.text.trim().to_lowercase();
                q.is_empty()
                    || item.title.to_lowercase().contains(&q)
                    || item.fields.iter().any(|f| f.kind != FieldKind::Hidden && f.value.to_lowercase().contains(&q))
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn pick(&mut self, index: usize) {
        self.touch();
        self.revealed.clear();
        self.confirm_delete = false;
        self.selected = Some(index);
        self.pane = Pane::Detail;
    }

    pub fn set_filter(&mut self, kind: Option<ItemType>) {
        self.touch();
        self.filter = kind;
        self.selected = None;
        self.pane = Pane::Detail;
        self.revealed.clear();
    }

}
