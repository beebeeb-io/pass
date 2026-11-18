//! The import area of the screens.

#[allow(unused_imports)]
use super::*;

pub(super) fn import(s: &State, t: &Theme) -> El {
    let mut body = pane_frame(t)
        .child(label("imp-title", "Import", type_::TITLE, t.text))
        .child(label(
            "imp-lede",
            "Choose the export file's format and where it is. It is read on this PC and nothing is sent anywhere.",
            type_::BODY,
            t.text_secondary,
        ).wrap())
        .child(row().gap(8.0).children(FORMATS.iter().enumerate().map(|(i, (f, name))| {
            let f = *f;
            toggle(&format!("imp-fmt-{i}"), name, s.import_format == f, t).on_press(move |s: &mut State| {
                s.touch();
                s.import_format = f;
                s.import_preview = None;
            })
        })))
        .child(
            input("imp-path", "File", "C:\\Users\\you\\Downloads\\export.json", &s.import_path, t)
                .on_edit(|s: &mut State| &mut s.import_path)
                .on_submit(|s: &mut State, _| s.preview_import()),
        )
        .child(primary("imp-preview", "Preview", t).on_press(|s: &mut State| s.preview_import()));
    if let Some(note) = &s.import_note {
        body = body.child(label("imp-note", note, type_::STATUS, t.text_secondary));
    }
    if let Some(p) = &s.import_preview {
        let pv = &p.preview;
        body = body
            .child(label(
                "imp-counts",
                &format!(
                    "{} to import: {} logins, {} notes, {} cards, {} identities",
                    pv.total(),
                    pv.login,
                    pv.note,
                    pv.card,
                    pv.identity
                ),
                type_::LIST_ITEM,
                t.text,
            ))
            .child(label("imp-skipped", &format!("{} skipped", pv.skipped.len()), type_::CAPTION, t.text_secondary));
        body = body.child(
            col().gap(2.0).children(pv.skipped.iter().take(20).enumerate().map(|(n, k)| {
                label(&format!("imp-skip-{n}"), &format!("{}: {}", k.label, k.reason), type_::BODY, t.text_secondary)
            })),
        );
        if pv.total() > 0 {
            body = body.child(
                primary("imp-confirm", &format!("Import {} items", pv.total()), t).on_press(|s: &mut State| s.confirm_import()),
            );
        }
    }
    body.scroll(rune::ScrollSpec { stick_bottom: false })
}
