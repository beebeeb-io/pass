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
                .child(label("detail-title", &item.title, type_::TITLE, t.text).wrap()),
        )
        .child(
            // Actions on their own row so four buttons never push past a narrow pane.
            row()
                .gap(8.0)
                .child(outline("item-share", "Share", t).on_press(|s: &mut State| s.open_share()))
                .child(outline("item-send", "Send", t).on_press(|s: &mut State| s.new_send()))
                .child(outline("item-edit", "Edit", t).on_press(|s: &mut State| s.edit_item()))
                .child(
                    outline("item-delete", "Delete", t)
                        .on_press(|s: &mut State| s.delete_item()),
                ),
        )
        .child(label("detail-type", type_name(item.item_type), type_::CAPTION, t.text_secondary));
    for (n, f) in item.fields.iter().enumerate() {
        pane = pane.child(field_view(&format!("field-{n}"), f, s, t));
    }
    for (si, sec) in item.sections.iter().enumerate() {
        pane = pane.child(label(&format!("section-{si}-name"), &sec.name, type_::LABEL, t.text));
        for (n, f) in sec.fields.iter().enumerate() {
            pane = pane.child(field_view(&format!("section-{si}-field-{n}"), f, s, t));
        }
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
    for (n, p) in item.passkeys.iter().enumerate() {
        pane = pane.child(
            col()
                .gap(2.0)
                .child(label(&format!("passkey-{n}-name"), "Passkey", type_::CAPTION, t.text_secondary))
                .child(label(&format!("passkey-{n}-site"), &p.rp_id, type_::LIST_ITEM, t.text))
                .child(label(&format!("passkey-{n}-user"), &p.user_name, type_::BODY, t.text_secondary)),
        );
    }
    if !item.attachments.is_empty() {
        pane = pane.child(label("attach-name", "Attachments", type_::CAPTION, t.text_secondary));
        for (n, a) in item.attachments.iter().enumerate() {
            pane = pane.child(
                row()
                    .gap(8.0)
                    .child(label(&format!("attach-{n}"), &a.name, type_::LIST_ITEM, t.text))
                    .child(spacer())
                    .child(label(&format!("attach-{n}-size"), &size_words(a.size), type_::CAPTION, t.text_secondary)),
            );
        }
    }
    if s.confirm_delete {
        pane = pane.child(delete_confirm(&item.title, t));
    }
    let _ = i;
    pane.child(super::attachments::strip(s, t))
}

/// The delete confirmation (PM-20): says what goes, and that it can't be undone.
fn delete_confirm(title: &str, t: &Theme) -> El {
    col()
        .gap(8.0)
        .px(12.0)
        .py(12.0)
        .radius(8.0)
        .border(1.0, crate::tokens::red_text(t.dark))
        .child(label("delete-title", &format!("Delete \"{title}\"?"), type_::LABEL, t.text))
        .child(label("delete-body", "It is removed from every device that has this vault. This can't be undone.", type_::BODY, t.text_secondary).wrap())
        .child(
            row()
                .gap(8.0)
                .child(outline("delete-confirm", "Delete", t).on_press(|s: &mut State| s.delete_item()))
                .child(outline("delete-cancel", "Keep it", t).on_press(|s: &mut State| {
                    s.touch();
                    s.confirm_delete = false;
                })),
        )
}

/// One field of an item: name, the value (masked when secret), reveal and copy.
fn field_view(key: &str, f: &beebeeb_pass::model::Field, s: &State, t: &Theme) -> El {
    let secret = crate::draft::is_secret(f.kind);
    let hidden = secret && !s.revealed.contains(&f.id);
    let shown = if hidden { "••••••••••••".to_string() } else { f.value.clone() };
    let id = f.id.clone();
    let value = f.value.clone();
    let mono = secret || matches!(f.kind, FieldKind::SshPublic);
    let mut line = row()
        .gap(8.0)
        .items_center()
        .px(10.0)
        .py(5.0)
        .radius(6.0)
        .fill(t.field)
        .child(label(&format!("{key}-value"), &shown, if mono { type_::META_MONO } else { type_::LIST_ITEM }, t.text).wrap())
        .child(spacer());
    if secret {
        let words = if hidden { "Reveal" } else { "Hide" };
        line = line.child(outline(&format!("{key}-toggle"), words, t).on_press(move |s: &mut State| {
            s.touch();
            if !s.revealed.remove(&id) {
                s.revealed.insert(id.clone());
            }
        }));
    }
    line = line.child(outline(&format!("{key}-copy"), "Copy", t).on_press_tx(move |s: &mut State, tx| {
        s.touch();
        copy_secret(tx, value.clone());
    }));
    col().gap(2.0).child(label(&format!("{key}-name"), &f.name, type_::CAPTION, t.text_secondary)).child(line)
}

/// "12 KB" style size for the attachments list.
pub(super) fn size_words(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} B"),
        b if b < 1024 * 1024 => format!("{} KB", b / 1024),
        b => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::size_words;

    #[test]
    fn sizes_read_in_plain_units() {
        assert_eq!(size_words(10), "10 B");
        assert_eq!(size_words(2048), "2 KB");
        assert_eq!(size_words(3 * 1024 * 1024), "3.0 MB");
    }
}
