//! The attachments area of the window state: add, download and remove files on the selected item.
//! The path to add is typed (no file dialog in Rune yet), like the importer's.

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
    pub progress: Arc<(AtomicU32, AtomicU32)>,
    /// The attachment whose remove button was pressed once.
    pub confirm: Option<String>,
}

impl Files {
    pub fn clear(&mut self) {
        *self = Files::default();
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
    /// Show the attachments of the selected item, and fetch the storage meter.
    pub fn open_attachments(&mut self) {
        self.touch();
        if self.selected_id().is_none() {
            return;
        }
        self.files.clear();
        self.screen = Screen::Attachments;
        if self.busy || !self.open.as_ref().is_some_and(|o| o.online) {
            return;
        }
        let session = self.session.clone();
        self.spawn(move || {
            let usage = flow::usage(&session);
            Done::Apply(Box::new(move |s: &mut State| match usage {
                Ok(u) => s.files.usage = Some(u),
                Err(words) => s.files_fail(words),
            }))
        });
    }

    pub fn close_attachments(&mut self) {
        self.touch();
        self.files.clear();
        self.screen = Screen::Vault;
    }

    fn files_fail(&mut self, words: String) {
        self.files.failed = true;
        self.files.status = Some(words);
        self.files.uploading = false;
        self.files.confirm = None;
    }

    /// Encrypt the file at the typed path and upload it.
    pub fn add_attachment(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        let path = self.files.path.text.trim().trim_matches('"').to_string();
        if path.is_empty() {
            return self.files_fail("Type the path of the file to add.".into());
        }
        let (Some(vault), Some(item)) = (self.writable(), self.selected_id()) else {
            return;
        };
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
        self.spawn(move || {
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
            Done::Apply(Box::new(move |s: &mut State| {
                s.files.uploading = false;
                match result {
                    Ok(v) => {
                        s.apply_vault(v, item);
                        s.files.path.clear();
                        s.files.failed = false;
                        s.files.status = Some(format!(
                            "Added. The file was encrypted on {} before it uploaded.",
                            crate::platform::device_name()
                        ));
                        if usage.is_some() {
                            s.files.usage = usage;
                        }
                    }
                    Err(words) => s.files_fail(words),
                }
            }))
        });
    }

    /// Download one attachment into the Downloads folder.
    pub fn download_attachment(&mut self, att: String, name: String) {
        self.touch();
        if self.busy {
            return;
        }
        let (Some(vault), Some(item)) =
            (self.open.as_ref().map(|o| o.vault_id), self.selected_id())
        else {
            return;
        };
        self.files.failed = false;
        self.files.status = Some(format!("Downloading {name}…"));
        let session = self.session.clone();
        self.spawn(move || {
            let result = flow::download(&session, vault, item, &att, &name, &flow::downloads_dir());
            Done::Apply(Box::new(move |s: &mut State| match result {
                Ok(p) => {
                    s.files.failed = false;
                    s.files.status = Some(format!("Saved to {}", p.display()));
                }
                Err(words) => s.files_fail(words),
            }))
        });
    }

    /// Remove asks twice, like deleting an item.
    pub fn remove_attachment(&mut self, att: String) {
        self.touch();
        if self.busy {
            return;
        }
        if self.files.confirm.as_deref() != Some(att.as_str()) {
            self.files.confirm = Some(att);
            return;
        }
        let (Some(vault), Some(item)) = (self.writable(), self.selected_id()) else {
            return;
        };
        self.files.confirm = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || {
            let result = flow::delete_attachment(&session, &dir, vault, item, &att);
            let usage = result.is_ok().then(|| flow::usage(&session).ok()).flatten();
            Done::Apply(Box::new(move |s: &mut State| match result {
                Ok(v) => {
                    s.apply_vault(v, item);
                    s.files.failed = false;
                    s.files.status = Some("Removed.".into());
                    if usage.is_some() {
                        s.files.usage = usage;
                    }
                }
                Err(words) => s.files_fail(words),
            }))
        });
    }

    /// Replace the open vault with what a job brought back, keeping `item` selected.
    pub(super) fn apply_vault(&mut self, vault: OpenVault, item: Uuid) {
        if self.open.is_none() {
            return;
        }
        self.selected = vault.items.iter().position(|(i, _)| *i == item);
        self.open = Some(vault);
    }
}
