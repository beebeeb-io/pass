//! An install or update that stops half way goes back: the files, the registry and the shortcuts as they were.

use std::fs;
use std::io;
use std::path::Path;

use super::{R, fail, in_use, io_fail, registry, remove};
use crate::plan::*;
use crate::swap::{self, Swap};

/// Dropped without `keep`, it puts everything back, also when the work panicked.
#[derive(Default)]
pub(super) struct Undo {
    was: Vec<Was>,
    // Dropped after `was` is put back.
    files: Swap,
    keep: bool,
}

enum Was {
    /// A shortcut; None: there was none.
    File {
        path: String,
        bytes: Option<Vec<u8>>,
    },
    Value {
        key: String,
        name: String,
        raw: Option<registry::Raw>,
    },
    NoKey {
        key: String,
    },
}

impl Undo {
    /// Writes every file of the plan beside the old one, then puts them in place together.
    pub fn files(&mut self, plan: &[Action]) -> R<()> {
        let writes = || {
            plan.iter().filter_map(|a| match a {
                Action::WriteFile { path, content } => Some((a, path, content)),
                _ => None,
            })
        };
        if let Some(dir) = writes().next().and_then(|(_, p, _)| Path::new(p).parent()) {
            fs::create_dir_all(dir).map_err(|e| io_fail(&writes().next().unwrap().1, e))?;
            swap::put_back(dir, OUR_FILES);
            remove::old_files(dir, false);
        }
        for (a, path, content) in writes() {
            if matches!(content, Content::SelfExe) && is_me(path) {
                continue;
            }
            self.files
                .add(Path::new(path), |new| write(new, content))
                .map_err(|e| io_fail(path, e).during(a))?;
        }
        // Somebody opened Pass while the files were written.
        if writes().any(|(_, path, _)| path.ends_with(&format!(r"\{APP_FILE}")) && in_use(path)) {
            return Err(fail(2, super::RUNNING));
        }
        self.files
            .place()
            .map_err(|(path, e)| fail(1, format!("{}: {e}", path.display())))
    }

    /// Remembers what `a` is about to change.
    pub fn note(&mut self, a: &Action) {
        match a {
            Action::RegSet { key, name, .. } => {
                if !registry::there(key) {
                    self.was.push(Was::NoKey { key: key.clone() });
                } else {
                    self.was.push(Was::Value {
                        key: key.clone(),
                        name: name.clone(),
                        raw: registry::read(key, name),
                    });
                }
            }
            Action::Shortcut { path, .. } | Action::RemoveFile { path } => {
                let bytes = match fs::read(path) {
                    Ok(bytes) => Some(bytes),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                    // It is there and can't be read: better left as it is than removed.
                    Err(_) => return,
                };
                self.was.push(Was::File {
                    path: path.clone(),
                    bytes,
                });
            }
            _ => {}
        }
    }

    pub fn keep(&mut self) {
        self.keep = true;
        self.files.keep();
    }
}

impl Drop for Undo {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        for was in self.was.iter().rev() {
            match was {
                Was::File { path, bytes } => {
                    let _ = match bytes {
                        Some(bytes) => fs::write(path, bytes),
                        None => fs::remove_file(path),
                    };
                }
                Was::Value { key, name, raw } => match raw {
                    Some(raw) => {
                        let _ = registry::set(key, name, raw);
                    }
                    None => registry::remove_value(key, name),
                },
                Was::NoKey { key } => {
                    let _ = registry::remove(key);
                }
            }
        }
    }
}

fn is_me(path: &str) -> bool {
    std::env::current_exe().is_ok_and(|me| me.to_string_lossy().eq_ignore_ascii_case(path))
}

fn write(new: &Path, content: &Content) -> io::Result<()> {
    match content {
        Content::Text(t) => fs::write(new, t),
        Content::Payload(name) => {
            let (_, bytes) = crate::PAYLOAD
                .iter()
                .find(|(n, _)| n == name)
                .ok_or_else(|| io::Error::other(format!("payload lacks {name}")))?;
            fs::write(new, bytes)
        }
        Content::SelfExe => fs::copy(std::env::current_exe()?, new).map(|_| ()),
    }
}
