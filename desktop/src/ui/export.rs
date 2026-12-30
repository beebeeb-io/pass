//! The export area of the screens.

#[allow(unused_imports)]
use super::*;
use crate::app::ExportKind;

/// The account (or vault) password: the box of the file password above it, without the eye.
fn account_field(key: &str, name: &str, s: &State, t: &Theme) -> El {
    super::local::icon_field_h(
        28.0,
        (key, name, "Confirm it is you"),
        &s.data.account_password,
        t,
        |s: &mut State| &mut s.data.account_password,
        |s: &mut State, _| s.run_export(),
        None,
    )
}

/// How strong the file password is, by what the export accepts: only a full bar is.
fn meter(password: &str, t: &Theme) -> El {
    let score = beebeeb_pass::health::strength(password).score;
    let (level, lit, words) = match score {
        _ if password.is_empty() => (0, t.separator, ""),
        s if s >= beebeeb_pass::export::MIN_FILE_PASSWORD_SCORE => (4, t.green, "Strong"),
        0 | 1 => (1, t.red, "Too easy to guess"),
        s => (usize::from(s), t.text_tertiary, "Too easy to guess"),
    };
    super::local::strength_bar("exp-meter", level, lit, words, t)
}

pub(super) fn view(s: &State, t: &Theme) -> El {
    let d = &s.data;
    let csv = d.export_kind == ExportKind::Csv;
    // A body of the page column, like Attachments: without the width it would be 0 wide.
    let mut body = pane_frame(t)
        .key("export-page")
        .w_full()
        .child(label("exp-title", "Export", type_::TITLE, t.text))
        .child(label(
            "exp-lede",
            &format!(
                "Save {} to a file on {}. Choose the encrypted file to keep a copy you can import again, or CSV to move to another app.",
                s.open.as_ref().map_or("this vault", |o| o.name.as_str()),
                crate::platform::device_name()
            ),
            type_::BODY,
            t.text_secondary,
        ).wrap())
        .child(
            row()
                .gap(8.0)
                .child(
                    toggle("exp-enc", "Encrypted file", !csv, t)
                        .on_press(|s: &mut State| s.set_export_kind(ExportKind::Encrypted)),
                )
                .child(
                    toggle("exp-csv", "CSV", csv, t)
                        .on_press(|s: &mut State| s.set_export_kind(ExportKind::Csv)),
                ),
        );
    body = if csv {
        let warned = body.child(label(
            "exp-warn",
            "A CSV file is not encrypted: anyone who gets it can read your passwords. It leaves out custom fields, passkeys and attachments.",
            type_::BODY,
            crate::tokens::red_text(t.dark),
        ).wrap());
        // No account in local mode: the unlocked vault is the proof, so nothing to confirm.
        if s.is_local() {
            warned
        } else {
            warned.child(account_field("exp-account", "Your Beebeeb password", s, t))
        }
    } else {
        body.child(label(
            "exp-hint",
            "Everything is in the file, attachments too, protected by a password you choose now. We can't recover it.",
            type_::BODY,
            t.text_secondary,
        ).wrap())
        .child(
            col()
                .gap(6.0)
                .child(super::import::file_password_field("exp", "Choose a password for the file", s, &d.file_password, t, |s: &mut State| &mut s.data.file_password, |s: &mut State, _| s.run_export()))
                .child(meter(&d.file_password.text, t)),
        )
    };
    if s.export_asks_password() {
        let name = if s.is_local() {
            "Your vault password"
        } else {
            "Your account password"
        };
        body = body.child(account_field("exp-owner", name, s, t));
        // Why it is asked; a refused password takes its place.
        body = body.child(match &d.account_problem {
            Some(words) => label(
                "exp-owner-problem",
                words,
                type_::STATUS,
                crate::tokens::red_text(t.dark),
            )
            .wrap(),
            None => label(
                "exp-owner-why",
                if s.is_local() {
                    "We ask because this file includes your master key."
                } else {
                    "We ask again because an export contains everything."
                },
                type_::CAPTION,
                t.text_secondary,
            )
            .wrap(),
        });
    }
    body = body
        .child(
            row()
                .gap(8.0)
                .items_end()
                .child(
                    input(
                        "exp-path",
                        "Save as",
                        if cfg!(target_os = "macos") {
                            if csv {
                                "/Users/you/Documents/beebeeb-pass.csv"
                            } else {
                                "/Users/you/Documents/beebeeb-pass.bbpass"
                            }
                        } else if csv {
                            "C:\\Users\\you\\beebeeb-pass.csv"
                        } else {
                            "C:\\Users\\you\\beebeeb-pass.bbpass"
                        },
                        &d.export_path,
                        t,
                        |s: &mut State| &mut s.data.export_path,
                    )
                    .grow(1.0),
                )
                .child(
                    outline("exp-browse", "Choose…", t)
                        .on_press_tx(|s: &mut State, tx: &mut rune::Tx| s.browse_export(tx)),
                ),
        )
        .child(
            row()
                .gap(8.0)
                .child(
                    (if s.plan_ended() {
                        outline("exp-go", if s.busy { "Exporting…" } else { "Export" }, t)
                    } else {
                        primary("exp-go", if s.busy { "Exporting…" } else { "Export" }, t)
                    })
                    .on_press(|s: &mut State| s.run_export()),
                )
                .child(outline("exp-back", "Back", t).on_press(|s: &mut State| s.close_export())),
        );
    if let Some(note) = &d.export_note {
        body = body.child(label("exp-note", note, type_::STATUS, t.text_secondary).wrap());
    }
    if let Some(note) = &s.note {
        body = body.child(label("exp-result", note, type_::STATUS, t.text_secondary).wrap());
    }
    body.scroll(rune::ScrollSpec {
        stick_bottom: false,
    })
}

/// The sheet that names the files an export could not fetch, over the Export page. `OK` empties the list.
pub(super) fn missing_dialog(s: &State, t: &Theme) -> Option<El> {
    if s.screen != Screen::Export || s.data.missing.is_empty() {
        return None;
    }
    let n = s.data.missing.len();
    let title = format!(
        "Exported, {n} file{} {} missing",
        if n == 1 { "" } else { "s" },
        if n == 1 { "is" } else { "are" }
    );
    let text = format!(
        "{} Everything else is in the file.",
        crate::flow::missing_files(&s.data.missing)
    );
    let card = super::account::sheet(t)
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(label("missing-title", &title, H1, t.text).wrap())
                .child(label("missing-text", &text, type_::BODY, t.text_secondary).wrap()),
        )
        .child(
            row().w_full().child(
                super::account::sheet_button(outline("missing-ok", "OK", t))
                    .default_button()
                    .autofocus()
                    .on_press(|s: &mut State| s.export_missing_ok()),
            ),
        );
    Some(super::account::over_page(
        "export-missing",
        card,
        State::export_missing_ok,
        t,
    ))
}

#[cfg(test)]
mod tests {
    use crate::app::{ExportKind, Screen, State};
    use crate::net::Net;
    use rune::{Env, Runtime};
    use uuid::Uuid;

    fn state() -> State {
        State::with(
            std::env::temp_dir().join(format!("bbpass-po36-{}", Uuid::new_v4())),
            Net::new(crate::net::fake::Server::default()),
            "http://127.0.0.1:9".into(),
            false,
        )
    }

    fn has_account_field(s: State) -> bool {
        let mut rt = Runtime::new(
            s,
            crate::ui::view,
            (960.0, 640.0),
            Env {
                system_dark: false,
                scale: 1.0,
            },
        );
        rt.state.screen = Screen::Export;
        rt.state.data.export_kind = ExportKind::Csv;
        rt.frame(0.0);
        rt.find("exp-account").is_some()
    }

    #[test]
    fn local_mode_asks_no_account_password_account_mode_does() {
        assert!(has_account_field(state()), "account mode keeps the field");
        let mut s = state();
        s.test_make_local("a long local test password 42");
        assert!(s.is_local(), "{:?}", s.problem);
        assert!(!has_account_field(s), "local mode has no account field");
    }
}
