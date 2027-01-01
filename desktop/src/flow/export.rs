//! The export jobs.

#[allow(unused_imports)]
use super::*;
use crate::app::ExportKind;
use crate::flow::key_entry::{self, KeyFail, Proof};
use crate::net::block_on;
use beebeeb_pass::entry_guard::{CONFIRM_REQUIRED, check_export, is_protected};

/// How an export ended: a sentence for the person, and the vault as it stands.
pub struct Exported {
    pub note: String,
    pub vault: Result<OpenVault, Fail>,
    /// The account (or vault) password asked for the key entry was refused: the words for under its field.
    pub refused: Option<String>,
    /// Names of the attachments that could not be fetched; empty when every file is in the export.
    pub missing: Vec<String>,
}

/// "a.pdf could not be fetched." / "a.pdf and b.png could not be fetched." / "a, b and c could …" /
/// "a, b, c and 4 more could not be fetched."
pub fn missing_files(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => format!("{a} could not be fetched."),
        [a, b] => format!("{a} and {b} could not be fetched."),
        [a, b, c] => format!("{a}, {b} and {c} could not be fetched."),
        [a, b, c, rest @ ..] => format!("{a}, {b}, {c} and {} more could not be fetched.", rest.len()),
    }
}

/// Build the export for `vault` and write it to `path`. `secret` is the file password (encrypted) or the account
/// password (CSV, confirmed with the server first). `account` is the account (offline: vault) password, needed
/// for an encrypted export of a vault that holds the key entry. The file is written whole or not at all.
#[allow(clippy::too_many_arguments)]
pub fn export(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    kind: ExportKind,
    secret: &str,
    path: &Path,
    bag: Option<&Keybag>,
    account: Option<Zeroizing<String>>,
) -> Exported {
    // Offline: the account password opens reads for an hour before anything else is asked.
    let offline = lock(s).pass_state() == Some(beebeeb_pass::access::PassState::Offline);
    let mut offline_token: Option<String> = None;
    let mut offline_err: Option<PassError> = None;
    if offline {
        let typed = match kind {
            ExportKind::Encrypted => account.as_ref().map(|p| p.as_str().to_string()),
            ExportKind::Csv => Some(secret.to_string()),
        };
        match typed.map(|p| crate::flow::open_reads(s, &p)) {
            Some(Ok(token)) => {
                if kind == ExportKind::Csv {
                    offline_token = Some(token);
                }
            }
            Some(Err(e)) if kind == ExportKind::Encrypted
                && matches!(&e, PassError::Auth(c) if c == "invalid_credentials") =>
            {
                return Exported {
                    note: "Nothing was exported.".into(),
                    vault: Err(Fail::Failed),
                    refused: Some("Incorrect password. Nothing was exported.".to_string()),
                    missing: Vec::new(),
                };
            }
            Some(Err(e)) => offline_err = Some(e),
            None => offline_err = Some(PassError::Format("no password".into())),
        }
    }
    // The key entry goes into an encrypted file only for a password given now.
    let entry = if kind == ExportKind::Encrypted {
        lock(s).full_items(&vault).map(|items| {
            items
                .into_iter()
                .find(|(_, i)| is_protected(i))
                .map(|(id, _)| id)
        })
    } else {
        Ok(None)
    };
    let mut confirmed = None;
    if offline_err.is_none() && let (Ok(Some(id)), Some(password)) = (&entry, account) {
        // A weak file password is refused before the password is checked.
        if beebeeb_pass::export::check_file_password(secret).is_ok() {
            match key_entry::confirm(s, dir, bag, Proof::Password(password), *id) {
                Ok(c) => confirmed = Some(c),
                Err(f) => {
                    let words = match f {
                        KeyFail::Wrong => "Incorrect password. Nothing was exported.".to_string(),
                        KeyFail::Other(words) => words,
                        KeyFail::Cancelled => "Nothing was exported.".to_string(),
                    };
                    return Exported {
                        note: "Nothing was exported.".into(),
                        // Nothing changed; the screen keeps the vault it has.
                        vault: Err(Fail::Failed),
                        refused: Some(words),
                        missing: Vec::new(),
                    };
                }
            }
        }
    }
    let mut guard = lock(s);
    let sess = &mut *guard;
    let gate = match offline_err {
        Some(e) => Err(e),
        None => match &entry {
            Ok(_) if kind == ExportKind::Encrypted => {
                beebeeb_pass::export::check_file_password(secret).and_then(|()| {
                    // The export pulls first, so pull before looking: the entry may be new from another device.
                    if !sess.is_local() && !offline {
                        block_on(sess.sync.pull(&vault))?;
                    }
                    let holds = sess
                        .full_items(&vault)?
                        .iter()
                        .any(|(_, i)| is_protected(i));
                    check_export(holds, confirmed)
                })
            }
            _ => Ok(()),
        },
    };
    let built: Result<(Vec<u8>, Vec<String>), PassError> = if let Err(e) = gate {
        Err(e)
    } else if let Err(e) = entry {
        Err(e)
    } else if sess.is_local() {
        local_export(sess, vault, kind, secret)
    } else {
        match kind {
            ExportKind::Encrypted => block_on(
                beebeeb_pass::export::export_encrypted_report(
                    &sess.auth,
                    &mut sess.sync,
                    &[vault],
                    secret,
                ),
            )
            .map(|r| {
                (
                    r.file,
                    r.missing.into_iter().map(|m| m.file).collect::<Vec<_>>(),
                )
            }),
            ExportKind::Csv => {
                let token = match offline_token.take() {
                    Some(token) => Ok(token),
                    None => block_on(beebeeb_pass::account::step_up_with(
                        sess.auth.driver(),
                        secret,
                    )),
                };
                match token {
                    Ok(token) => block_on(beebeeb_pass::export::export_csv(
                        &sess.auth,
                        &mut sess.sync,
                        &[vault],
                        &token,
                    ))
                    .map(|bytes| (bytes, Vec::new())),
                    Err(e) => Err(e),
                }
            }
        }
    };
    // A failed export says nothing new about the connection: an offline copy stays one.
    let online = built.is_ok() || sess.is_online();
    let left = sess.sync.unread(&vault);
    let (note, missing) = match built {
        Ok((bytes, missing)) => match std::fs::write(path, bytes) {
            Ok(()) => (
                format!(
                    "{}{}",
                    match kind {
                        ExportKind::Encrypted => {
                            "Exported. Keep the file password safe: nothing can open the file without it."
                                .to_string()
                        }
                        ExportKind::Csv => {
                            "Exported as CSV. The file is not encrypted; delete it when you are done."
                                .to_string()
                        }
                    },
                    left_words(left)
                ),
                missing,
            ),
            Err(_) => ("Couldn't write the file. Pick another place.".to_string(), Vec::new()),
        },
        Err(e) => (words(&e, kind).to_string(), Vec::new()),
    };
    Exported {
        note,
        vault: persist(dir, guard.current(online)),
        refused: None,
        missing,
    }
}

/// Local mode: no account, so no step-up and no request. Both files are made from the stored items, never from
/// the screens' copy (which has the key entry blank).
fn local_export(
    sess: &mut crate::session::Session,
    vault: Uuid,
    kind: ExportKind,
    secret: &str,
) -> Result<(Vec<u8>, Vec<String>), PassError> {
    use beebeeb_pass::export as ex;
    let open = sess.view_vault(&vault)?;
    match kind {
        ExportKind::Encrypted => sess
            .with_upgrade_parts(|root, _, client| {
                block_on(ex::export_encrypted_local_report(
                    root.pass_root(),
                    client,
                    &[vault],
                    secret,
                ))
            })
            .ok_or(PassError::Locked)?
            .map(|r| {
                (
                    r.file,
                    r.missing.into_iter().map(|m| m.file).collect::<Vec<_>>(),
                )
            }),
        ExportKind::Csv => {
            let mut out = String::new();
            let mut row = |cells: Vec<String>| {
                let line: Vec<String> = cells
                    .iter()
                    .map(|c| format!("\"{}\"", c.replace('"', "\"\"")))
                    .collect();
                out.push_str(&line.join(","));
                out.push_str("\r\n");
            };
            row(ex::CSV_HEADER.iter().map(|c| c.to_string()).collect());
            let mut items = sess.full_items(&vault)?;
            items.sort_by_key(|(id, item)| (item.created, *id));
            // Plain text: the key entry stays out, as in the account's CSV.
            for (_, item) in items
                .iter()
                .filter(|(_, i)| i.trashed.is_none() && !is_protected(i))
            {
                let field = |names: &[&str]| {
                    names
                        .iter()
                        .find_map(|n| {
                            item.fields
                                .iter()
                                .find(|f| f.name.eq_ignore_ascii_case(n) && !f.value.is_empty())
                        })
                        .map(|f| f.value.as_str())
                        .unwrap_or("")
                };
                let cells = [
                    item.title.clone(),
                    item.item_type.name(),
                    field(&["Username", "User", "Email"]).to_string(),
                    field(&["Password"]).to_string(),
                    item.urls.first().cloned().unwrap_or_default(),
                    item.totp.clone().unwrap_or_default(),
                    item.notes.clone(),
                    item.tags.join(";"),
                    open.name.clone(),
                ];
                // A leading = + - @ tab or CR would run as a formula in a spreadsheet.
                row(cells
                    .into_iter()
                    .map(|c| {
                        if c.starts_with(['=', '+', '-', '@', '\t', '\r']) {
                            format!("'{c}")
                        } else {
                            c
                        }
                    })
                    .collect());
            }
            Ok((out.into_bytes(), Vec::new()))
        }
    }
}

fn words(e: &PassError, kind: ExportKind) -> &'static str {
    if e.plan_refusal().is_some() {
        Fail::PlanEnded.words()
    } else if matches!(e, PassError::Auth(c) if c == CONFIRM_REQUIRED) {
        "Nothing was exported. This vault now holds the Beebeeb Pass entry: enter your password and export again."
    } else if is_offline(e) {
        "Beebeeb can't be reached. Check your connection."
    } else if kind == ExportKind::Csv
        && matches!(e, PassError::Auth(c) if c == "invalid_credentials")
    {
        "That password isn't right."
    } else {
        "Couldn't export. Try again."
    }
}

/// What an export says of items this version can't read.
fn left_words(n: usize) -> String {
    match n {
        0 => String::new(),
        1 => " 1 item needs a newer version of Pass and is not in this file as it is now. Update Pass and export again before you delete anything.".into(),
        n => format!(" {n} items need a newer version of Pass and are not in this file as they are now. Update Pass and export again before you delete anything."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_sentences_and_never_echo_data() {
        let wrong = PassError::Auth("invalid_credentials".into());
        assert_eq!(words(&wrong, ExportKind::Csv), "That password isn't right.");
        assert_eq!(
            words(&wrong, ExportKind::Encrypted),
            "Couldn't export. Try again."
        );
        assert_eq!(
            words(&PassError::Format("secret-text".into()), ExportKind::Csv),
            "Couldn't export. Try again."
        );
    }
}
