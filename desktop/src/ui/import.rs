//! The import area of the screens.

#[allow(unused_imports)]
use super::*;
use super::icons;
use beebeeb_pass_import::Skipped;

#[cfg(target_os = "macos")]
const PATH_HINT: &str = "/Users/you/Downloads/export.json";
#[cfg(not(target_os = "macos"))]
const PATH_HINT: &str = "C:\\Users\\you\\Downloads\\export.json";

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

/// The first 20 of `list`, each with its reason, and how many more there are.
fn lines(body: El, key: &str, list: &[&Skipped], t: &Theme) -> El {
    let body = body.child(
        col()
            .w_full()
            .gap(2.0)
            .children(list.iter().take(20).enumerate().map(|(n, k)| {
                label(
                    &format!("imp-{key}-{n}"),
                    &format!("{}: {}", k.label, k.reason),
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap_anywhere()
                .w_full()
            })),
    );
    if list.len() <= 20 {
        return body;
    }
    body.child(label(
        &format!("imp-{key}-more"),
        &format!("and {} more", list.len() - 20),
        type_::CAPTION,
        t.text_secondary,
    ))
}

/// Which vault the import goes into. Nothing when there is no vault to show.
fn goes_into(s: &State, t: &Theme) -> Option<El> {
    let open = s.open.as_ref().filter(|o| !o.vault_id.is_nil())?;
    let words = if open.received {
        format!(
            "Goes into \u{201c}{}\u{201d}. That vault belongs to somebody else, and everybody in it can read what you import.",
            open.name
        )
    } else {
        format!("Goes into your vault \u{201c}{}\u{201d}.", open.name)
    };
    Some(
        label("imp-vault", &words, type_::BODY, t.text)
            .wrap_anywhere()
            .w_full(),
    )
}

pub(super) fn import(s: &State, t: &Theme) -> El {
    let mut body = col()
        .key("import-page")
        .w_full()
        .gap(12.0)
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .child(label("imp-title", "Import", type_::TITLE, t.text))
        .child(label(
            "imp-lede",
            &format!("Choose the file and its source. It is read on {} and nothing is sent anywhere.", crate::platform::device_name()),
            type_::BODY,
            t.text_secondary,
        ).wrap().w_full())
        .children(goes_into(s, t))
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
                            s.preview_start()
                        })
                        .grow(1.0),
                )
                .child(outline("imp-browse", "Choose file…", t).on_press_tx(|s: &mut State, tx: &mut rune::Tx| {
                    s.touch();
                    let options = rune::FileDialogOptions {
                        title: "Choose a file".into(),
                        ..Default::default()
                    };
                    tx.open_file(options, |s: &mut State, result, _tx| {
                        let Ok(Some(path)) = result else {
                            return;
                        };
                        s.touch();
                        s.import_path.replace_text(path.to_string_lossy().into_owned());
                        s.detect_import();
                        if !s.import_path.text.is_empty() {
                            s.preview_start();
                        }
                    });
                })),
        );
    if s.import_format.needs_password() {
        body = body.child(file_password_field(
            "imp",
            "The password of this file",
            s,
            &s.data.import_password,
            t,
            |s: &mut State| &mut s.data.import_password,
            |s: &mut State, _| s.preview_start(),
        ));
    }
    let preview_words = if !s.busy {
        "Preview"
    } else if s.import_note.is_none() {
        "Reading the file…"
    } else {
        "Working…"
    };
    body = body.child(
        primary("imp-preview", preview_words, t)
            .on_press(|s: &mut State| s.preview_start()),
    );
    if let Some(p) = &s.import_preview {
        let pv = &p.preview;
        // A line with `kept` is no item: that item comes in, only a part of it does not.
        let (parts, out): (Vec<&Skipped>, Vec<&Skipped>) = pv.skipped.iter().partition(|k| k.kept);
        let count =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        body = body
            .child(
                label(
                    "imp-counts",
                    &format!(
                        "{} to import: {}, {}, {}, {}",
                        pv.total(),
                        count(pv.login, "login", "logins"),
                        count(pv.note, "note", "notes"),
                        count(pv.card, "card", "cards"),
                        count(pv.identity, "identity", "identities")
                    ),
                    type_::LIST_ITEM,
                    t.text,
                )
                .wrap(),
            )
            .child(label(
                "imp-skipped",
                &format!("{} skipped", out.len()),
                type_::CAPTION,
                t.text_secondary,
            ));
        body = lines(body, "skip", &out, t);
        if !parts.is_empty() {
            body = body.child(label(
                "imp-parts",
                &format!("{} without a part", parts.len()),
                type_::CAPTION,
                t.text_secondary,
            ));
            body = lines(body, "part", &parts, t);
        }
        if pv.total() > 0 {
            let words = match pv.total() {
                1 => "Import 1 item".to_string(),
                n => format!("Import {n} items"),
            };
            body = body.child(super::emergency_contact::step_button(
                primary("imp-confirm", &words, t),
                s,
                |s: &mut State| s.confirm_import(),
            ));
        }
    }
    // Under the part that scrolls, so that what went wrong is in view.
    let note = s.import_note.as_ref().map(|note| {
        label("imp-note", note, type_::STATUS, t.text_secondary)
            .wrap()
            .w_full()
    });
    pane_frame(t).child(body).children(note)
}

/// "File password" with the padlock and the eye, on the import and the export page. Whether it shows its characters:
/// `LockUi::show_file_password`, reset on open, on close and on lock.
pub(super) fn file_password_field(
    key: &str,
    hint: &str,
    s: &State,
    typed: &TextEdit,
    t: &Theme,
    access: impl super::Access,
    submit: impl Fn(&mut State, &mut rune::Tx) + 'static,
) -> El {
    let shown = s.lock_ui.show_file_password;
    // The reveal is the view's alone: the copy shows the characters, the state's edit stays masked.
    let mut pw = typed.clone().secure();
    pw.set_revealed(shown);
    let eye = row()
        .key(format!("{key}-eye"))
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
        .child(icons::draw(if shown { &icons::EYE_OFF } else { &icons::EYE }, 16.0, t.text_secondary))
        .on_press(|s: &mut State| {
            s.lock_ui.show_file_password = !s.lock_ui.show_file_password;
        });
    super::local::icon_field_h(
        28.0,
        (&format!("{key}-password"), "File password", hint),
        &pw,
        t,
        access,
        submit,
        Some(eye),
    )
}
