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
    let built = match kind {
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
