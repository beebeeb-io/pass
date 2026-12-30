//! The item area of the screens.

#[allow(unused_imports)]
use super::*;
use beebeeb_pass::model::Item;

pub(super) fn detail(s: &State, t: &Theme) -> El {
    let id = s
        .selected
        .and_then(|i| s.open.as_ref()?.items.get(i))
        .map(|(id, _)| *id);
    let pane = pane_frame(t).key(format!("item-page-{}", id.unwrap_or_default()));
    let (Some(item), Some(i)) = (s.shown_item(), s.selected) else {
        return pane.center().child(label(
            "detail-empty",
            "Select an item",
            type_::BODY,
            t.text_secondary,
        ));
    };
    if beebeeb_pass::entry_guard::is_protected(item) {
        return super::key_entry::detail(s, item, pane, t);
    }
    let pane = pane.scroll(rune::ScrollSpec {
        stick_bottom: false,
    });
    let trashed = item.trashed.is_some();
    // Actions on their own row so four buttons never push past a narrow pane.
    let actions = row().gap(8.0).flex_wrap().w_full();
    let actions = if trashed {
        actions
            .child(outline("item-restore", "Restore", t).on_press(|s: &mut State| s.restore_item()))
            .child(
                outline("item-delete", "Delete forever", t)
                    .on_press(|s: &mut State| s.delete_item()),
            )
    } else {
        let shares = s.open.as_ref().is_some_and(|o| o.may_share());
        actions
            .children(shares.then(|| {
                outline("item-share", "Share", t).on_press(|s: &mut State| s.open_share())
            }))
            .child(outline("item-send", "Send", t).on_press(|s: &mut State| s.new_send()))
            .child(outline("item-edit", "Edit", t).on_press(|s: &mut State| s.edit_item()))
            .child(outline("item-delete", "Delete", t).on_press(|s: &mut State| s.delete_item()))
    };
    let mut pane = pane
        .child(
            row()
                .gap(12.0)
                .items_center()
                .child(avatar("detail-initial", &item.title, 40.0, t))
                .child(label("detail-title", &item.title, type_::TITLE, t.text).wrap()),
        )
        .children((!s.plan_ended() && !s.only_look()).then_some(actions))
        .children(trashed.then(|| {
            label(
                "detail-trashed",
                if s.only_look() {
                    "In Trash."
                } else if s.plan_ended() {
                    "In Trash. You can restore it once you have a plan."
                } else {
                    "In Trash. Restore it to edit, share or send it."
                },
                type_::STATUS,
                t.text_secondary,
            )
            .wrap()
        }))
        .child(chips_row(type_name(item.item_type), s, t));
    for (n, f) in item.fields.iter().enumerate() {
        pane = pane.child(field_view(&format!("field-{n}"), f, s, t));
    }
    for (si, sec) in item.sections.iter().enumerate() {
        pane = pane.child(label(
            &format!("section-{si}-name"),
            &sec.name,
            type_::LABEL,
            t.text,
        ));
        for (n, f) in sec.fields.iter().enumerate() {
            pane = pane.child(field_view(&format!("section-{si}-field-{n}"), f, s, t));
        }
    }
    pane = pane
        .children(totp_rows(s, item, t))
        .children(url_rows(item, t));
    if !item.notes.is_empty() {
        pane = pane.child(
            col()
                .gap(2.0)
                .child(label(
                    "notes-name",
                    "Notes",
                    type_::CAPTION,
                    t.text_secondary,
                ))
                .child(label("notes", &item.notes, type_::BODY, t.text).wrap()),
        );
    }
    pane = pane.children(passkey_rows(item, t));
    if !item.attachments.is_empty() {
        pane = pane.child(label(
            "attach-name",
            "Attachments",
            type_::CAPTION,
            t.text_secondary,
        ));
        for (n, a) in item.attachments.iter().enumerate() {
            pane = pane.child(
                row()
                    .gap(8.0)
                    .child(
                        label(&format!("attach-{n}"), &a.name, type_::LIST_ITEM, t.text)
                            .truncate()
                            .w(0.0)
                            .grow(1.0),
                    )
                    .child(label(
                        &format!("attach-{n}-size"),
                        &size_words(a.size),
                        type_::META_MONO,
                        t.text_secondary,
                    )),
            );
        }
    }
    let _ = i;
    // Adding files and going back to an older version are edits: not on an item in Trash.
    pane.children((!trashed).then(|| super::attachments::strip(s, t)))
        .children(encrypted_footer(t))
}

/// The current one-time code, or why there is none.
pub(super) fn totp_rows(s: &State, item: &Item, t: &Theme) -> Vec<El> {
    let mut pane: Vec<El> = Vec::new();
    if let Some((code, left)) = s.totp_now() {
        let spaced = if code.len() == 6 {
            format!("{} {}", &code[..3], &code[3..])
        } else {
            code.clone()
        };
        pane.push(
            col()
                .w_full()
                .gap(2.0)
                .child(label(
                    "totp-name",
                    "One-time password",
                    type_::CAPTION,
                    t.text_secondary,
                ))
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .items_center()
                        .px(10.0)
                        .py(5.0)
                        .radius(6.0)
                        .fill(t.field)
                        .child(label("totp-code", &spaced, type_::TITLE, t.text))
                        .child(label(
                            "totp-left",
                            &format!("{left}s"),
                            type_::BODY,
                            t.text_secondary,
                        ))
                        .child(spacer())
                        .child(
                            icon_button(
                                "totp-copy",
                                "Copy",
                                IconKind::Copy,
                                t,
                                outline("totp-copy", "Copy", t),
                            )
                            .on_press_tx(move |s: &mut State, tx| {
                                s.touch();
                                copy_secret(tx, code.clone());
                                if let Some(i) = s.selected {
                                    crate::usage::record(s, i);
                                }
                            }),
                        ),
                ),
        );
    } else if item.totp.is_some() {
        pane.push(label(
            "totp-bad",
            "The one-time password secret can't be read.",
            type_::STATUS,
            crate::tokens::red_text(t.dark),
        ));
    }
    pane
}

pub(super) fn url_rows(item: &Item, t: &Theme) -> Vec<El> {
    let mut pane: Vec<El> = Vec::new();
    for (n, url) in item.urls.iter().enumerate() {
        pane.push(
            col()
                .gap(2.0)
                .child(label(
                    &format!("url-{n}-name"),
                    "Website",
                    type_::CAPTION,
                    t.text_secondary,
                ))
                .child(label(&format!("url-{n}"), url, type_::META_MONO, t.text)),
        );
    }
    pane
}

pub(super) fn passkey_rows(item: &Item, t: &Theme) -> Vec<El> {
    let mut pane: Vec<El> = Vec::new();
    for (n, p) in item.passkeys.iter().enumerate() {
        pane.push(
            col()
                .gap(2.0)
                .child(label(
                    &format!("passkey-{n}-name"),
                    "Passkey",
                    type_::CAPTION,
                    t.text_secondary,
                ))
                .child(label(
                    &format!("passkey-{n}-site"),
                    &p.rp_id,
                    type_::LIST_ITEM,
                    t.text,
                ))
                .child(label(
                    &format!("passkey-{n}-user"),
                    &p.user_name,
                    type_::BODY,
                    t.text_secondary,
                )),
        );
    }
    pane
}

#[derive(Clone, Copy)]
pub(super) enum IconKind {
    Copy,
    /// The value is hidden: press to show it.
    Eye,
    /// The value is on screen: press to hide it.
    EyeOff,
}

/// The eye, drawn from boxes; `off` strikes it through (the value is on screen, a press hides it).
pub(super) fn eye_glyph(off: bool, t: &Theme) -> El {
    let c = t.text_secondary;
    let eye = row()
        .w(16.0)
        .h(10.0)
        .radius(5.0)
        .border(1.5, c)
        .center()
        .child(el().w(4.0).h(4.0).radius(2.0).fill(c));
    let mut glyph = el().w(16.0).h(16.0).child(eye.absolute(0.0, 3.0));
    if off {
        glyph = glyph.child(
            el().w(1.5)
                .h(18.0)
                .fill(c)
                .rotate(-0.8)
                .absolute(7.25, -1.0),
        );
    }
    glyph
}

/// On macOS the copy and eye buttons are icon-only squares; elsewhere the text `fallback` button.
#[allow(unused_variables)]
pub(super) fn icon_button(key: &str, words: &str, kind: IconKind, t: &Theme, fallback: El) -> El {
    if !cfg!(target_os = "macos") {
        return fallback;
    }
    let glyph = match kind {
        IconKind::Copy => row()
            .w(12.0)
            .h(12.0)
            .radius(2.0)
            .border(1.5, t.text_secondary)
            .center()
            .child(el().w(5.0).h(5.0).radius(1.0).border(1.0, t.text_secondary)),
        IconKind::Eye => eye_glyph(false, t),
        IconKind::EyeOff => eye_glyph(true, t),
    };
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .w(28.0)
        .h(28.0)
        .center()
        .radius(6.0)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(glyph)
}

/// Type and vault chips under the title (macOS); other platforms keep the plain type caption.
pub(super) fn chips_row(type_words: &str, s: &State, t: &Theme) -> El {
    if !cfg!(target_os = "macos") {
        return label("detail-type", type_words, type_::CAPTION, t.text_secondary);
    }
    let chip = |key: &str, words: &str| {
        row()
            .h(20.0)
            .px(8.0)
            .radius(10.0)
            .center()
            .fill(t.field)
            .child(label(key, words, type_::CAPTION, t.text_secondary))
    };
    let vault_name = s.open.as_ref().map(|o| o.name.clone()).unwrap_or_default();
    row()
        .gap(6.0)
        .child(chip("detail-type", type_words))
        .child(chip("detail-vault", &vault_name))
}

/// "Encrypted on this device" footer (macOS only).
fn encrypted_footer(t: &Theme) -> Vec<El> {
    if cfg!(target_os = "macos") {
        vec![
            spacer(),
            label(
                "detail-encrypted",
                "Encrypted on this device",
                type_::STATUS,
                t.text_tertiary,
            ),
        ]
    } else {
        vec![]
    }
}

/// The words under the title of the delete question (`.t-body`).
const ASK_BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(17.0);

/// A button of such a question. Return presses the one with the focus: Rune itself only does that for Space.
/// `ring_only`: the keys press it only while its focus ring shows. A mouse press that slid off the button leaves the
/// focus on it without a ring, and must not delete at the next Return or Space.
pub(super) fn ask_button(button: El, ring_only: bool, press: fn(&mut State)) -> El {
    button
        .on_key(
            move |s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx| {
                let enter = ev.key == rune::Key::Enter;
                let space = matches!(&ev.key, rune::Key::Text(k) if k == " ");
                if !(enter || space) || ev.mods != rune::Mods::default() {
                    return false;
                }
                if ring_only && !tx.focus_visible() {
                    return true;
                }
                if space {
                    return false;
                }
                if !tx.key_repeat() {
                    press(s);
                }
                true
            },
        )
        .on_press(move |s: &mut State| press(s))
}

/// The delete question (PM-20) over a dimmed vault.
pub(super) fn delete_dialog(s: &State, t: &Theme) -> Option<El> {
    let forever = s.delete_question()?.forever;
    let name = &s.shown_item()?.title;
    let (title, body, go) = if forever {
        (
            format!("Delete \"{name}\" forever?"),
            "It is removed from every device that has this vault, and its files go too. This can't be undone.",
            "Delete forever",
        )
    } else {
        (
            format!("Move \"{name}\" to Trash?"),
            "It stays in Trash for at least 30 days. Until then you can restore it.",
            "Move to Trash",
        )
    };
    Some(ask_dialog(
        title,
        body,
        go,
        "Keep it",
        State::delete_keep,
        State::delete_confirmed,
        t,
    ))
}

/// The line under the sign-out question that opens the Beebeeb Pass entry.
pub(super) const SEE_WORDS: &str = "See your 12 words first";

/// "See your 12 words first": the board's underlined link, at the size of the sentence and in its colour.
pub(super) fn words_link(key: &str, t: &Theme, press: fn(&mut State)) -> El {
    let line = label(&format!("{key}-label"), SEE_WORDS, type_::BODY, t.text)
        .spans(vec![rune::Span::new(0, SEE_WORDS.len()).underline(t.text)]);
    let button = row()
        .key(key.to_string())
        .role("button")
        .label(SEE_WORDS.to_string())
        .focusable(true)
        .hover(t.hover)
        .child(line);
    ask_button(button, false, press)
}

/// A question before something is deleted, over the dimmed window. Escape leaves everything as it is; the
/// focus starts on that button (`stay`) and goes back to where it was afterwards.
pub(super) fn ask_dialog(
    title: String,
    body: &str,
    go: &str,
    stay: &str,
    keep: fn(&mut State),
    act: fn(&mut State),
    t: &Theme,
) -> El {
    ask_dialog_with(title, body, go, stay, keep, act, keep, false, t)
}

/// `ask_dialog` with its own answer to Escape. `focus_go`: the focus starts on `go`, for a question where `stay` is the
/// one that throws something away.
#[allow(clippy::too_many_arguments)]
pub(super) fn ask_dialog_with(
    title: String,
    body: &str,
    go: &str,
    stay: &str,
    keep: fn(&mut State),
    act: fn(&mut State),
    escape: fn(&mut State),
    focus_go: bool,
    t: &Theme,
) -> El {
    let confirm = row()
        .key("delete-confirm".to_string())
        .role("button")
        .label(go.to_string())
        .h(28.0)
        .px(12.0)
        .center()
        .radius(crate::tokens::radius::LG)
        .fill(crate::tokens::red_fill())
        .focusable(true)
        .child(label("delete-confirm-label", go, type_::BUTTON, t.white));
    let cancel = row()
        .key("delete-cancel".to_string())
        .role("button")
        .label(stay.to_string())
        .h(28.0)
        .px(12.0)
        .center()
        .radius(6.0)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(label(
            "delete-cancel-label",
            stay,
            type_::BUTTON,
            t.text_secondary,
        ));
    let (confirm, cancel) = if focus_go {
        (confirm.autofocus(), cancel)
    } else {
        (confirm, cancel.autofocus())
    };
    let card = col()
        .w(420.0)
        .radius(crate::tokens::radius::XL)
        .fill(t.card)
        .border(0.5, t.separator)
        .shadow(24.0, 70.0, rune::oklch(0.0, 0.0, 0.0).alpha(0.26))
        .child(
            col()
                .w_full()
                .px(16.0)
                .py(13.5)
                .border_sides([0.0, 0.0, 0.5, 0.0], t.separator)
                .child(label("delete-title", &title, type_::HEAD, t.text).wrap_anywhere()),
        )
        .child(
            col()
                .w_full()
                .px(16.0)
                .py(16.0)
                .gap(6.0)
                .child(label("delete-body", body, ASK_BODY, t.text_secondary).wrap()),
        )
        .child(
            row()
                .w_full()
                .px(16.0)
                .py(12.0)
                .gap(8.0)
                .border_sides([0.5, 0.0, 0.0, 0.0], t.separator)
                .child(spacer())
                .child(ask_button(cancel, focus_go, keep))
                .child(ask_button(confirm, !focus_go, act)),
        );
    col()
        .key("delete-dialog".to_string())
        .role("alertdialog")
        .label(title)
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .items_center()
        .justify_center()
        .fill(rune::oklch(0.0, 0.0, 0.0).alpha(if t.dark { 0.55 } else { 0.28 }))
        .modal(false, escape)
        .child(card)
}

/// A small red text button at the end of a row or a page. `name`: what a screen reader says.
pub(super) fn red_link(key: &str, words: &str, name: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(name.to_string())
        .h(20.0)
        .center()
        .radius(4.0)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::STATUS_STRONG,
            crate::tokens::red_text(t.dark),
        ))
}

/// `red_link` for a step that takes a while: dimmed, with nothing to press, while it runs.
pub(super) fn red_step(link: El, runs: bool, press: impl Fn(&mut State) + 'static) -> El {
    if runs {
        link.hover(rune::Color::TRANSPARENT)
            .press(rune::Color::TRANSPARENT)
            .focusable(false)
            .disabled(true)
            .opacity(super::account::DIM)
    } else {
        link.on_press(press)
    }
}

/// One field of an item: name, the value (masked when secret), reveal and copy.
pub(super) fn field_view(key: &str, f: &beebeeb_pass::model::Field, s: &State, t: &Theme) -> El {
    field_row(key, f, s, true, t)
}

/// `field_view`. `own`: a copy counts as a use of the item that is selected in the open vault.
pub(super) fn field_row(
    key: &str,
    f: &beebeeb_pass::model::Field,
    s: &State,
    own: bool,
    t: &Theme,
) -> El {
    let secret = crate::draft::is_secret(f.kind);
    let hidden = secret && !s.revealed.contains(&f.id);
    let shown = if hidden {
        "••••••••••••".to_string()
    } else {
        f.value.clone()
    };
    let id = f.id.clone();
    let value = f.value.clone();
    let mono = secret || matches!(f.kind, FieldKind::SshPublic);
    let mut line = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .px(10.0)
        .py(5.0)
        .radius(6.0)
        .fill(t.field)
        .child(
            label(
                &format!("{key}-value"),
                &shown,
                if mono {
                    type_::META_MONO
                } else {
                    type_::LIST_ITEM
                },
                t.text,
            )
            .wrap_anywhere()
            .w(0.0)
            .grow(1.0),
        );
    if secret {
        let words = if hidden { "Reveal" } else { "Hide" };
        line = line.child(
            icon_button(
                &format!("{key}-toggle"),
                words,
                if hidden {
                    IconKind::Eye
                } else {
                    IconKind::EyeOff
                },
                t,
                outline(&format!("{key}-toggle"), words, t),
            )
            .on_press(move |s: &mut State| {
                s.touch();
                if !s.revealed.remove(&id) {
                    s.revealed.insert(id.clone());
                }
            }),
        );
    }
    line = line.child(
        icon_button(
            &format!("{key}-copy"),
            "Copy",
            IconKind::Copy,
            t,
            outline(&format!("{key}-copy"), "Copy", t),
        )
        .on_press_tx(move |s: &mut State, tx| {
            s.touch();
            copy_secret(tx, value.clone());
            if let Some(i) = s.selected.filter(|_| own) {
                crate::usage::record(s, i);
            }
        }),
    );
    col()
        .w_full()
        .gap(2.0)
        .child(label(
            &format!("{key}-name"),
            &f.name,
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(line)
}

/// "12 KB" style size for the attachments list.
pub(super) fn size_words(bytes: u64) -> String {
    super::attachments::human_size(bytes)
}

#[cfg(test)]
mod tests {
    use super::size_words;

    #[test]
    fn sizes_read_in_plain_units() {
        assert_eq!(size_words(10), "10 B");
        assert_eq!(size_words(2000), "2 KB");
        assert_eq!(size_words(307_200), "307 KB");
        assert_eq!(size_words(3_000_000), "3 MB");
    }
}
