//! The quick area of the window state.

#[allow(unused_imports)]
use super::*;

impl State {
    // -- quick access --------------------------------------------------------------------------------------

    pub fn quick_matches(&self) -> Vec<usize> {
        let Some(open) = &self.open else { return vec![] };
        let q = self.quick_query.text.trim().to_lowercase();
        open.items
            .iter()
            .enumerate()
            .filter(|(_, (_, it))| {
                q.is_empty()
                    || it.title.to_lowercase().contains(&q)
                    || it.urls.iter().any(|u| u.to_lowercase().contains(&q))
            })
            .map(|(i, _)| i)
            .take(8)
            .collect()
    }

    pub fn open_quick(&mut self, tx: &mut Tx) {
        if self.open.is_some() {
            self.touch();
            self.quick = true;
            self.quick_query.clear();
            tx.resize_window(QUICK_SIZE);
        } else {
            self.quick_pending = true;
        }
    }

    pub fn close_quick(&mut self, tx: &mut Tx) {
        if self.quick {
            self.quick = false;
            self.quick_query.clear();
            tx.resize_window(MAIN_SIZE);
        }
        self.quick_pending = false;
    }

    /// Copy a field of an item for the clipboard timer; `hidden` picks the first hidden field, else the first plain one.
    pub fn copy_value(&self, index: usize, hidden: bool) -> Option<String> {
        let item = &self.open.as_ref()?.items.get(index)?.1;
        item.fields.iter().find(|f| (f.kind == FieldKind::Hidden) == hidden).map(|f| f.value.clone())
    }
}
