//! The import area of the screens.

#[allow(unused_imports)]
use super::*;
use super::icons;
use crate::importer::{SOURCES, Source};
use beebeeb_pass_import::Skipped;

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

/// The part of the page that scrolls, with the note under it in the frame.
fn scrolling(key: &str) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .gap(12.0)
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
}

/// One manager on the first step: the first letter of its name in a tile, and its name.
fn tile(source: &'static Source, t: &Theme) -> El {
    let letter: String = source.name.chars().next().unwrap_or('?').to_string();
    row()
        .key(format!("imp-src-{}", source.id))
        .role("button")
        .label(source.name.to_string())
        .focusable(true)
        .h(44.0)
        .px(10.0)
        .gap(10.0)
        .items_center()
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .hover(t.hover)
        .press(t.press)
        .w(0.0)
        .grow(1.0)
        .child(
            row()
                .w(26.0)
                .h(26.0)
                .radius(7.0)
                .fill(t.tile)
                .center()
                .child(label(
                    &format!("imp-src-{}-letter", source.id),
                    &letter,
                    type_::BODY,
                    t.text_secondary,
                )),
        )
        .child(label(
            &format!("imp-src-{}-name", source.id),
            source.name,
            type_::LIST_ITEM,
            t.text,
        ))
        .on_press(move |s: &mut State| s.pick_source(source))
}

/// 1204 as "1,204".
fn grouped(n: usize) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The managers to choose from, and where the file is read.
fn first_step(s: &State, t: &Theme) -> El {
    let mut body = scrolling("import-page")
        .child(label(
            "imp-title",
            "Bring your passwords over",
            type_::TITLE,
            t.text,
        ))
        .child(
            label(
                "imp-lede",
                "Pick the manager you are leaving.",
                type_::BODY,
                t.text_secondary,
            )
            .wrap()
            .w_full(),
        );
    body = body.child(col().w_full().gap(8.0).children(SOURCES.chunks(2).map(|pair| row().w_full().gap(8.0).children(pair.iter().map(|source| tile(source, t))))));
    let words = if s.is_local() {
        crate::platform::by_device(
            "The file is read on this Mac and goes nowhere else.",
            "The file is read on this PC and goes nowhere else.",
        )
    } else {
        crate::platform::by_device(
            "The file is read on this Mac. What comes in is encrypted before it syncs.",
            "The file is read on this PC. What comes in is encrypted before it syncs.",
        )
    };
    body.child(
        label("imp-read", words, type_::BODY, t.text_secondary)
            .wrap()
            .w_full(),
    )
}

/// A button that opens the system's file window for a password export and reads the chosen file.
fn opens_file_window(button: El, exts: Vec<&'static str>) -> El {
    button.on_press_tx(move |s: &mut State, tx: &mut rune::Tx| {
        s.touch();
        let options = rune::FileDialogOptions {
            title: "Choose a file".into(),
            ..Default::default()
        }
        .filter("Passwords export", &exts);
        tx.open_file(options, |s: &mut State, result, _tx| {
            let Ok(Some(path)) = result else {
                return;
            };
            s.import_file(path.to_string_lossy().into_owned());
        });
    })
}

/// The file that was picked, on the Mac. The sandbox only lets Pass read a file chosen in the file window, so the
/// field can't be typed in; a press opens the window again.
#[cfg(target_os = "macos")]
fn picked_file(s: &State, exts: Vec<&'static str>, t: &Theme) -> El {
    let empty = s.import_path.text.is_empty();
    let shown = if empty {
        "No file chosen".to_string()
    } else {
        s.import_path.text.clone()
    };
    let button = row()
        .key("imp-path")
        .role("button")
        .label(shown.clone())
        .focusable(true)
        .h(36.0)
        .px(10.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .fill(t.field)
        .border(1.0, t.card_border)
        .hover(t.hover)
        .w_full()
        .child(
            label(
                "imp-path-text",
                &shown,
                type_::LIST_ITEM,
                if empty { t.text_tertiary } else { t.text },
            )
            .wrap_anywhere()
            .grow(1.0),
        );
    col()
        .gap(4.0)
        .w_full()
        .child(label("imp-path-name", "File", type_::CAPTION, t.text_secondary))
        .child(opens_file_window(button, exts))
}

#[cfg(not(target_os = "macos"))]
fn picked_file(_s: &State, _exts: Vec<&'static str>, _t: &Theme) -> El {
    el().h(0.0)
}

/// The steps for one manager, the file to choose and what came out of it.
fn second_step(s: &State, source: &'static Source, t: &Theme) -> El {
    let mut body = scrolling("import-page").child(label(
        "imp-title",
        &format!("Get your passwords out of {}", source.name),
        type_::TITLE,
        t.text,
    ));
    body = body.child(col().w_full().gap(10.0).children(
        source.steps.iter().enumerate().map(|(n, step)| {
            row()
                .key(format!("imp-step-{n}"))
                .w_full()
                .gap(10.0)
                .items_start()
                .child(
                    row()
                        .w(22.0)
                        .h(22.0)
                        .radius(11.0)
                        .fill(t.tile)
                        .center()
                        .child(label(
                            &format!("imp-step-{n}-number"),
                            &(n + 1).to_string(),
                            type_::CAPTION,
                            t.text_secondary,
                        )),
                )
                .child(
                    label(&format!("imp-step-{n}-words"), step, type_::BODY, t.text)
                        .wrap()
                        .grow(1.0),
                )
        }),
    ));
    let mut exts: Vec<&'static str> = source
        .formats
        .iter()
        .flat_map(|f| f.extensions().iter().copied())
        .collect();
    exts.sort_unstable();
    exts.dedup();
    // A protected file was chosen: its name, and a button beside the password to open it.
    let waits = s.import_format.needs_password()
        && !s.import_path.text.is_empty()
        && s.import_preview.is_none();
    let choose = if s.import_preview.is_some() || waits {
        outline("imp-choose", "Choose the file\u{2026}", t)
    } else {
        primary("imp-choose", "Choose the file\u{2026}", t)
    };
    let choose = opens_file_window(choose, exts.clone());
    let another = row()
        .key("imp-another")
        .role("button")
        .label("Another manager".to_string())
        .focusable(true)
        .h(32.0)
        .px(12.0)
        .center()
        .radius(crate::tokens::radius::LG)
        .hover(t.hover)
        .press(t.press)
        .child(label(
            "imp-another-label",
            "Another manager",
            type_::BUTTON,
            t.text,
        ))
        .on_press(|s: &mut State| s.another_manager());
    let actions = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(choose)
        .child(another);
    body = body.child(actions).children(goes_into(s, t));
    // On the Mac the file can only be read when it was picked in the file window: the field opens it.
    body = body.child(picked_file(s, exts, t));
    if let Some(name) = s.other_manager() {
        body = body.child(
            label(
                "imp-other",
                &format!("This is a {name} file, so Pass reads it as one."),
                type_::BODY,
                t.text_secondary,
            )
            .wrap()
            .w_full(),
        );
    }
    if waits {
        let name = std::path::Path::new(&s.import_path.text)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        body = body.child(label("imp-file", &name, type_::BODY, t.text).wrap_anywhere().w_full());
    }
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
    if waits {
        body = body.child(row().child(super::emergency_contact::step_button(
            primary("imp-open", "Open the file", t),
            s,
            |s: &mut State| s.preview_start(),
        )));
    }
    if s.busy && s.import_preview.is_none() && s.import_note.is_none() {
        body = body.child(label(
            "imp-reading",
            "Reading the file\u{2026}",
            type_::STATUS,
            t.text_secondary,
        ));
    }
    if let Some(p) = &s.import_preview {
        let pv = &p.preview;
        // A line with `kept` is no item: that item comes in, only a part of it does not.
        let (parts, out): (Vec<&Skipped>, Vec<&Skipped>) = pv.skipped.iter().partition(|k| k.kept);
        let count =
            |n: usize, one: &str, many: &str| format!("{} {}", grouped(n), if n == 1 { one } else { many });
        body = body
            .child(
                label(
                    "imp-counts",
                    &format!(
                        "{} to import: {}, {}, {}, {}",
                        grouped(pv.total()),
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
                n => format!("Import {} items", grouped(n)),
            };
            body = body.child(row().child(super::emergency_contact::step_button(
                primary("imp-confirm", &words, t),
                s,
                |s: &mut State| s.confirm_import(),
            )));
        }
    }
    body
}

pub(super) fn import(s: &State, t: &Theme) -> El {
    let body = match s.chosen_source() {
        None => first_step(s, t),
        Some(source) => second_step(s, source, t),
    };
    // Under the part that scrolls, so that what went wrong is in view.
    let note = s.import_note.as_ref().map(|note| {
        label("imp-note", note, type_::STATUS, t.text_secondary)
            .wrap()
            .w_full()
    });
    pane_frame(t)
        .child(body)
        .children(note)
        .on_drop_files(
            |s: &mut State, files: &[std::path::PathBuf], _tx: &mut rune::Tx| {
                let Some(first) = files.first() else { return };
                s.drop_import_file(first.to_string_lossy().into_owned());
            },
        )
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
