//! The backup screens: back up the offline vault to a folder, or restore a backup from Welcome.

#[allow(unused_imports)]
use super::*;
use crate::app::account::ago;

#[cfg(target_os = "macos")]
const FOLDER_HINT: &str = "/Users/you/Documents/Beebeeb Pass backups";
#[cfg(not(target_os = "macos"))]
const FOLDER_HINT: &str = "C:\\Users\\you\\Documents\\Beebeeb Pass backups";
#[cfg(target_os = "macos")]
const FILE_HINT: &str = "/Users/you/Documents/Beebeeb Pass backup.bbpass-backup";
#[cfg(not(target_os = "macos"))]
const FILE_HINT: &str = "C:\\Users\\you\\Documents\\Beebeeb Pass backup.bbpass-backup";

pub(super) fn view(s: &State, t: &Theme) -> El {
    auth_card(
        t,
        if s.is_local() {
            manage(s, t)
        } else {
            restore(s, t)
        },
    )
}

fn lede(key: &str, words: &str, t: &Theme) -> El {
    label(key, words, type_::BODY, t.text_secondary).wrap()
}

fn problem_line(s: &State, t: &Theme) -> El {
    match s.problem {
        Some(words) => label("backup-problem", words, type_::STATUS, t.text).wrap(),
        None => el(),
    }
}

/// "Last backup: 3 hours ago" or "No backup yet".
fn last_words(last_ms: Option<i64>, now_ms: i64) -> String {
    match last_ms {
        Some(ms) if ms > 0 => format!("Last backup: {}", ago(now_ms, ms)),
        _ => "No backup yet".to_string(),
    }
}

fn manage(s: &State, t: &Theme) -> El {
    let prefs = s.backup.prefs(&s.dir);
    let hint = prefs
        .folder
        .clone()
        .unwrap_or_else(|| prefs.folder_or_default().to_string_lossy().into_owned());
    let hint = if hint.is_empty() {
        FOLDER_HINT.to_string()
    } else {
        hint
    };
    let mut folder = row().gap(8.0).items_end().child(
        input_submit(
            "backup-folder",
            "Folder",
            &hint,
            &s.backup.folder,
            t,
            |s: &mut State| &mut s.backup.folder,
            |s: &mut State, _| s.backup_now(),
        )
        .grow(1.0),
    );
    // The folder panel is the Mac's; elsewhere the field has the whole row.
    if cfg!(target_os = "macos") {
        folder = folder.child(
            outline("backup-browse", "Choose…", t)
                .on_press(|s: &mut State| s.browse_backup_folder()),
        );
    }
    let mut c = col()
        .gap(12.0)
        .child(label("backup-title", "Backups", H1, t.text))
        .child(lede(
            "backup-lede",
            &format!(
                "Your offline vault exists only on {}. A backup is one encrypted file; it opens with your vault password or master key. Pass keeps the newest 7 in this folder and backs up when you lock, at most once a day.",
                crate::platform::device_name()
            ),
            t,
        ))
        .child(folder)
        .child(
            primary(
                "backup-now",
                if s.busy { "Working…" } else { "Back up now" },
                t,
            )
            .on_press(|s: &mut State| s.backup_now()),
        )
        .child(label(
            "backup-last",
            &last_words(prefs.last_ms, crate::app::now_ms()),
            type_::BODY,
            t.text_secondary,
        ));
    if let Some(note) = &s.backup.note {
        c = c.child(label("backup-note", note, type_::STATUS, t.text_secondary).wrap());
    }
    c.child(problem_line(s, t))
        .child(outline("backup-back", "Back", t).on_press(|s: &mut State| s.backup_back()))
}

fn restore(s: &State, t: &Theme) -> El {
    let b = &s.backup;
    let mut c = col()
        .gap(12.0)
        .child(label("backup-title", "Open a backup", H1, t.text))
        .child(lede(
            "backup-lede",
            &format!(
                "Choose a Beebeeb Pass backup file. It is read on {} and nothing is sent anywhere.",
                crate::platform::device_name()
            ),
            t,
        ))
        .child(
            row()
                .gap(8.0)
                .items_end()
                .child(
                    input_submit(
                        "backup-file",
                        "Backup file",
                        FILE_HINT,
                        &b.file,
                        t,
                        |s: &mut State| &mut s.backup.file,
                        |s: &mut State, _| s.peek_backup(),
                    )
                    .grow(1.0),
                )
                .child(
                    outline("backup-choose", "Choose file…", t)
                        .on_press(|s: &mut State| s.browse_backup_file()),
                ),
        );
    if b.info.is_none() {
        c = c.child(
            primary("backup-peek", "Check file", t).on_press(|s: &mut State| s.peek_backup()),
        );
    }
    if let Some(info) = &b.info {
        c = c
            .child(label(
                "backup-counts",
                &format!(
                    "{} item{}, {} attachment{}",
                    info.items,
                    if info.items == 1 { "" } else { "s" },
                    info.attachments,
                    if info.attachments == 1 { "" } else { "s" }
                ),
                type_::BODY_SEMI,
                t.text,
            ))
            .child(if b.use_phrase {
                input_submit(
                    "backup-phrase",
                    "Master key",
                    "12 words, separated by spaces",
                    &b.phrase,
                    t,
                    |s: &mut State| &mut s.backup.phrase,
                    |s: &mut State, _| s.restore_backup(),
                )
            } else {
                input_submit(
                    "backup-password",
                    "Vault password",
                    "The password of this vault",
                    &b.password,
                    t,
                    |s: &mut State| &mut s.backup.password,
                    |s: &mut State, _| s.restore_backup(),
                )
            })
            .child(
                primary(
                    "backup-restore",
                    if s.busy { "Working…" } else { "Restore" },
                    t,
                )
                .on_press(|s: &mut State| s.restore_backup()),
            )
            .child(
                outline(
                    "backup-switch",
                    if b.use_phrase {
                        "Use my vault password"
                    } else {
                        "Use my master key instead"
                    },
                    t,
                )
                .on_press(|s: &mut State| s.toggle_backup_phrase()),
            );
    }
    c.child(problem_line(s, t))
        .child(outline("backup-back", "Back", t).on_press(|s: &mut State| s.backup_back()))
}
