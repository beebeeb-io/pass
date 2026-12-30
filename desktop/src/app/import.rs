//! The import area of the window state.

#[allow(unused_imports)]
use super::*;

/// How an import ended, in words. `failed` items were tried and are not saved; `files_added` went to items that were
/// here, `files` could not be added to items that are saved; `parts`
/// are the items whose file or passkey was not in the import file or could not be read from it, said only when an item
/// came in.
fn result_words(
    added: usize,
    here: usize,
    failed: usize,
    files_added: usize,
    files: usize,
    parts: usize,
) -> String {
    let mut out = Vec::new();
    // What was tried: the key entry may have been left out.
    let total = added + failed;
    if failed > 0 {
        out.push(format!("Imported {added} of {total} items; {failed} couldn't be saved. Import the file again to add them."));
    } else if added == 1 {
        out.push("Imported 1 item.".into());
    } else if added > 0 || here == 0 {
        out.push(format!("Imported {added} items."));
    }
    match here {
        0 => {}
        1 => out.push("1 item was already in this vault.".into()),
        n => out.push(format!("{n} items were already in this vault.")),
    }
    // Only when no item came in: then it is all that the import did.
    match files_added {
        _ if added > 0 || here == 0 => {}
        0 => {}
        1 => out.push("1 file was added.".into()),
        n => out.push(format!("{n} files were added.")),
    }
    match files {
        0 => {}
        1 => out
            .push("1 file couldn't be added. Import the same file again to try once more.".into()),
        n => out.push(format!(
            "{n} files couldn't be added. Import the same file again to try once more."
        )),
    }
    match parts {
        _ if added == 0 => {}
        0 => {}
        1 => out.push("1 item came in without a part of it, such as a file.".into()),
        n => out.push(format!(
            "{n} items came in without a part of them, such as a file."
        )),
    }
    out.join(" ")
}

/// An import that Pass locked under: what is missing. `None` when everything went through.
fn cut_words(items: usize, files: usize) -> Option<String> {
    let many = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    let missing = match (items, files) {
        (0, 0) => return None,
        (n, 0) => many(n, "item"),
        (0, n) => many(n, "file"),
        (i, f) => format!("{} and {}", many(i, "item"), many(f, "file")),
    };
    let are = if items + files == 1 { "is" } else { "are" };
    Some(format!(
        "The import stopped when Pass locked. {missing} {are} missing. Import the same file again."
    ))
}

impl State {
    // -- import --------------------------------------------------------------------------------------------

    pub fn open_import(&mut self) {
        if self.not_while_ended() {
            return;
        }
        self.touch();
        if self.still_editing() || self.not_in_a_viewed_vault() {
            return;
        }
        self.import_preview = None;
        self.import_note = None;
        self.lock_ui.show_file_password = false;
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
        let Some(vault) = self.writable() else {
            // The line above the list is not shown beside this page.
            self.import_note = self.note.clone();
            return;
        };
        let Some(import) = self.import_preview.take() else {
            return;
        };
        let total = import.items.len();
        let parts = import.preview.skipped.iter().filter(|k| k.kept).count();
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.import_note = Some(if total == 1 {
            "Importing 1 item…".into()
        } else {
            format!("Importing {total} items…")
        });
        let generation = self.live_gen;
        self.spawn(move || {
            let done = flow::import(&session, &dir, vault, import.items, import.item_files);
            let mut note = result_words(
                done.added,
                done.here,
                done.failed,
                done.files_added,
                done.files_failed,
                parts,
            );
            for why in done.left_out {
                note = format!("{note} The Beebeeb Pass entry was not imported: {why}.");
            }
            let cut = cut_words(done.failed, done.files_failed);
            Done::Apply(Box::new(move |s: &mut State| {
                if !s.locked_since(generation) {
                    return s.changed(done.vault, Some(note), None, false);
                }
                s.import_note = None;
                if let Some(words) = cut {
                    s.cut_off(&words);
                }
            }))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::result_words;

    #[test]
    fn the_result_names_what_was_here_and_which_files_miss() {
        assert_eq!(result_words(3, 0, 0, 0, 0, 0), "Imported 3 items.");
        assert_eq!(
            result_words(0, 2, 0, 0, 1, 0),
            "2 items were already in this vault. 1 file couldn't be added. Import the same file again to try once more."
        );
        assert_eq!(
            result_words(1, 0, 2, 0, 0, 0),
            "Imported 1 of 3 items; 2 couldn't be saved. Import the file again to add them."
        );
        assert_eq!(
            result_words(1, 0, 0, 0, 0, 1),
            "Imported 1 item. 1 item came in without a part of it, such as a file."
        );
        assert_eq!(
            result_words(0, 2, 0, 1, 0, 0),
            "2 items were already in this vault. 1 file was added."
        );
        assert_eq!(
            result_words(0, 2, 0, 0, 0, 1),
            "2 items were already in this vault."
        );
    }
}
