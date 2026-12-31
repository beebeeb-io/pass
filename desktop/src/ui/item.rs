//! The item area of the screens.

#[allow(unused_imports)]
use super::*;
use beebeeb_pass::model::Item;
use beebeeb_pass::totp::Totp;
use super::icons;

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
    let has_pw = has_password(item);
    if !has_pw {
        pane = pane.children(passkey_rows(item, t));
    }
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
    if has_pw {
        pane = pane.children(passkey_rows(item, t));
    }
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

/// The item's own one-time code: the current code, or why there is none.
pub(super) fn totp_rows(s: &State, item: &Item, t: &Theme) -> Vec<El> {
    let mut pane: Vec<El> = Vec::new();
    if let Some(secret) = item.totp.as_deref().filter(|s| !s.trim().is_empty()) {
        if Totp::parse(secret).is_ok() {
            pane.push(code_row("totp", "One-time code", secret, s, true, t));
        } else {
            pane.push(label(
                "totp-bad",
                "The one-time password secret can't be read.",
                type_::STATUS,
                crate::tokens::red_text(t.dark),
            ));
        }
    }
    pane
}

/// One code of an item under its own name: the code of this moment grouped, Copy and the seconds that are left.
/// Copy takes the code of this moment, never the secret. `own`: a copy counts as a use of the item that is selected.
pub(super) fn code_row(key: &str, name: &str, secret: &str, s: &State, own: bool, t: &Theme) -> El {
    let named = label(&format!("{key}-name"), name, type_::CAPTION, t.text_secondary);
    let Some((code, left, _period)) = s.code_now(secret) else {
        return col().w_full().gap(2.0).child(named).child(label(
            &format!("{key}-bad"),
            "The one-time password secret can't be read.",
            type_::STATUS,
            crate::tokens::red_text(t.dark),
        ));
    };
    let red = left <= 5;
    let seconds_ink = if red {
        crate::tokens::red_text(t.dark)
    } else {
        t.text_secondary
    };
    let secret_at = secret.to_string();
    let line = row()
        .w_full()
        .gap(12.0)
        .items_center()
        .px(10.0)
        .py(5.0)
        .radius(6.0)
        .fill(t.field)
        .child(label(
            &format!("{key}-code"),
            &grouped_code(&code),
            type_::META_MONO,
            t.text,
        ))
        .child(spacer())
        .child(
            icon_button(&format!("{key}-copy"), "Copy", IconKind::Copy, t).on_press_tx(
                move |s: &mut State, tx| {
                    s.touch();
                    if let Some((code, _, _)) = s.code_now(&secret_at) {
                        copy_secret(tx, code);
                    }
                    if own && let Some(i) = s.selected {
                        crate::usage::record(s, i);
                    }
                },
            ),
        )
        .child(
            row()
                .key(format!("{key}-left"))
                .h(22.0)
                .px(8.0)
                .center()
                .radius(11.0)
                .fill(if red {
                    crate::tokens::red_fill().alpha(0.12)
                } else {
                    t.card
                })
                .child(label(
                    &format!("{key}-left-text"),
                    &format!("{left}s"),
                    type_::META_MONO,
                    seconds_ink,
                )),
        );
    col().w_full().gap(2.0).child(named).child(line)
}

/// "482 913": the digits in groups of three, four by four for an eight-digit code.
fn grouped_code(code: &str) -> String {
    let digits: Vec<char> = code.chars().collect();
    let step = if digits.len() == 8 { 4 } else { 3 };
    digits
        .chunks(step)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn url_rows(item: &Item, t: &Theme) -> Vec<El> {
    let mut pane: Vec<El> = Vec::new();
    for (n, url) in item.urls.iter().enumerate() {
        pane.push(passkey_value_row(&format!("url-{n}"), "Website", Some(&icons::GLOBE), url, true, t));
    }
    pane
}

pub(super) fn passkey_rows(item: &Item, t: &Theme) -> Vec<El> {
    let shown = vec![true; item.passkeys.len()];
    passkey_rows_with(item, &shown, t)
}

/// `stored`: false for a passkey of an item somebody shared, which is not under this person's vault key.
pub(super) fn passkey_rows_with(item: &Item, stored: &[bool], t: &Theme) -> Vec<El> {
    let mut pane: Vec<El> = Vec::new();
    for (n, p) in item.passkeys.iter().enumerate() {
        let mut block = col().w_full().gap(8.0).child(
            row()
                .gap(6.0)
                .items_center()
                .child(icons::draw(&icons::PASSKEY, 16.0, t.text_secondary))
                .child(label(
                    &format!("passkey-{n}-name"),
                    "Passkey",
                    type_::LABEL,
                    t.text,
                )),
        );
        block = block.child(passkey_value_row(
            &format!("passkey-{n}-site"),
            "Website",
            None,
            &p.rp_id,
            true,
            t,
        ));
        if !username_on_page(item, &p.user_name) {
            block = block.child(passkey_value_row(
                &format!("passkey-{n}-user"),
                "Username",
                Some(if p.user_name.contains('@') { &icons::MAIL } else { &icons::PERSON }),
                &p.user_name,
                false,
                t,
            ));
        }
        block = block.child(
            col()
                .w_full()
                .gap(2.0)
                .child(label(
                    &format!("passkey-{n}-created-name"),
                    "Created",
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
                        .child(icons::draw(&icons::CALENDAR, 14.0, t.text_secondary))
                        .child(label(
                            &format!("passkey-{n}-created"),
                            &super::history::when(p.created),
                            type_::META_MONO,
                            t.text,
                        )),
                ),
        );
        if stored.get(n).copied().unwrap_or(true) {
            block = block.child(
                row()
                    .w_full()
                    .gap(10.0)
                    .items_start()
                    .px(12.0)
                    .py(10.0)
                    .radius(8.0)
                    .fill(t.accent_wash)
                    .child(icons::draw(&icons::SHIELD, 16.0, t.accent_deep))
                    .child(
                        col()
                            .w(0.0)
                            .grow(1.0)
                            .gap(2.0)
                            .child(label(
                                &format!("passkey-{n}-stored"),
                                "Stored encrypted",
                                type_::BODY_SEMI,
                                t.text,
                            ))
                            .child(
                                label(
                                    &format!("passkey-{n}-why"),
                                    "The passkey's private key is encrypted with your vault key. Beebeeb can't use it or read it.",
                                    type_::BODY,
                                    t.text_secondary,
                                )
                                .wrap(),
                            ),
                    ),
            );
        }
        pane.push(block);
    }
    pane
}

fn passkey_value_row(key: &str, name: &str, icon: Option<&'static rune::Icon>, value: &str, mono: bool, t: &Theme) -> El {
    let value = value.to_string();
    let copy = value.clone();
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
                .children(icon.map(|i| icons::draw(i, 14.0, t.text_secondary)))
                .child(
                    label(
                        key,
                        &value,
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
                )
                .child(
                    icon_button(&format!("{key}-copy"), "Copy", IconKind::Copy, t).on_press_tx(
                        move |s: &mut State, tx| {
                            s.touch();
                            copy_secret(tx, copy.clone());
                        },
                    ),
                ),
        )
}

/// The user name stands on the page already (a plain field with the same value): no second row for it.
fn username_on_page(item: &Item, user_name: &str) -> bool {
    let user_name = user_name.trim();
    if user_name.is_empty() {
        return true;
    }
    item.fields
        .iter()
        .chain(item.sections.iter().flat_map(|s| s.fields.iter()))
        .any(|f| !crate::draft::is_secret(f.kind) && f.value.trim() == user_name)
}

/// It has a hidden value that is filled in: a password on the page.
pub(super) fn has_password(item: &Item) -> bool {
    item.fields
        .iter()
        .chain(item.sections.iter().flat_map(|s| s.fields.iter()))
        .any(|f| f.kind == FieldKind::Hidden && !f.value.trim().is_empty())
}

#[derive(Clone, Copy)]
pub(super) enum IconKind {
    Copy,
    /// The value is hidden: press to show it.
    Eye,
    /// The value is on screen: press to hide it.
    EyeOff,
}

/// A square of 28 with the icon of the action: Copy or the eye. `words` is its label and its tooltip, on every system.
pub(super) fn icon_button(key: &str, words: &str, kind: IconKind, t: &Theme) -> El {
    let glyph: &'static rune::Icon = match kind {
        IconKind::Copy => &icons::COPY,
        IconKind::Eye => &icons::EYE,
        IconKind::EyeOff => &icons::EYE_OFF,
    };
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .help(words.to_string())
        .w(28.0)
        .h(28.0)
        .center()
        .radius(6.0)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(icons::draw(glyph, 16.0, t.text_secondary))
}

/// Type and vault chips under the title, the same on every system.
pub(super) fn chips_row(type_words: &str, s: &State, t: &Theme) -> El {
    let chip = |key: &str, words: &str| {
        row()
            .h(20.0)
            .px(8.0)
            .radius(10.0)
            .center()
            .fill(t.field)
            .child(label(key, words, type_::CAPTION, t.text_secondary).truncate())
    };
    let vault_name = s.open.as_ref().map(|o| o.name.clone()).unwrap_or_default();
    row()
        .w_full()
        .gap(6.0)
        .child(chip("detail-type", type_words))
        .child(chip("detail-vault", &vault_name).shrink())
}

/// The footer of an item: "Encrypted on this device. Beebeeb can't read this item." with the shield.
fn encrypted_footer(t: &Theme) -> Vec<El> {
    vec![
        spacer(),
        row()
            .w_full()
            .gap(6.0)
            .items_center()
            .child(icons::draw(&icons::SHIELD, 14.0, t.accent_deep))
            .child(
                label(
                    "detail-encrypted",
                    "Encrypted on this device. Beebeeb can't read this item.",
                    type_::STATUS,
                    t.text_tertiary,
                )
                .wrap()
                .w(0.0)
                .grow(1.0),
            ),
    ]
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
    // A one-time code that can be read is drawn as a code: the code of this moment, never hidden.
    if f.kind == FieldKind::Otp && Totp::parse(&f.value).is_ok() {
        return code_row(key, &f.name, &f.value, s, own, t);
    }
    let secret = crate::draft::is_secret(f.kind);
    let hidden = secret && !s.revealed.contains(&f.id);
    let shown = if hidden {
        "••••••••••••".to_string()
    } else {
        f.value.clone()
    };
    let icon = if hidden { None } else { field_icon(f) };
    let id = f.id.clone();
    let value = f.value.clone();
    let mono = secret || matches!(f.kind, FieldKind::SshPublic);
    let mut line = row().key(key.to_string()).w_full()
        .gap(8.0)
        .items_center()
        .px(10.0)
        .py(5.0)
        .radius(6.0)
        .fill(t.field);
    if let Some(icon) = icon {
        line = line.child(icons::draw(icon, 14.0, t.text_secondary));
    }
    line = line.child(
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
        icon_button(&format!("{key}-copy"), "Copy", IconKind::Copy, t).on_press_tx(
            move |s: &mut State, tx| {
                s.touch();
                copy_secret(tx, value.clone());
                if let Some(i) = s.selected.filter(|_| own) {
                    crate::usage::record(s, i);
                }
            },
        ),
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

/// The icon before a shown value: an address an envelope, a user name a person, a website a globe, a date a calendar.
/// A hidden value has none.
fn field_icon(f: &beebeeb_pass::model::Field) -> Option<&'static rune::Icon> {
    match f.kind {
        FieldKind::Url => Some(&icons::GLOBE),
        FieldKind::Date | FieldKind::Month => Some(&icons::CALENDAR),
        FieldKind::Email => Some(&icons::MAIL),
        FieldKind::Text if is_user_name(&f.name) => Some(if f.value.contains('@') {
            &icons::MAIL
        } else {
            &icons::PERSON
        }),
        _ => None,
    }
}

pub(super) fn is_user_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("user") || n.contains("login") || n.contains("email") || n.contains("e-mail")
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
