//! The item area of the screens.

#[allow(unused_imports)]
use super::*;

pub(super) fn detail(s: &State, t: &Theme) -> El {
    let pane = pane_frame(t);
    let (Some(item), Some(i)) = (s.shown_item(), s.selected) else {
        return pane.center().child(label("detail-empty", "Select an item", type_::BODY, t.text_secondary));
    };
    let mut pane = pane
        .child(
            row()
                .gap(12.0)
                .items_center()
                .child(avatar("detail-initial", &item.title, 40.0, t))
                .child(label("detail-title", &item.title, type_::TITLE, t.text))
                .child(spacer())
                .child(outline("item-share", "Share", t).on_press(|s: &mut State| s.open_share()))
                .child(outline("item-send", "Send", t).on_press(|s: &mut State| s.new_send()))
                .child(outline("item-edit", "Edit", t).on_press(|s: &mut State| s.edit_item()))
                .child(
                    outline("item-delete", if s.confirm_delete { "Press again to delete" } else { "Delete" }, t)
                        .on_press(|s: &mut State| s.delete_item()),
                ),
        )
        .child(label("detail-type", type_name(item.item_type), type_::CAPTION, t.text_secondary));
    for (n, f) in item.fields.iter().enumerate() {
        let hidden = f.kind == FieldKind::Hidden && !s.revealed.contains(&f.id);
        let shown = if hidden { "••••••••••••".to_string() } else { f.value.clone() };
        let id = f.id.clone();
        let value = f.value.clone();
        let mut line = row()
            .gap(8.0)
            .items_center()
            .px(10.0)
            .py(5.0)
            .radius(6.0)
            .fill(t.field)
            .child(label(&format!("field-{n}-value"), &shown, if f.kind == FieldKind::Hidden { type_::META_MONO } else { type_::LIST_ITEM }, t.text))
            .child(spacer());
        if f.kind == FieldKind::Hidden {
            let words = if hidden { "Reveal" } else { "Hide" };
            line = line.child(outline(&format!("field-{n}-toggle"), words, t).on_press(move |s: &mut State| {
                s.touch();
                if !s.revealed.remove(&id) {
                    s.revealed.insert(id.clone());
                }
            }));
        }
        line = line.child(outline(&format!("field-{n}-copy"), "Copy", t).on_press_tx(move |s: &mut State, tx| {
            s.touch();
            copy_secret(tx, value.clone());
        }));
        pane = pane.child(
            col().gap(2.0).child(label(&format!("field-{n}-name"), &f.name, type_::CAPTION, t.text_secondary)).child(line),
        );
    }
    if let Some((code, left)) = s.totp_now() {
        let spaced = if code.len() == 6 { format!("{} {}", &code[..3], &code[3..]) } else { code.clone() };
        pane = pane.child(
            col()
                .gap(2.0)
                .child(label("totp-name", "One-time password", type_::CAPTION, t.text_secondary))
                .child(
                    row()
                        .gap(12.0)
                        .child(label("totp-code", &spaced, type_::TITLE, t.text))
                        .child(label("totp-left", &format!("{left}s"), type_::BODY, t.text_secondary))
                        .child(spacer())
                        .child(outline("totp-copy", "Copy", t).on_press_tx(move |s: &mut State, tx| {
                            s.touch();
                            copy_secret(tx, code.clone());
                        })),
                ),
        );
    } else if item.totp.is_some() {
        pane = pane.child(label("totp-bad", "The one-time password secret can't be read.", type_::STATUS, crate::tokens::red_text(t.dark)));
    }
    for (n, url) in item.urls.iter().enumerate() {
        pane = pane.child(
            col()
                .gap(2.0)
                .child(label(&format!("url-{n}-name"), "Website", type_::CAPTION, t.text_secondary))
                .child(label(&format!("url-{n}"), url, type_::META_MONO, t.text)),
        );
    }
    if !item.notes.is_empty() {
        pane = pane.child(
            col()
                .gap(2.0)
                .child(label("notes-name", "Notes", type_::CAPTION, t.text_secondary))
                .child(label("notes", &item.notes, type_::BODY, t.text).wrap()),
        );
    }
    let _ = i;
    pane
}
