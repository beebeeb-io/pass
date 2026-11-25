//! The import area of the screens.

#[allow(unused_imports)]
use super::*;

#[cfg(target_os = "macos")]
const PATH_HINT: &str = "~/Downloads/export.json";
#[cfg(not(target_os = "macos"))]
const PATH_HINT: &str = "C:\\Users\\you\\Downloads\\export.json";

/// Whether the file password shows its characters; the view's alone, reset on every open of the pane.
static SHOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The file password is hidden again (opening the pane, locking).
pub(crate) fn hide_password() {
    SHOW.store(false, Relaxed);
}

#[cfg(test)]
pub(crate) fn password_shown() -> bool {
    SHOW.load(Relaxed)
}

#[cfg(test)]
pub(crate) fn show_password(on: bool) {
    SHOW.store(on, Relaxed);
}

/// The eye of the other password fields (the local vault's), drawn from boxes; shown, it is struck through.
fn eye_icon(shown: bool, t: &Theme) -> El {
    let c = if shown { t.text } else { t.text_secondary };
    let eye = row()
        .w(16.0)
        .h(10.0)
        .radius(5.0)
        .border(1.5, c)
        .center()
        .child(el().w(4.0).h(4.0).radius(2.0).fill(c));
    if shown {
        eye.child(el().w(1.5).h(16.0).fill(c).rotate(0.8))
    } else {
        eye
    }
}

/// A source chip: the board's dark filled pill when chosen, so the amber Preview stays the one primary.
fn chip(key: &str, words: &str, on: bool, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(format!("{words}: {}", if on { "on" } else { "off" }))
        .focusable(true)
        .h(28.0)
        .px(12.0)
        .center()
        .radius(14.0)
        .fill(if on { t.text } else { t.field })
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LABEL,
            if on { t.paper } else { t.text },
        ))
}

pub(super) fn import(s: &State, t: &Theme) -> El {
    let mut body = pane_frame(t)
        .child(label("imp-title", "Import", type_::TITLE, t.text))
        .child(label(
            "imp-lede",
            &format!("Choose the file and its source. It is read on {} and nothing is sent anywhere.", crate::platform::device_name()),
            type_::BODY,
            t.text_secondary,
        ).wrap().w_full())
        .child(
            row().gap(6.0).flex_wrap().w_full().children(FORMATS.iter().enumerate().map(|(n, f)| {
                let f = *f;
                chip(&format!("imp-fmt-{n}"), f.label(), s.import_format == f, t).on_press(move |s: &mut State| {
                    s.touch();
                    s.import_format = f;
                    s.import_preview = None;
                    s.import_note = None;
                })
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
        use std::sync::atomic::Ordering::Relaxed;
        let shown = SHOW.load(Relaxed);
        // The reveal is the view's alone: the copy shows the characters, the state's edit stays masked.
        let mut pw = s.data.import_password.clone().secure();
        pw.set_revealed(shown);
        let eye = row()
            .key("imp-eye")
            .role("button")
            .label(
                if shown {
                    "Hide password"
                } else {
                    "Show password"
                }
                .to_string(),
            )
            .w(24.0)
            .h(24.0)
            .center()
            .radius(4.0)
            .hover(t.hover)
            .focusable(true)
            .child(eye_icon(shown, t))
            .on_press(|_: &mut State| {
                SHOW.fetch_xor(true, Relaxed);
            });
        body = body.child(super::local::icon_field(
            ("imp-password", "File password", "The password of this file"),
            &pw,
            t,
            |s: &mut State| &mut s.data.import_password,
            |s: &mut State, _| s.preview_import(),
            Some(eye),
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
        body = body.child(
            label("imp-note", note, type_::STATUS, t.text_secondary)
                .wrap()
                .w_full(),
        );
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
