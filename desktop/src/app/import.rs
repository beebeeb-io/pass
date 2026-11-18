//! The import area of the window state.

#[allow(unused_imports)]
use super::*;

impl State {
    // -- import --------------------------------------------------------------------------------------------

    pub fn open_import(&mut self) {
        self.touch();
        self.import_preview = None;
        self.import_note = None;
        self.pane = Pane::Import;
    }

    pub fn preview_import(&mut self) {
        self.touch();
        match importer::read_and_parse(self.import_format, &self.import_path.text) {
            Ok(i) => {
                self.import_note = None;
                self.import_preview = Some(i);
            }
            Err(words) => {
                self.import_note = Some(words.to_string());
                self.import_preview = None;
            }
        }
    }

    pub fn confirm_import(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        let Some(vault) = self.writable() else { return };
        let Some(import) = self.import_preview.take() else { return };
        let total = import.items.len();
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.import_note = Some(format!("Importing {total} items…"));
        self.spawn(move || {
            let done = flow::import(&session, &dir, vault, import.items);
            let (added, failed) = (done.added, done.failed);
            let note = if failed == 0 {
                format!("Imported {added} items.")
            } else {
                format!("Imported {added} of {total} items; {failed} couldn't be saved. Import the file again to add them.")
            };
            Done::Changed { result: done.vault, note: Some(note), select: None, saved: false }
        });
    }

}
