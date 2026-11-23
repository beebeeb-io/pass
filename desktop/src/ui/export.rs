//! The export area of the screens.

#[allow(unused_imports)]
use super::*;
use crate::app::ExportKind;

pub(super) fn view(s: &State, t: &Theme) -> El {
    let d = &s.data;
    let csv = d.export_kind == ExportKind::Csv;
    let mut body = pane_frame(t)
        .child(label("exp-title", "Export", type_::TITLE, t.text))
        .child(label(
            "exp-lede",
            &format!(
                "Save {} to a file on {}. Choose the encrypted file to keep a backup, or CSV to move to another app.",
                s.open.as_ref().map_or("this vault", |o| o.name.as_str()),
                crate::platform::device_name()
            ),
            type_::BODY,
            t.text_secondary,
        ).wrap())
        .child(
            row()
                .gap(8.0)
                .child(toggle("exp-enc", "Encrypted file", !csv, t).on_press(|s: &mut State| {
                    s.touch();
                    s.data.export_kind = ExportKind::Encrypted;
                    s.data.export_note = None;
                }))
                .child(toggle("exp-csv", "CSV", csv, t).on_press(|s: &mut State| {
                    s.touch();
                    s.data.export_kind = ExportKind::Csv;
                    s.data.export_note = None;
                })),
        );
    body = if csv {
        body.child(label(
            "exp-warn",
            "A CSV file is not encrypted: anyone who gets it can read your passwords. It leaves out custom fields, passkeys and attachments.",
            type_::BODY,
            crate::tokens::red_text(t.dark),
        ).wrap())
        .child(
            input_submit("exp-account", "Your Beebeeb password", "Confirm it is you", &d.account_password, t, |s: &mut State| &mut s.data.account_password, |s: &mut State, _| s.run_export()),
        )
    } else {
        body.child(label(
            "exp-hint",
            "Everything is in the file, attachments too, protected by a password you choose now. We can't recover it.",
            type_::BODY,
            t.text_secondary,
        ).wrap())
        .child(
            input_submit("exp-password", "File password", "Choose a password for the file", &d.file_password, t, |s: &mut State| &mut s.data.file_password, |s: &mut State, _| s.run_export()),
        )
    };
    body = body
        .child(
            row()
                .gap(8.0)
                .items_end()
                .child(
                    input(
                        "exp-path",
                        "Save as",
                        if csv {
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
                    outline("exp-browse", "Choose…", t).on_press(|s: &mut State| s.browse_export()),
                ),
        )
        .child(
            row()
                .gap(8.0)
                .child(
                    primary("exp-go", if s.busy { "Exporting…" } else { "Export" }, t)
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
