//! The import area of the window state.

#[allow(unused_imports)]
use super::*;

impl State {
    // -- import --------------------------------------------------------------------------------------------

    pub fn open_import(&mut self) {
        self.touch();
        self.import_preview = None;
        self.import_note = None;
        self.lock_ui.show_import_password = false;
        self.pane = Pane::Import;
    }

    /// The file dialog; a recognised file also picks its format.
    pub fn browse_import(&mut self) {
        self.touch();
        let Some(path) = importer::pick_file(false, "") else {
            return;
        };
        self.import_path.replace_text(path);
        self.detect_import();
    }

    pub fn detect_import(&mut self) {
        if let Some(f) = importer::detect(&self.import_path.text) {
            self.import_format = f;
        }
        self.import_preview = None;
        self.import_note = None;
    }

    pub fn preview_import(&mut self) {
        self.touch();
        match importer::read_and_parse(
            self.import_format,
            &self.import_path.text,
            Some(&self.data.import_password.text),
        ) {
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
        let Some(import) = self.import_preview.take() else {
            return;
        };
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
