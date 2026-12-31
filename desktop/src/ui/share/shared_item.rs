//! One item that somebody shared (PM-28): every field to look at and to copy, and Back. Nothing here changes it, and a copy
//! is no use of an item of your own.

use super::*;
use crate::flow::share::known;

/// A value that is always shown, with its copy button.
fn plain(key: &str, name: &str, shown: &str, value: String, mono: bool, t: &Theme) -> El {
    let style = if mono {
        type_::META_MONO
    } else {
        type_::LIST_ITEM
    };
    col()
        .w_full()
        .gap(2.0)
        .child(label(
            &format!("{key}-name"),
            name,
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .px(10.0)
                .py(5.0)
                .radius(6.0)
                .fill(t.field)
                .child(
                    label(&format!("{key}-value"), shown, style, t.text)
                        .wrap_anywhere()
                        .w(0.0)
                        .grow(1.0),
                )
                .child(
                    icon_button(
                        &format!("{key}-copy"),
                        "Copy",
                        IconKind::Copy,
                        t,
                    )
                    .on_press_tx(move |s: &mut State, tx| {
                        s.touch();
                        copy_secret(tx, value.clone());
                    }),
                ),
        )
}

/// The item's own code row. A code kept in a field already has its own running row; the field row shows it.
fn code(s: &State, t: &Theme) -> Option<El> {
    let item = &s.shared_item()?.1;
    let own = item.totp.as_deref().filter(|s| !s.trim().is_empty());
    let field = item.first_code().filter(|secret| Some(*secret) != own);
    if field.is_some_and(|secret| s.code_now(secret).is_some()) {
        return None;
    }
    // The field's code can't be read: the field row hides it, and the message stands once.
    let secret = own.or(field)?;
    Some(match s.shared_code()? {
        Ok(_) => code_row("shared-code", "One-time code", secret, s, false, t),
        Err(()) => label(
            "shared-code-bad",
            "The one-time password secret can't be read.",
            type_::STATUS,
            crate::tokens::red_text(t.dark),
        ),
    })
}

/// `None`: no shared item is open.
pub(super) fn view(s: &State, t: &Theme) -> Option<El> {
    let (entry, item) = s.shared_item()?;
    let from = format!(
        "{} · From {}",
        type_name(item.item_type),
        known(&entry.share.from_email).unwrap_or("an unknown address")
    );
    let head = row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(avatar("shared-item-initial", &item.title, 40.0, t))
        .child(
            col()
                .w(0.0)
                .grow(1.0)
                .child(
                    label("shared-item-title", &item.title, type_::TITLE, t.text).wrap_anywhere(),
                )
                .child(
                    label("shared-item-from", &from, type_::BODY_SM, t.text_secondary)
                        .wrap_anywhere(),
                ),
        );
    // Only the fields scroll when the card is higher than the window.
    let mut fields = col()
        .key("shared-item-fields")
        .w_full()
        .gap(12.0)
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        });
    for (n, f) in item.fields.iter().enumerate() {
        fields = fields.child(field_row(&format!("shared-field-{n}"), f, s, false, t));
    }
    for (si, sec) in item.sections.iter().enumerate() {
        fields = fields.child(label(
            &format!("shared-section-{si}-name"),
            &sec.name,
            type_::LABEL,
            t.text,
        ));
        for (n, f) in sec.fields.iter().enumerate() {
            let key = format!("shared-section-{si}-field-{n}");
            fields = fields.child(field_row(&key, f, s, false, t));
        }
    }
    fields = fields
        .children(code(s, t))
        .children(item.urls.iter().enumerate().map(|(n, url)| {
            plain(
                &format!("shared-url-{n}"),
                "Website",
                url,
                url.clone(),
                true,
                t,
            )
        }))
        .children((!item.notes.is_empty()).then(|| {
            plain(
                "shared-notes",
                "Notes",
                &item.notes,
                item.notes.clone(),
                false,
                t,
            )
        }))
        .children(passkey_rows_with(item, &vec![false; item.passkeys.len()], t));
    Some(
        col()
            .w_full()
            .gap(12.0)
            .shrink()
            .min_h(0.0)
            .child(head)
            .child(fields)
            .child(row().child(
                outline("shared-item-back", "Back", t).on_press(|s: &mut State| s.hide_shared()),
            )),
    )
}
