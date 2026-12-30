//! The attachments area of the window state: add, download and remove files on the selected item.
//! A file is chosen through the system's own file window; the path can still be typed.

#[allow(unused_imports)]
use super::*;

use std::sync::atomic::{AtomicU32, Ordering};

/// Everything the attachments screen remembers. Cleared on lock.
#[derive(Default)]
pub struct Files {
    /// The path of the file to add.
    pub path: TextEdit,
    /// `(used, quota)` bytes of the account's storage, once known.
    pub usage: Option<(u64, u64)>,
    /// A line under the list: what just happened ("Saved to …") or what went wrong.
    pub status: Option<String>,
    pub failed: bool,
    /// An upload is running; the chunks done and the chunks in all.
    pub uploading: bool,
    /// A download is running.
    pub downloading: bool,
    pub progress: Arc<(AtomicU32, AtomicU32)>,
    /// The attachment the open remove question is about.
    pub confirm: Option<String>,
}

impl Files {
    pub fn clear(&mut self) {
        *self = Files::default();
    }

    /// Leaving the page: what was typed or shown under the list goes; a running transfer stays.
    pub fn leave(&mut self) {
        self.path.clear();
        self.status = None;
        self.failed = false;
        self.confirm = None;
    }

    /// One transfer at a time: add and download are off while one runs.
    pub fn busy(&self) -> bool {
        self.uploading || self.downloading
    }

    /// Share of the current upload in 0..=1.
    pub fn fraction(&self) -> f32 {
        let (done, total) = (
            self.progress.0.load(Ordering::Relaxed),
            self.progress.1.load(Ordering::Relaxed),
        );
        if total == 0 {
            0.0
        } else {
            done as f32 / total as f32
        }
    }
}

impl State {
    /// Show the attachments of the selected item, and fetch the storage meter (also while Pass is busy).
    pub fn open_attachments(&mut self) {
        self.touch();
        if self.selected_id().is_none() {
            return;
        }
        self.files.leave();
        self.screen = Screen::Attachments;
        if !self.open.as_ref().is_some_and(|o| o.online) {
            return;
        }
        let session = self.session.clone();
        let _ = self.start_worker(move || {
            let usage = flow::usage(&session);
            Done::Quiet(Box::new(move |s: &mut State| {
                if let Ok(u) = usage {
                    s.files.usage = Some(u);
                }
            }))
        });
    }

    pub fn close_attachments(&mut self) {
        self.touch();
        self.files.leave();
        self.screen = Screen::Vault;
    }

    fn files_fail(&mut self, words: String) {
        self.files.failed = true;
        self.files.status = Some(words);
        self.files.uploading = false;
        self.files.downloading = false;
        self.files.confirm = None;
    }

    /// Encrypt the file at the typed path and upload it.
    pub fn add_attachment(&mut self) {
        self.touch();
        if self.busy || self.files.busy() || self.entry_shown() {
            return;
        }
        let path = self.files.path.text.trim().trim_matches('"').to_string();
        if path.is_empty() {
            return self.files_fail("Type the path of the file to add.".into());
        }
        let (Some(vault), Some(item)) = (self.writable(), self.selected_id()) else {
            return;
        };
        let local = self.is_local();
        let note_name = flow::safe_name(
            &std::path::Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        self.files.failed = false;
        self.files.status = None;
        self.files.uploading = true;
        self.files.progress.0.store(0, Ordering::Relaxed);
        self.files.progress.1.store(0, Ordering::Relaxed);
        let (session, dir, progress, waker) = (
            self.session.clone(),
            self.dir.clone(),
            self.files.progress.clone(),
            self.waker.clone(),
        );
        let work = move || {
            let mut tick = |done: u32, total: u32| {
                progress.0.store(done, Ordering::Relaxed);
                progress.1.store(total, Ordering::Relaxed);
                if let Some(w) = &waker {
                    w();
                }
            };
            let result = flow::upload(
                &session,
                &dir,
                vault,
                item,
                std::path::Path::new(&path),
                &mut tick,
            );
            let usage = result.is_ok().then(|| flow::usage(&session).ok()).flatten();
            let pulled = result
                .is_err()
                .then(|| flow::after_failure(&session, vault))
                .flatten();
            let land = move |s: &mut State| {
                s.files.uploading = false;
                match result {
                    Ok(v) => {
                        // Another vault may be on screen by now: that one stays.
                        if s.open.as_ref().is_some_and(|o| o.vault_id == v.vault_id) {
                            s.apply_vault(v, item);
                        } else {
                            s.list.vaults.borrow_mut().0 = None;
                        }
                        s.files.path.clear();
                        s.files.failed = false;
                        s.files.status = Some(format!(
                            "Added. The file was encrypted on {} before it uploaded.",
                            crate::platform::device_name()
                        ));
                        if s.open.is_some()
                            && !(s.screen == Screen::Attachments && s.selected_id() == Some(item))
                        {
                            s.note = Some(format!("{note_name} is added."));
                        }
                        if usage.is_some() {
                            s.files.usage = usage;
                        }
                    }
                    Err(_) if s.open.is_none() => s.cut_off(CUT_SAVE),
                    Err(words) => {
                        s.show_pulled(pulled);
                        if !s.left_without_item() {
                            let on_page =
                                s.screen == Screen::Attachments && s.selected_id() == Some(item);
                            s.files_fail(words.clone());
                            if s.open.is_some() && !on_page {
                                s.note = Some(words);
                            }
                        }
                    }
                }
            };
            if local {
                Done::Apply(Box::new(land))
            } else {
                Done::Quiet(Box::new(land))
            }
        };
        if local {
            self.spawn(work);
        } else if !self.start_worker(work) {
            self.files_fail("Beebeeb couldn't start that. Try again.".into());
        }
    }

    /// Download one attachment into the Downloads folder.
    pub fn download_attachment(&mut self, att: String, name: String) {
        self.touch();
        if self.busy || self.files.busy() {
            return;
        }
        let (Some(vault), Some(item)) =
            (self.open.as_ref().map(|o| o.vault_id), self.selected_id())
        else {
            return;
        };
        let local = self.is_local();
        let note_name = name.clone();
        self.files.failed = false;
        self.files.downloading = true;
        self.files.status = Some(format!("Downloading {name}…"));
        let session = self.session.clone();
        let work = move || {
            let result = flow::download(&session, vault, item, &att, &name, &flow::downloads_dir());
            let land = move |s: &mut State| {
                s.files.downloading = false;
                match result {
                    Ok(p) => {
                        s.files.failed = false;
                        s.files.status = Some(format!("Saved to {}", p.display()));
                        if s.open.is_some()
                            && !(s.screen == Screen::Attachments && s.selected_id() == Some(item))
                        {
                            s.note = Some(format!("{note_name} is saved."));
                        }
                    }
                    Err(_) if s.open.is_none() => {
                        s.cut_off("The download stopped because Pass locked.")
                    }
                    Err(words) => {
                        let on_page = s.screen == Screen::Attachments && s.selected_id() == Some(item);
                        s.files_fail(words.clone());
                        if s.open.is_some() && !on_page {
                            s.note = Some(words);
                        }
                    }
                }
            };
            if local {
                Done::Apply(Box::new(land))
            } else {
                Done::Quiet(Box::new(land))
            }
        };
        if local {
            self.spawn(work);
        } else if !self.start_worker(work) {
            self.files_fail("Beebeeb couldn't start that. Try again.".into());
        }
    }

    /// Remove only opens the question, like deleting an item; the button inside it removes (`remove_confirmed`).
    pub fn remove_attachment(&mut self, att: String) {
        self.touch();
        if self.busy || self.entry_shown() || self.writable().is_none() {
            return;
        }
        self.files.confirm = Some(att);
    }

    /// The name of the file the open question is about, while that file is still on the item on screen.
    pub fn remove_question(&self) -> Option<&str> {
        let ask = self.files.confirm.as_ref()?;
        if self.screen != Screen::Attachments || self.quick {
            return None;
        }
        let files = &self.shown_item()?.attachments;
        files.iter().find(|a| a.id == *ask).map(|a| a.name.as_str())
    }

    /// "Keep it", or Escape.
    pub fn remove_keep(&mut self) {
        self.touch();
        self.files.confirm = None;
    }

    /// The button inside the question: the file goes for good.
    pub fn remove_confirmed(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        let there = self.remove_question().is_some() && !self.entry_shown();
        let Some(att) = self.files.confirm.take().filter(|_| there) else {
            return;
        };
        let (Some(vault), Some(item)) = (self.writable(), self.selected_id()) else {
            return;
        };
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || {
            let result = flow::delete_attachment(&session, &dir, vault, item, &att);
            let usage = result.is_ok().then(|| flow::usage(&session).ok()).flatten();
            let pulled = result
                .is_err()
                .then(|| flow::after_failure(&session, vault))
                .flatten();
            Done::Apply(Box::new(move |s: &mut State| match result {
                Ok(v) => {
                    s.apply_vault(v, item);
                    s.files.failed = false;
                    s.files.status = Some("Removed.".into());
                    if usage.is_some() {
                        s.files.usage = usage;
                    }
                }
                Err(words) => {
                    s.show_pulled(pulled);
                    if !s.left_without_item() {
                        s.files_fail(words);
                    }
                }
            }))
        });
    }

    /// Replace the open vault with what a job about `item` brought back. An item that was picked while the job ran stays
    /// selected.
    pub(super) fn apply_vault(&mut self, vault: OpenVault, item: Uuid) {
        if self.open.is_none() {
            return;
        }
        let picked = self.selected_id().unwrap_or(item);
        self.open = Some(vault);
        self.keep_vault();
        self.list.menu = None;
        self.selected = self.place_of(picked);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::Net;
    use crate::net::fake::Server;
    use beebeeb_core::recovery::generate_recovery_phrase;
    use beebeeb_pass::model::{Item, ItemType};
    use uuid::Uuid;
    use zeroize::Zeroizing;

    fn settle_upload(s: &mut State) {
        for _ in 0..1200 {
            s.drain();
            if !s.files.busy() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("the upload never finished");
    }

    #[test]
    fn the_result_shows_after_leaving_the_page() {
        let server = Server::default();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let dir = std::env::temp_dir().join(format!("bbpass-files-{}", Uuid::new_v4()));
        let mut s = State::with(dir.clone(), Net::new(server), "http://test/api".into(), false);
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "you@example.com".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::Recovery;
        s.phrase.text = phrase;
        s.submit_recovery();
        for _ in 0..1200 {
            if !s.busy {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            s.drain();
        }
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        let vault = s.open.as_ref().unwrap().vault_id;
        let item = Uuid::new_v4();
        s.open = Some(
            flow::save(&s.session, &s.dir, vault, item, Item::new(ItemType::Note, "Note", 1))
                .unwrap(),
        );
        s.selected = s.place_of(item);
        let file = dir.join("note.txt");
        std::fs::write(&file, b"hello").unwrap();
        s.open_attachments();
        assert_eq!(s.screen, Screen::Attachments);
        s.files.path.replace_text(file.to_string_lossy().into_owned());
        s.add_attachment();
        s.close_attachments();
        assert_eq!(s.screen, Screen::Vault);
        settle_upload(&mut s);
        assert_eq!(s.note.as_deref(), Some("note.txt is added."));
        let it = s
            .open
            .as_ref()
            .unwrap()
            .items
            .iter()
            .find(|(i, _)| *i == item)
            .unwrap()
            .1
            .clone();
        assert_eq!(it.attachments.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
