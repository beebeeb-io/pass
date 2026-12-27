//! The "Beebeeb Pass" entry: its item view (words and password hidden or shown) and the "Confirm it's you" card.

use beebeeb_pass::entry_guard::{KeyEntrySecrets, was_withheld};
use beebeeb_pass::model::{EARLIER_WORDS, Item};

use super::item::{
    IconKind, chips_row, eye_glyph, field_view, icon_button, passkey_rows, totp_rows, url_rows,
};
use super::list::{Ic, icon};
use super::local::lock_icon;
#[allow(unused_imports)]
use super::*;
use crate::app::Want;
use crate::session::OPENS_HERE;
use crate::store::type_name;

const DOTS: &str = "••••••••••••••";
const WARNING: &str =
    "Beebeeb can't read this, but anyone with these 12 words can open everything.";
const EARLIER_NOTE: &str = "These 12 words were in this entry before. They open an earlier account or vault, not this one.";
/// The entry has 12 words of this account, and also some of another.
const LOCKED_TOO: &str =
    "Another set of 12 words is kept here, locked. It opens in the account it belongs to.";
/// It has none of this account.
const LOCKED_ONLY: &str =
    "The 12 words in this entry are locked. They open only in the account they belong to.";
/// The same in a vault of somebody else.
const LOCKED_OWNER: &str =
    "These 12 words are locked with another person's account. You can't see them here.";
const WIDE: f32 = 550.0;
const MONO13: TextStyle = TextStyle::new(13.0, 400.0)
    .family(rune::tok::Family::Mono)
    .lh(17.0);

fn small_icon(key: &str, words: &str, kind: IconKind, t: &Theme) -> El {
    icon_button(key, words, kind, t, outline(key, words, t))
}

fn named(key: &str, name: &str, line: El, t: &Theme) -> El {
    col()
        .w_full()
        .gap(2.0)
        .child(label(
            &format!("{key}-name"),
            name,
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(line)
}

fn box_row(t: &Theme) -> El {
    row()
        .w_full()
        .gap(8.0)
        .items_center()
        .px(10.0)
        .py(5.0)
        .radius(6.0)
        .fill(t.field)
}

/// An envelope drawn from boxes (the Email row).
fn mail_icon(t: &Theme) -> El {
    col()
        .w(14.0)
        .h(11.0)
        .items_center()
        .radius(2.0)
        .border(1.5, t.text_secondary)
        .pt(2.0)
        .child(el().w(8.0).h(1.5).fill(t.text_secondary))
}

/// A calendar page (the Created row).
fn calendar_icon(t: &Theme) -> El {
    col()
        .w(12.0)
        .h(13.0)
        .items_center()
        .radius(2.0)
        .border(1.5, t.text_secondary)
        .pt(2.5)
        .child(el().w(12.0).h(1.5).fill(t.text_secondary))
}

/// A shield before the quiet warning.
fn shield_icon() -> El {
    el().w(11.0)
        .h(13.0)
        .corners([2.0, 2.0, 5.5, 5.5])
        .border(1.5, crate::tokens::amber())
}

/// An "i" in a ring, in the red warning.
fn info_icon(t: &Theme) -> El {
    let red = crate::tokens::red_text(t.dark);
    col()
        .w(15.0)
        .h(15.0)
        .center()
        .radius(7.5)
        .border(1.5, red)
        .gap(1.5)
        .child(el().w(1.5).h(1.5).fill(red))
        .child(el().w(1.5).h(5.0).fill(red))
}

/// Another hidden value that was taken out of the entry: there is nothing to show or copy.
fn withheld_row(key: &str, name: &str, t: &Theme) -> El {
    let line = box_row(t).child(label(
        &format!("{key}-value"),
        DOTS,
        type_::META_MONO,
        t.text,
    ));
    named(key, name, line, t)
}

/// A plain value of the entry, with Copy.
fn value_row(
    key: &str,
    name: &str,
    lead: Option<El>,
    value: String,
    style: TextStyle,
    t: &Theme,
) -> El {
    let mut line = box_row(t);
    if let Some(x) = lead {
        line = line.child(x);
    }
    line = line
        .child(
            label(&format!("{key}-value"), &value, style, t.text)
                .wrap_anywhere()
                .w(0.0)
                .grow(1.0),
        )
        .child(
            small_icon(&format!("{key}-copy"), "Copy", IconKind::Copy, t).on_press_tx(
                move |s: &mut State, tx| {
                    s.touch();
                    copy_secret(tx, value.clone());
                },
            ),
        );
    named(key, name, line, t)
}

/// An outline button of the word grid, with its icon.
fn grid_button(key: &str, words: &str, glyph: El, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(28.0)
        .px(14.0)
        .gap(6.0)
        .center()
        .radius(6.0)
        .fill(t.paper)
        .border(1.0, t.card_border)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(glyph)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LIST_ITEM,
            t.text,
        ))
}

/// The two squares of Copy.
fn copy_icon(t: &Theme) -> El {
    row()
        .w(12.0)
        .h(12.0)
        .radius(2.0)
        .border(1.5, t.text_secondary)
        .center()
        .child(el().w(5.0).h(5.0).radius(1.0).border(1.0, t.text_secondary))
}

/// A secret of the entry: masked until confirmed. Copy while hidden confirms first and does not show.
fn secret(key: &str, name: &str, value: Option<String>, t: &Theme) -> El {
    let password = name == "Password";
    let copy = if password {
        Want::CopyPassword
    } else {
        Want::CopyWords
    };
    let shown = value.is_some();
    let (words, eye) = if shown {
        ("Hide", IconKind::EyeOff)
    } else {
        ("Reveal", IconKind::Eye)
    };
    let mut line = box_row(t)
        .child(
            label(
                &format!("{key}-value"),
                value.as_deref().unwrap_or(DOTS),
                type_::META_MONO,
                t.text,
            )
            .wrap_anywhere()
            .w(0.0)
            .grow(1.0),
        )
        .child(
            small_icon(&format!("{key}-toggle"), words, eye, t).on_press(move |s: &mut State| {
                if shown {
                    s.key_hide();
                } else {
                    s.key_open(Want::Show);
                }
            }),
        );
    line = line.child(
        small_icon(&format!("{key}-copy"), "Copy", IconKind::Copy, t).on_press_tx(
            move |s: &mut State, tx| {
                if shown {
                    s.key_copy_shown(tx, password);
                } else {
                    s.key_open(copy);
                }
            },
        ),
    );
    named(key, name, line, t)
}

/// 12 words in a numbered grid; `key` starts the keys of its cells.
fn word_cells(key: &str, words: &str, t: &Theme) -> El {
    let mut cells = el().w_full().equal_columns(3).gap(6.0);
    for (n, word) in words.split_whitespace().enumerate() {
        cells = cells.child(
            row()
                .h(34.0)
                .px(10.0)
                .gap(6.0)
                .items_center()
                .radius(8.0)
                .fill(t.field)
                .border(1.0, t.card_border)
                .child(
                    // A fixed column, so words under 10 and over line up.
                    label(
                        &format!("{key}-{n}-n"),
                        &(n + 1).to_string(),
                        type_::KBD,
                        t.text_tertiary,
                    )
                    .w(16.0),
                )
                .child(label(&format!("{key}-{n}"), word, MONO13, t.text)),
        );
    }
    cells
}

/// A quiet line under the words, over the whole width.
fn small_note(key: &str, words: &str, t: &Theme) -> El {
    label(key, words, type_::STATUS, t.text_secondary).wrap()
}

/// 12 words that only another account's key opens: a lock and what it means.
fn locked_line(words: &str, t: &Theme) -> El {
    row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(lock_icon(t))
        .child(small_note("entry-locked", words, t).w(0.0).grow(1.0))
}

/// The 12 words that were in this entry before: one row until confirmed, then each set in its own grid. Show asks for
/// everything the entry holds at once; Copy is there only when they are shown.
fn earlier_words(secrets: Option<&KeyEntrySecrets>, t: &Theme) -> El {
    let note = small_note("earlier-note", EARLIER_NOTE, t);
    let Some(secrets) = secrets else {
        let line = box_row(t)
            .child(
                label("earlier-value", DOTS, type_::META_MONO, t.text)
                    .w(0.0)
                    .grow(1.0),
            )
            .child(
                small_icon("earlier-toggle", "Reveal", IconKind::Eye, t)
                    .on_press(|s: &mut State| s.key_open(Want::Show)),
            );
        return col()
            .w_full()
            .gap(6.0)
            .child(named("earlier", EARLIER_WORDS, line, t))
            .child(note);
    };
    let mut out = col().w_full().gap(8.0).child(label(
        "earlier-name",
        EARLIER_WORDS,
        type_::CAPTION,
        t.text_secondary,
    ));
    for (n, words) in secrets.earlier.iter().enumerate() {
        out = out
            .child(word_cells(&format!("earlier-{n}"), words, t))
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(
                        grid_button(&format!("earlier-{n}-copy"), "Copy", copy_icon(t), t)
                            .on_press_tx(move |s: &mut State, tx| s.key_copy_earlier(tx, n)),
                    )
                    .child(
                        grid_button(&format!("earlier-{n}-hide"), "Hide", eye_glyph(true, t), t)
                            .on_press(|s: &mut State| s.key_hide()),
                    ),
            );
    }
    out.child(note)
}

/// The 12 words of the entry, with Copy and Hide.
fn grid(words: &str, t: &Theme) -> El {
    col()
        .w_full()
        .gap(8.0)
        .child(label(
            "words-name",
            "Master key",
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(word_cells("word", words, t))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    grid_button("words-copy", "Copy", copy_icon(t), t)
                        .on_press_tx(|s: &mut State, tx| s.key_copy_shown(tx, false)),
                )
                .child(
                    grid_button("words-hide", "Hide", eye_glyph(true, t), t)
                        .on_press(|s: &mut State| s.key_hide()),
                )
                .child(
                    label(
                        "words-note",
                        "Hidden again when you leave this item or Pass.",
                        type_::CAPTION,
                        t.text_secondary,
                    )
                    .wrap()
                    .w(0.0)
                    .grow(1.0),
                ),
        )
        .child(
            row()
                .w_full()
                .px(14.0)
                .py(11.0)
                .radius(10.0)
                .fill(crate::tokens::red_fill().alpha(0.14))
                .gap(10.0)
                .items_center()
                .child(info_icon(t))
                .child(
                    label("words-warning", WARNING, type_::BODY, t.text)
                        .wrap()
                        .grow(1.0),
                ),
        )
}

fn server_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.trim_end_matches('/')
}

/// The entry's item view. No Edit, Share, Send, History, Fill or Delete: it cannot be deleted, only taken out of
/// Trash.
pub(super) fn detail(s: &State, item: &Item, pane: El, t: &Theme) -> El {
    let secrets = s.entry_secrets();
    let has_words = s.entry_holds("Master key");
    let mut body = col().w_full().max_w(WIDE).gap(12.0).child(
        row()
            .w_full()
            .gap(12.0)
            .items_center()
            .child(
                row()
                    .w(44.0)
                    .h(44.0)
                    .center()
                    .radius(10.0)
                    .fill(t.selection_row)
                    .child(icon(Ic::Person, t.text_secondary)),
            )
            .child(
                col()
                    .w(0.0)
                    .grow(1.0)
                    .gap(4.0)
                    .child(label("detail-title", &item.title, type_::TITLE, t.text).wrap())
                    .child(chips_row(type_name(item.item_type), s, t)),
            )
            .children((s.shown_in_trash() && !s.plan_ended()).then(|| {
                outline("item-restore", "Restore", t).on_press(|s: &mut State| s.restore_item())
            })),
    );
    // After Go offline the entry still holds the account the vault came from; it is not in use here. Its 12 words are that
    // account's too, unless they open this vault.
    let earlier = |n: &str| n == EARLIER_WORDS || matches!(n, "Email" | "User ID" | "API base");
    let first = item.fields.iter().position(|f| earlier(&f.name));
    let first = first.filter(|_| s.is_local());
    let opens = item.extra.get(OPENS_HERE).and_then(|v| v.as_bool()) == Some(true);
    let earlier_label = || {
        label(
            "earlier-account",
            "Your earlier account",
            type_::LABEL,
            t.text,
        )
    };
    if first.is_some() && !opens {
        body = body.child(earlier_label());
    }
    if has_words {
        body = body.child(match secrets {
            Some(x) => grid(&x.words, t),
            None => secret("words", "Master key", None, t),
        });
    }
    if s.entry_locked() {
        let received = s.open.as_ref().is_some_and(|o| o.received);
        let words = match (has_words, received) {
            (true, _) => LOCKED_TOO,
            (false, true) => LOCKED_OWNER,
            (false, false) => LOCKED_ONLY,
        };
        body = body.child(locked_line(words, t));
    }
    let mut earlier_drawn = false;
    for (n, f) in item.fields.iter().enumerate() {
        let key = format!("field-{n}");
        if opens && first == Some(n) {
            body = body.child(earlier_label());
        }
        match f.name.as_str() {
            "Master key" => {}
            // All of them stand in the place of the first.
            EARLIER_WORDS if was_withheld(item, f) => {
                if !std::mem::replace(&mut earlier_drawn, true) {
                    body = body.child(earlier_words(secrets, t));
                }
            }
            "Password" => {
                if s.entry_holds("Password") {
                    let value = secrets.and_then(|x| x.password.as_ref().map(|p| p.to_string()));
                    body = body.child(secret("password", "Password", value, t));
                }
            }
            _ if was_withheld(item, f) => body = body.child(withheld_row(&key, &f.name, t)),
            // A PIN, an SSH private key: hidden, but the screens do hold the value, so it has the eye and Copy.
            _ if crate::draft::is_secret(f.kind) => body = body.child(field_view(&key, f, s, t)),
            "Email" => {
                let value = f.value.clone();
                body = body.child(value_row(
                    &key,
                    "Email",
                    Some(mail_icon(t)),
                    value,
                    type_::LIST_ITEM,
                    t,
                ));
            }
            "User ID" => {
                let value = f.value.clone();
                body = body.child(value_row(&key, "User ID", None, value, type_::META_MONO, t));
            }
            "API base" => {
                let server = server_of(&f.value).to_string();
                body = body.child(value_row(&key, "Server", None, server, type_::META_MONO, t));
            }
            "Created" => {
                let words = f
                    .value
                    .parse::<i64>()
                    .map_or_else(|_| f.value.clone(), super::history::when);
                let line = box_row(t).child(calendar_icon(t)).child(label(
                    &format!("{key}-value"),
                    &words,
                    type_::META_MONO,
                    t.text,
                ));
                body = body.child(named(&key, "Created", line, t));
            }
            _ => body = body.child(field_view(&key, f, s, t)),
        }
    }
    // Not in the drawn frames, but an older app could put these on the entry: they stay reachable.
    for (si, sec) in item.sections.iter().enumerate() {
        body = body.child(label(
            &format!("section-{si}-name"),
            &sec.name,
            type_::LABEL,
            t.text,
        ));
        for (n, field) in sec.fields.iter().enumerate() {
            let key = format!("section-{si}-field-{n}");
            body = body.child(if was_withheld(item, field) {
                withheld_row(&key, &field.name, t)
            } else {
                field_view(&key, field, s, t)
            });
        }
    }
    body = body
        .children(totp_rows(s, item, t))
        .children(url_rows(item, t))
        .children(passkey_rows(item, t));
    if !item.attachments.is_empty() {
        let words = format!("Attachments ({})", item.attachments.len());
        body = body.child(row().child(
            outline("item-attachments", &words, t).on_press(|s: &mut State| s.open_attachments()),
        ));
    }
    if !item.notes.is_empty() {
        body = body.child(named(
            "notes",
            "Notes",
            label("notes", &item.notes, type_::BODY, t.text).wrap(),
            t,
        ));
    }
    if has_words && secrets.is_none() {
        body = body.child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(shield_icon())
                .child(
                    label("entry-warning", WARNING, type_::STATUS, t.text_secondary)
                        .wrap()
                        .w(0.0)
                        .grow(1.0),
                ),
        );
    }
    pane.child(body).scroll(rune::ScrollSpec {
        stick_bottom: false,
    })
}

/// "Confirm it's you", a sheet from the top of the window over a dimmed vault.
pub(super) fn confirm_card(s: &State, t: &Theme) -> El {
    let Some(ask) = &s.key_ui.ask else {
        return el().h(0.0);
    };
    let which = if s.is_local() {
        "vault password"
    } else {
        "account password"
    };
    let has_words = s.entry_holds("Master key");
    let has_password = s.entry_holds("Password");
    // Beside the words of the entry itself the earlier ones are part of the same question.
    let has_earlier = !has_words && s.entry_holds(EARLIER_WORDS);
    let (what, go_words) = match ask.want {
        Want::Show if has_words && has_password => {
            ("show your master key and saved password", "Show both")
        }
        Want::Show if has_earlier && has_password => (
            "show your earlier master key and saved password",
            "Show both",
        ),
        Want::Show if has_password => ("show your saved password", "Show password"),
        Want::Show if has_earlier => ("show your earlier master key", "Show earlier master key"),
        Want::Show => ("show your master key", "Show master key"),
        Want::CopyWords => ("copy your master key", "Copy master key"),
        Want::CopyPassword => ("copy your saved password", "Copy password"),
    };
    let ready = !s.key_ui.password.text.is_empty() && !s.busy;
    let go_words = if s.key_ui.checking {
        "Checking…"
    } else {
        go_words
    };
    let mut go = primary("confirm-go", go_words, t).h(28.0).w(0.0).grow(1.0);
    if ready {
        go = go.on_press(|s: &mut State| s.key_submit_password());
    }
    let (peek, eye) = if s.key_ui.peek {
        ("Hide", IconKind::EyeOff)
    } else {
        ("Reveal", IconKind::Eye)
    };
    let input = row()
        .h(30.0)
        .px(10.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .fill(t.field)
        .border(
            1.0,
            if s.key_ui.problem.is_some() {
                crate::tokens::red_text(t.dark)
            } else {
                t.card_border
            },
        )
        .focus_within_ring(2.0, 0.0, crate::tokens::amber())
        .child(lock_icon(t))
        .child(
            text_input(&s.key_ui.password, type_::LIST_ITEM)
                .on_edit(|s: &mut State| &mut s.key_ui.password)
                .on_submit(|s: &mut State, _: &mut rune::Tx| s.key_submit_password())
                .caret(t.text, t.accent_wash)
                .key("confirm-password".to_string())
                .label("Password".to_string())
                .single_line()
                .color(t.text)
                .grow(1.0)
                .autofocus(),
        )
        .child(
            small_icon("confirm-peek", peek, eye, t)
                .h(24.0)
                .on_press(|s: &mut State| s.key_peek()),
        );
    let mut field = named("confirm-field", "Password", input, t).gap(6.0);
    if let Some(words) = &s.key_ui.problem {
        field = field.child(
            label(
                "confirm-problem",
                words,
                type_::STATUS,
                crate::tokens::red_text(t.dark),
            )
            .wrap(),
        );
    }
    let mut card = col()
        .w(400.0)
        // A sheet hanging from the top of the window: square where it meets it.
        .corners([0.0, 0.0, 14.0, 14.0])
        .fill(t.card)
        .border(0.5, t.separator)
        .shadow(12.0, 40.0, t.shadow_menu)
        .px(18.0)
        .py(18.0)
        .gap(12.0)
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(label("confirm-heading", "Confirm it's you", H1, t.text))
                .child(
                    label(
                        "confirm-why",
                        &format!("Enter your {which} to {what}."),
                        type_::BODY,
                        t.text_secondary,
                    )
                    .wrap(),
                ),
        )
        .child(field);
    if s.key_platform() {
        let words = format!("Confirm with {} instead", crate::platform::unlock_name());
        card = card.child(
            row()
                .key("confirm-platform".to_string())
                .role("button")
                .label(words.clone())
                .focusable(true)
                .child(
                    col()
                        .child(label("confirm-platform-label", &words, type_::BODY, t.text))
                        .child(el().h(1.0).fill(t.text)),
                )
                .on_press(|s: &mut State| s.key_use_platform()),
        );
    }
    card = card.child(
        row()
            .w_full()
            .gap(8.0)
            .child(
                outline("confirm-dismiss", "Cancel", t)
                    .h(28.0)
                    .w(0.0)
                    .grow(1.0)
                    .on_press(|s: &mut State| s.key_cancel()),
            )
            .child(go),
    );
    col()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .items_center()
        // `--kit-scrim`.
        .fill(rune::oklch(0.0, 0.0, 0.0).alpha(if t.dark { 0.55 } else { 0.28 }))
        .modal(false, |s: &mut State| s.key_cancel())
        .child(card)
}
