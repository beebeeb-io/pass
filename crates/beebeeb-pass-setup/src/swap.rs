//! New program files are written beside the old ones and take their place together, or not at all. A program that
//! still runs can't be written over on Windows, but it can be renamed: that is what makes room for the new one.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Files on their way in. Dropped without `keep`, everything goes back to how it was.
#[derive(Default)]
pub struct Swap {
    files: Vec<Incoming>,
    keep: bool,
}

struct Incoming {
    path: PathBuf,
    /// `<path>.new`, until `place` gives it the name.
    new: PathBuf,
    /// `<path>.old`, once the file that was there has made room.
    old: Option<PathBuf>,
    placed: bool,
}

impl Swap {
    /// Has `write` make the new file beside `path`.
    pub fn add(
        &mut self,
        path: &Path,
        write: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        let new = free_name(path, ".new");
        self.files.push(Incoming {
            path: path.to_path_buf(),
            new: new.clone(),
            old: None,
            placed: false,
        });
        write(&new)
    }

    /// Puts every new file in place. The error names the file it stopped at.
    pub fn place(&mut self) -> Result<(), (PathBuf, io::Error)> {
        for f in &mut self.files {
            let stopped = |e| (f.path.clone(), e);
            if there(&f.path) {
                let old = free_name(&f.path, ".old");
                rename(&f.path, &old).map_err(stopped)?;
                f.old = Some(old);
            }
            rename(&f.new, &f.path).map_err(stopped)?;
            f.placed = true;
        }
        Ok(())
    }

    /// The new files stay.
    pub fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for Swap {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        for f in self.files.iter().rev() {
            // By renaming, because a browser may have started the new file already.
            if f.placed {
                let _ = rename(&f.path, &f.new);
            }
            if let Some(old) = &f.old {
                let _ = rename(old, &f.path);
            }
            let _ = fs::remove_file(&f.new);
        }
        // A folder that was made for a first install goes too; one with files in it stays.
        if let Some(dir) = self.files.first().and_then(|f| f.path.parent()) {
            let _ = fs::remove_dir(dir);
        }
    }
}

/// A setup that was cut off (the power went out) can leave a program without its name: gives it back.
pub fn put_back(dir: &Path, names: &[&str]) {
    for path in names.iter().map(|n| dir.join(n)) {
        let old = with_end(&path, ".old");
        if !there(&path) && there(&old) {
            let _ = rename(&old, &path);
        }
    }
}

/// The `.old` and `.new` files of `names` that an earlier setup left in `dir`.
pub fn leftovers(dir: &Path, names: &[&str]) -> Vec<PathBuf> {
    let Ok(all) = fs::read_dir(dir) else {
        return Vec::new();
    };
    all.flatten()
        .filter(|e| {
            let file = e.file_name();
            let file = file.to_string_lossy();
            names.iter().any(|n| {
                file.strip_prefix(n)
                    .and_then(|end| end.strip_prefix(".old").or(end.strip_prefix(".new")))
                    .is_some_and(|number| number.bytes().all(|b| b.is_ascii_digit()))
            })
        })
        .map(|e| e.path())
        .collect()
}

fn there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn with_end(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    name.into()
}

/// `<path><end>`, or with a number behind it while an earlier one is still in use.
fn free_name(path: &Path, end: &str) -> PathBuf {
    let mut name = with_end(path, end);
    let mut n = 1;
    while there(&name) && fs::remove_file(&name).is_err() {
        name = with_end(path, &format!("{end}{n}"));
        n += 1;
    }
    name
}

/// A virus scanner holds a file it has just seen for a moment: tries for a second.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    const SHARING_VIOLATION: i32 = 32;
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(e)
                if cfg!(windows)
                    && tries < 10
                    && (e.kind() == io::ErrorKind::PermissionDenied
                        || e.raw_os_error() == Some(SHARING_VIOLATION)) =>
            {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bb-swap-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn files(dir: &Path) -> Vec<(String, String)> {
        let mut all: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| {
                (
                    e.file_name().to_string_lossy().into_owned(),
                    fs::read_to_string(e.path()).unwrap(),
                )
            })
            .collect();
        all.sort();
        all
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    #[test]
    fn new_files_take_the_names_together() {
        let dir = folder("ok");
        fs::write(dir.join("a.exe"), "1").unwrap();
        let mut s = Swap::default();
        for name in ["a.exe", "b.exe"] {
            s.add(&dir.join(name), |p| fs::write(p, "2")).unwrap();
        }
        assert_eq!(fs::read_to_string(dir.join("a.exe")).unwrap(), "1");
        s.place().unwrap();
        s.keep();
        drop(s);
        assert_eq!(
            files(&dir),
            [
                pair("a.exe", "2"),
                pair("a.exe.old", "1"),
                pair("b.exe", "2")
            ]
        );
        assert_eq!(
            leftovers(&dir, &["a.exe", "b.exe"]),
            [dir.join("a.exe.old")]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_stop_half_way_brings_everything_back() {
        let dir = folder("back");
        fs::write(dir.join("a.exe"), "1").unwrap();
        fs::write(dir.join("b.exe"), "1").unwrap();
        let before = files(&dir);

        // The second file can't be written.
        let mut s = Swap::default();
        s.add(&dir.join("a.exe"), |p| fs::write(p, "2")).unwrap();
        assert!(
            s.add(&dir.join("b.exe"), |_| Err(io::Error::other("full")))
                .is_err()
        );
        drop(s);
        assert_eq!(files(&dir), before);

        // The second file can't be put in place: its new one is gone.
        let mut s = Swap::default();
        s.add(&dir.join("a.exe"), |p| fs::write(p, "2")).unwrap();
        s.add(&dir.join("b.exe"), |_| Ok(())).unwrap();
        assert_eq!(s.place().unwrap_err().0, dir.join("b.exe"));
        drop(s);
        assert_eq!(files(&dir), before);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_first_install_that_stops_leaves_nothing() {
        let dir = folder("first");
        let mut s = Swap::default();
        s.add(&dir.join("a.exe"), |p| fs::write(p, "2")).unwrap();
        s.place().unwrap();
        drop(s);
        assert!(!dir.exists());
    }

    #[test]
    fn leftovers_are_only_ours() {
        let dir = folder("left");
        for name in [
            "a.exe",
            "a.exe.old1",
            "a.exe.new",
            "a.exe.older",
            "mine.old",
        ] {
            fs::write(dir.join(name), "").unwrap();
        }
        let mut found = leftovers(&dir, &["a.exe"]);
        found.sort();
        assert_eq!(found, [dir.join("a.exe.new"), dir.join("a.exe.old1")]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_program_without_its_name_gets_it_back() {
        let dir = folder("cut");
        fs::write(dir.join("a.exe.old"), "1").unwrap();
        put_back(&dir, &["a.exe"]);
        assert_eq!(files(&dir), [pair("a.exe", "1")]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
