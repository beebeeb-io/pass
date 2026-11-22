//! The import area of the screens.

#[allow(unused_imports)]
use super::*;

/// Format chips per row: the Mac font is wider, so two keep Proton Pass inside the pane.
#[cfg(target_os = "macos")]
const PER_ROW: usize = 2;
#[cfg(not(target_os = "macos"))]
const PER_ROW: usize = 3;

#[cfg(target_os = "macos")]
const PATH_HINT: &str = "~/Downloads/export.json";
#[cfg(not(target_os = "macos"))]
const PATH_HINT: &str = "C:\\Users\\you\\Downloads\\export.json";

pub(super) fn import(s: &State, t: &Theme) -> El {
    let mut body = pane_frame(t)
        .child(label("imp-title", "Import", type_::TITLE, t.text))
        .child(label(
            "imp-lede",
            &format!("Choose the file and its source. It is read on {} and nothing is sent anywhere.", crate::platform::device_name()),
            type_::BODY,
            t.text_secondary,
        ).wrap())
        .child(
            col().gap(6.0).children(FORMATS.chunks(PER_ROW).enumerate().map(|(r, fs)| {
                row().gap(8.0).children(fs.iter().enumerate().map(move |(c, f)| {
                    let f = *f;
                    toggle(&format!("imp-fmt-{}", r * PER_ROW + c), f.label(), s.import_format == f, t).on_press(move |s: &mut State| {
                        s.touch();
                        s.import_format = f;
                        s.import_preview = None;
                        s.import_note = None;
                    })
                }))
            })),
        )
        .child(
            row()
                .gap(8.0)
                .items_end()
                .child(
                    input_submit("imp-path", "File", PATH_HINT, &s.import_path, t, |s: &mut State| &mut s.import_path, |s: &mut State, _| {
                            s.detect_import();
                            s.preview_import()
                        })
                        .grow(1.0),
                )
                .child(outline("imp-browse", "Choose file…", t).on_press(|s: &mut State| {
                    s.browse_import();
                    if !s.import_path.text.is_empty() {
                        s.preview_import();
                    }
                })),
        );
    if s.import_format.needs_password() {
        body = body.child(input_submit(
            "imp-password",
            "File password",
            "The password of this file",
            &s.data.import_password,
            t,
            |s: &mut State| &mut s.data.import_password,
            |s: &mut State, _| s.preview_import(),
        ));
    }
    body = body.child(
        primary(
            "imp-preview",
            if s.busy { "Working…" } else { "Preview" },
            t,
        )
        .on_press(|s: &mut State| s.preview_import()),
    );
    if let Some(note) = &s.import_note {
        body = body.child(label("imp-note", note, type_::STATUS, t.text_secondary).wrap());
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
            .child(label(
                "imp-skipped",
                &format!("{} skipped", pv.skipped.len()),
                type_::CAPTION,
                t.text_secondary,
            ));
        body = body.child(
            col()
                .gap(2.0)
                .children(pv.skipped.iter().take(20).enumerate().map(|(n, k)| {
                    label(
                        &format!("imp-skip-{n}"),
                        &format!("{}: {}", k.label, k.reason),
                        type_::BODY,
                        t.text_secondary,
                    )
                })),
        );
        if pv.skipped.len() > 20 {
            body = body.child(label(
                "imp-more",
                &format!("and {} more", pv.skipped.len() - 20),
                type_::CAPTION,
                t.text_secondary,
            ));
        }
        if pv.total() > 0 {
            body = body.child(
                primary("imp-confirm", &format!("Import {} items", pv.total()), t)
                    .on_press(|s: &mut State| s.confirm_import()),
            );
        }
    }
    body.scroll(rune::ScrollSpec {
        stick_bottom: false,
    })
}
