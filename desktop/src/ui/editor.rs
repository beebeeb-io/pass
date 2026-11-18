//! The editor area of the screens.

#[allow(unused_imports)]
use super::*;

pub(super) fn editor(s: &State, t: &Theme) -> El {
    let d: &Draft = &s.draft;
    let mut body = col()
        .gap(10.0)
        .child(label(
            "edit-heading",
            if d.id.is_some() { "Edit item" } else { "New item" },
            type_::TITLE,
            t.text,
        ))
        .child(input("edit-title", "Title", "Name this item", &d.title, t).on_edit(|s: &mut State| &mut s.draft.title));
    for (n, f) in d.fields.iter().enumerate() {
        let hidden = f.kind == FieldKind::Hidden;
        let mut line = row()
            .gap(8.0)
            .child(
                col().w(150.0).child(
                    input(&format!("edit-f{n}-name"), "Name", "Name this field", &f.name, t)
                        .on_edit(move |s: &mut State| &mut s.draft.fields[n].name),
                ),
            )
            .child(
                col().grow(1.0).child(
                    input(&format!("edit-f{n}-value"), if hidden { "Secret" } else { "Value" }, "Value", &f.value, t)
                        .on_edit(move |s: &mut State| &mut s.draft.fields[n].value),
                ),
            );
        if hidden {
            line = line.child(outline(&format!("edit-f{n}-gen"), "Generate", t).on_press(move |s: &mut State| s.generate_into(n)));
        }
        line = line.child(outline(&format!("edit-f{n}-remove"), "Remove", t).on_press(move |s: &mut State| {
            s.touch();
            s.draft.remove_field(n);
        }));
        body = body.child(line);
    }
    body = body
        .child(
            row()
                .gap(8.0)
                .child(outline("edit-add-text", "Add field", t).on_press(|s: &mut State| s.draft.add_field(FieldKind::Text)))
                .child(outline("edit-add-secret", "Add secret", t).on_press(|s: &mut State| s.draft.add_field(FieldKind::Hidden))),
        )
        .child(input("edit-url", "Website", "https://", &d.url, t).on_edit(|s: &mut State| &mut s.draft.url))
        .child(
            input("edit-totp", "One-time password", "Base32 secret or otpauth:// link", &d.totp, t)
                .on_edit(|s: &mut State| &mut s.draft.totp),
        )
        .child(input("edit-notes", "Notes", "Anything else", &d.notes, t).on_edit(|s: &mut State| &mut s.draft.notes))
        .child(problem(s, t))
        .child(
            row()
                .gap(8.0)
                .child(primary("edit-save", "Save", t).on_press(|s: &mut State| s.save_item()))
                .child(outline("edit-cancel", "Cancel", t).on_press(|s: &mut State| s.cancel_edit())),
        );
    pane_frame(t).scroll(rune::ScrollSpec { stick_bottom: false }).child(body)
}

pub(super) fn toggle(key: &str, words: &str, on: bool, t: &Theme) -> El {
    let el = if on { primary(key, words, t) } else { outline(key, words, t) };
    el.label(format!("{words}: {}", if on { "on" } else { "off" }))
}
