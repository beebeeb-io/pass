//! The export jobs.

#[allow(unused_imports)]
use super::*;
use crate::app::ExportKind;
use crate::net::block_on;

/// How an export ended: a sentence for the person, and the vault as it stands.
pub struct Exported {
    pub note: String,
    pub vault: Result<OpenVault, Fail>,
}

/// Build the export for `vault` and write it to `path`. `secret` is the file password (encrypted) or the account
/// password (CSV, confirmed with the server first). The file is written whole or not at all.
pub fn export(
    s: &Shared,
    dir: &Path,
    vault: Uuid,
    kind: ExportKind,
    secret: &str,
    path: &Path,
) -> Exported {
    let mut guard = lock(s);
    let sess = &mut *guard;
    let built = if sess.is_local() {
        local_export(sess, vault, kind, secret)
    } else {
        match kind {
            ExportKind::Encrypted => block_on(beebeeb_pass::export::export_encrypted(
                &sess.auth,
                &mut sess.sync,
                &[vault],
                secret,
            )),
            ExportKind::Csv => match block_on(beebeeb_pass::account::step_up_with(
                sess.auth.driver(),
                secret,
            )) {
                Ok(token) => block_on(beebeeb_pass::export::export_csv(
                    &sess.auth,
                    &mut sess.sync,
                    &[vault],
                    &token,
                )),
                Err(e) => Err(e),
            },
        }
    };
    let note = match built {
        Ok(bytes) => match std::fs::write(path, bytes) {
            Ok(()) => match kind {
                ExportKind::Encrypted => {
                    "Exported. Keep the file password safe: nothing can open the file without it."
                        .to_string()
                }
                ExportKind::Csv => {
                    "Exported as CSV. The file is not encrypted; delete it when you are done."
                        .to_string()
                }
            },
            Err(_) => "Couldn't write the file. Pick another place.".to_string(),
        },
        Err(e) => words(&e, kind).to_string(),
    };
    Exported {
        note,
        vault: persist(dir, guard.current(true)),
    }
}

/// Local mode: the unlocked vault is the proof, so no step-up and no request. Reads the open vault in memory.
fn local_export(
    sess: &mut crate::session::Session,
    vault: Uuid,
    kind: ExportKind,
    secret: &str,
) -> Result<Vec<u8>, PassError> {
    use beebeeb_pass::export as ex;
    if kind == ExportKind::Encrypted {
        ex::check_file_password(secret)?;
    }
    let (open, _) = sess.current(true)?;
    if open.vault_id != vault {
        return Err(PassError::UnknownVault(vault));
    }
    let mut items = open.items.clone();
    items.sort_by_key(|(id, item)| (item.created, *id));
    match kind {
        ExportKind::Encrypted => {
            let doc = [(open.vault_id, open.name.as_str(), "", items.as_slice())];
            let mut out = ex::ArchiveWriter::new(secret, &ex::document(&doc)?)?;
            for (item_id, item) in &items {
                for (n, att) in item.attachments.iter().enumerate() {
                    let bytes = block_on(beebeeb_pass::attach::download(
                        &mut sess.sync,
                        &open.vault_id,
                        item_id,
                        &att.id,
                    ))?;
                    out.attachment(item_id, n, &bytes)?;
                }
            }
            out.finish()
        }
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
            for (_, item) in items.iter().filter(|(_, i)| i.trashed.is_none()) {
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
            Ok(out.into_bytes())
        }
    }
}

fn words(e: &PassError, kind: ExportKind) -> &'static str {
    if is_offline(e) {
        "Beebeeb can't be reached. Check your connection."
    } else if kind == ExportKind::Csv
        && matches!(e, PassError::Auth(c) if c == "invalid_credentials")
    {
        "That password isn't right."
    } else {
        "Couldn't export. Try again."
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
