//! The editor area of the screens.

#[allow(unused_imports)]
use super::*;
use crate::draft::{ADDABLE, AddStep, DraftField, Slot, is_secret};

pub(super) fn editor(s: &State, t: &Theme) -> El {
    let d: &Draft = &s.draft;
    // macOS (960x640 default window): the body takes the pane width so wrapping rows wrap and the pane scrolls.
    let mut body = col().gap(10.0);
    if true {
        body = body.w_full();
    }
    body = body.child(label(
        "edit-heading",
        if d.id.is_some() {
            "Edit item"
        } else {
            "New item"
        },
        type_::TITLE,
        t.text,
    ));
    body = body.children(goes_to_others(s, t));
    if d.id.is_none() {
        // The type menu (PM-07g): a new item can still change type.
        let mut types = row().gap(6.0).flex_wrap();
        if true {
            types = types.w_full();
        }
        for ty in ItemType::ALL {
            types = types.child(
                toggle(
                    &format!("edit-type-{}", ty.name()),
                    type_name(ty),
                    ty == d.item_type,
                    t,
                )
                .on_press(move |s: &mut State| {
                    s.touch();
                    s.draft.retype(ty);
                }),
            );
        }
        body = body.child(types);
    }
    body = body.child(input(
        "edit-title",
        "Title",
        "Name this item",
        &d.title,
        t,
        |s: &mut State| &mut s.draft.title,
    ));
    for (n, f) in d.fields.iter().enumerate() {
        body = body.child(field_line(d, (None, n), f, s.plan_ended(), t));
    }
    for (si, sec) in d.sections.iter().enumerate() {
        body = body.child(
            row()
                .gap(8.0)
                .flex_wrap()
                .w_full()
                .items_center()
                .child(col().w(120.0).grow(1.0).child(input(
                    &format!("edit-s{si}-name"),
                    "Section",
                    "Name this section",
                    &sec.name,
                    t,
                    move |s: &mut State| &mut s.draft.sections[si].name,
                )))
                .child(
                    outline(&format!("edit-s{si}-add"), "Add field", t).on_press(
                        move |s: &mut State| {
                            s.touch();
                            s.draft.add_to = Some(si);
                            s.draft.adding = AddStep::Choose;
                        },
                    ),
                )
                .child(
                    outline(&format!("edit-s{si}-remove"), "Remove section", t).on_press(
                        move |s: &mut State| {
                            s.touch();
                            s.draft.remove_section(si);
                        },
                    ),
                ),
        );
        for (n, f) in sec.fields.iter().enumerate() {
            body = body.child(field_line(d, (Some(si), n), f, s.plan_ended(), t));
        }
    }
    body = body.child(add_flow(d, t)).child(
        row()
            .gap(8.0)
            .flex_wrap()
            .w_full()
            .child(
                outline("edit-add-field", "Add a field", t).on_press(|s: &mut State| {
                    s.touch();
                    s.draft.add_to = None;
                    s.draft.adding = AddStep::Choose;
                }),
            )
            .child(
                outline("edit-add-section", "Add a section", t).on_press(|s: &mut State| {
                    s.touch();
                    s.draft.add_section("Section");
                }),
            ),
    );
    if d.item_type == ItemType::Ssh {
        // On device: the key pair is made here and sealed with the item; nothing is sent before saving.
        body = body.child(
            outline(
                "edit-ssh-generate",
                &format!("Generate key pair on {}", crate::platform::device_name()),
                t,
            )
            .on_press(|s: &mut State| {
                s.touch();
                s.draft.generate_ssh();
            }),
        );
        if d.keygen_failed {
            body = body.child(label(
                "edit-ssh-failed",
                "The key could not be made. Try again.",
                type_::STATUS,
                crate::tokens::red_text(t.dark),
            ));
        }
    }
    body = body
        .child(input(
            "edit-url",
            "Website",
            "https://",
            &d.url,
            t,
            |s: &mut State| &mut s.draft.url,
        ))
        .child(input(
            "edit-totp",
            "One-time password",
            "Base32 secret or otpauth:// link",
            &d.totp,
            t,
            |s: &mut State| &mut s.draft.totp,
        ))
        .child(totp_check(d, t))
        .child(notes_input(d, t))
        .child(if s.problem == Some(crate::app::SAVE_REFUSED) {
            super::plan::not_saved(t)
        } else {
            problem(s, t)
        })
        .child(
            row()
                .gap(8.0)
                .child(
                    (if s.plan_ended() {
                        outline("edit-save", "Save", t)
                    } else {
                        primary("edit-save", "Save", t)
                    })
                    .on_press(|s: &mut State| s.save_item()),
                )
                .child(
                    outline("edit-cancel", "Cancel", t).on_press(|s: &mut State| s.cancel_edit()),
                ),
        );
    pane_frame(t)
        .key("edit-page")
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .child(body)
}

/// A new item in a vault of somebody else says so: that vault can have opened by itself, for want of one of your own.
fn goes_to_others(s: &State, t: &Theme) -> Option<El> {
    let open = s.open.as_ref().filter(|o| o.received)?;
    if s.draft.id.is_some() || s.draft.vault != Some(open.vault_id) {
        return None;
    }
    let words = format!(
        "Goes into \u{201c}{}\u{201d}. That vault belongs to somebody else, and everybody in it can read this item.",
        open.name
    );
    Some(
        label("edit-vault", &words, type_::BODY, t.text)
            .wrap_anywhere()
            .w_full(),
    )
}

/// The notes have several lines: Enter adds one, and the box grows with them.
fn notes_input(d: &Draft, t: &Theme) -> El {
    col()
        .gap(4.0)
        .child(label(
            "edit-notes-name",
            "Notes",
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(
            row()
                .min_h(84.0)
                .px(10.0)
                .py(6.0)
                .radius(6.0)
                .fill(t.field)
                .border(1.0, t.card_border)
                .focus_within_ring(2.0, 0.0, crate::tokens::amber())
                .child(
                    text_input(&d.notes, type_::LIST_ITEM)
                        .on_edit(|s: &mut State| &mut s.draft.notes)
                        .on_submit(|s: &mut State, _: &mut rune::Tx| s.draft.notes.insert("\n"))
                        .caret(t.text, t.accent_wash)
                        .key("edit-notes".to_string())
                        .label("Notes".to_string())
                        .color(t.text)
                        .placeholder("Anything else".to_string(), t.text_tertiary)
                        .min_h(72.0)
                        .w(0.0)
                        .grow(1.0),
                ),
        )
}

/// Tells right away whether the typed one-time password secret reads.
fn totp_check(d: &Draft, t: &Theme) -> El {
    let text = d.totp.text.trim();
    if text.is_empty() {
        return el().h(0.0);
    }
    if beebeeb_pass::totp::Totp::parse(text).is_ok() {
        label(
            "edit-totp-ok",
            "Codes will be made from this secret.",
            type_::CAPTION,
            t.text_secondary,
        )
    } else {
        label(
            "edit-totp-bad",
            "Not a valid secret or otpauth link.",
            type_::STATUS,
            crate::tokens::red_text(t.dark),
        )
    }
}

/// One editable field: name, value, move up/down, remove (with a confirmation when it holds something).
fn field_line(d: &Draft, slot: Slot, f: &DraftField, ended: bool, t: &Theme) -> El {
    let (sec, n) = slot;
    let key = match sec {
        Some(si) => format!("edit-s{si}-f{n}"),
        None => format!("edit-f{n}"),
    };
    let secret = is_secret(f.kind);
    let line = row()
        .w_full()
        .gap(8.0)
        .child(col().w(110.0).child(input(
            &format!("{key}-name"),
            "Name",
            "Name this field",
            &f.name,
            t,
            move |s: &mut State| &mut s.draft.field_mut(slot).expect("field").name,
        )))
        .child(col().w(0.0).grow(1.0).child(input(
            &format!("{key}-value"),
            if secret { "Secret" } else { "Value" },
            "Value",
            &f.value,
            t,
            move |s: &mut State| &mut s.draft.field_mut(slot).expect("field").value,
        )));
    // macOS: name + value on the first line, the buttons on a wrapping second line.
    let first = line;
    let mut acts: Vec<El> = Vec::new();
    if secret && f.kind != FieldKind::Otp && sec.is_none() {
        acts.push(
            outline(&format!("{key}-gen"), "Generate", t)
                .on_press(move |s: &mut State| s.generate_into(n)),
        );
    }
    if secret && ended {
        let value = f.value.text.clone();
        acts.push(
            outline(&format!("{key}-copy"), "Copy", t).on_press_tx(move |s: &mut State, tx| {
                s.touch();
                copy_secret(tx, value.clone());
            }),
        );
    }
    acts.push(
        outline(&format!("{key}-up"), "Up", t).on_press(move |s: &mut State| {
            s.touch();
            s.draft.move_field(slot, -1);
        }),
    );
    acts.push(
        outline(&format!("{key}-down"), "Down", t).on_press(move |s: &mut State| {
            s.touch();
            s.draft.move_field(slot, 1);
        }),
    );
    if d.confirm_remove == Some(slot) {
        acts.push(
            primary(&format!("{key}-remove-yes"), "Remove it", t).on_press(move |s: &mut State| {
                s.touch();
                s.draft.remove_at(slot);
            }),
        );
        acts.push(
            outline(&format!("{key}-remove-no"), "Keep", t).on_press(|s: &mut State| {
                s.touch();
                s.draft.confirm_remove = None;
            }),
        );
    } else {
        acts.push(
            outline(&format!("{key}-remove"), "Remove", t).on_press(move |s: &mut State| {
                s.touch();
                match s.draft.field_mut(slot) {
                    Some(f) if !f.value.text.is_empty() => s.draft.confirm_remove = Some(slot),
                    _ => s.draft.remove_at(slot),
                }
            }),
        );
    }
    {
        col()
            .gap(6.0)
            .w_full()
            .child(first)
            .child(row().gap(8.0).flex_wrap().w_full().children(acts))
    }
}

/// The "add a field" steps: choose a type (PM-07h), then name it (PM-07p).
fn add_flow(d: &Draft, t: &Theme) -> El {
    match d.adding {
        AddStep::Closed => el().h(0.0),
        AddStep::Choose => {
            let mut kinds = row().gap(6.0).flex_wrap();
            if true {
                kinds = kinds.w_full();
            }
            for (kind, words) in ADDABLE {
                kinds = kinds.child(outline(&format!("add-kind-{words}"), words, t).on_press(
                    move |s: &mut State| {
                        s.touch();
                        s.draft.adding = AddStep::Name(kind);
                    },
                ));
            }
            col()
                .gap(6.0)
                .child(label(
                    "add-title",
                    "What kind of field?",
                    type_::LABEL,
                    t.text,
                ))
                .child(kinds)
                .child(
                    outline("add-cancel", "Cancel", t)
                        .on_press(|s: &mut State| s.draft.cancel_add()),
                )
        }
        AddStep::Name(_) => col()
            .gap(6.0)
            .child(input(
                "add-name",
                "Field name",
                "For example: Recovery code",
                &d.new_name,
                t,
                |s: &mut State| &mut s.draft.new_name,
            ))
            .child(
                row()
                    .gap(8.0)
                    .child(
                        primary("add-confirm", "Add field", t).on_press(|s: &mut State| {
                            s.touch();
                            s.draft.finish_add();
                        }),
                    )
                    .child(
                        outline("add-cancel", "Cancel", t)
                            .on_press(|s: &mut State| s.draft.cancel_add()),
                    ),
            ),
    }
}

pub(super) fn toggle(key: &str, words: &str, on: bool, t: &Theme) -> El {
    // A chip keeps one shape on and off: the main button's rounder corners are not for it.
    let el = if on {
        primary(key, words, t).radius(6.0)
    } else {
        outline(key, words, t)
    };
    el.label(format!("{words}: {}", if on { "on" } else { "off" }))
}
