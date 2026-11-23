//! The offline-vault screens: create (password, platform unlock, recovery phrase, import) and show the phrase.

#[allow(unused_imports)]
use super::*;
use crate::app::LocalStep;
use beebeeb_pass::local::LocalRoot;

pub(super) fn view(s: &State, t: &Theme) -> El {
    let u = &s.local;
    let body = match u.step {
        LocalStep::Password => password(s, t),
        LocalStep::Platform => platform(s, t),
        LocalStep::Phrase => phrase(s, t),
        LocalStep::Confirm => confirm(s, t),
        LocalStep::Import => import_step(s, t),
        LocalStep::Reveal => reveal(s, t),
        LocalStep::Shown => shown(s, t),
    };
    auth_card(t, body)
}

fn title(key: &str, words: &str, t: &Theme) -> El {
    label(key, words, H1, t.text).wrap()
}

fn lede(key: &str, words: &str, t: &Theme) -> El {
    label(key, words, type_::BODY, t.text_secondary).wrap()
}

fn link(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .focusable(true)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::CAPTION,
            t.text_secondary,
        ))
}

/// A padlock drawn from boxes: shackle over a body (the field icon in the frames).
pub(super) fn lock_icon(t: &Theme) -> El {
    col()
        .items_center()
        .child(el().w(7.0).h(6.0).radius(3.0).border(1.5, t.text_tertiary))
        .child(el().w(12.0).h(8.0).radius(2.0).border(1.5, t.text_tertiary))
}

/// An eye drawn from boxes; `off` strikes it through.
fn eye_icon(off: bool, t: &Theme) -> El {
    let c = if off { t.text } else { t.text_secondary };
    row()
        .w(16.0)
        .h(10.0)
        .radius(5.0)
        .border(1.5, c)
        .center()
        .child(el().w(4.0).h(4.0).radius(2.0).fill(c))
}

/// A labelled field with a padlock in front and an optional control behind (the frames' password fields).
pub(super) fn icon_field(
    key: &str,
    name: &str,
    hint: &str,
    edit: &TextEdit,
    t: &Theme,
    access: impl super::Access,
    submit: impl Fn(&mut State, &mut rune::Tx) + 'static,
    trailing: Option<El>,
) -> El {
    let mut r = row()
        .h(36.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(t.field)
        .border(1.0, t.card_border)
        .child(lock_icon(t))
        .child(
            text_input(edit, type_::LIST_ITEM)
                .on_edit(access)
                .on_submit(submit)
                .key(key.to_string())
                .label(name.to_string())
                .single_line()
                .color(t.text)
                .placeholder(hint.to_string(), t.text_tertiary)
                .grow(1.0),
        );
    if let Some(x) = trailing {
        r = r.child(x);
    }
    col()
        .gap(4.0)
        .child(label(
            &format!("{key}-name"),
            name,
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(r)
}

/// Whether the two password fields show their characters. Read by the password step only.
static SHOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn shown_now() -> bool {
    SHOW.load(std::sync::atomic::Ordering::Relaxed)
}

fn set_shown(on: bool) {
    SHOW.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// "‹ Back" above the step bar, as in the frames.
fn back_top(key: &str, t: &Theme) -> El {
    link(key, "‹  Back", t)
}

/// The frames' step bar: filled segments up to `n`, then "n of N" and the step's name.
fn step_bar(n: usize, name: &str, t: &Theme) -> El {
    const TOTAL: usize = 5;
    let mut bar = row().key("local-steps").gap(4.0).items_center();
    for i in 0..TOTAL {
        bar =
            bar.child(
                el().grow(1.0)
                    .h(2.0)
                    .radius(1.0)
                    .fill(if i < n { t.text } else { t.hover }),
            );
    }
    col().gap(6.0).child(
        row()
            .gap(10.0)
            .items_center()
            .child(bar.grow(1.0))
            .child(label(
                "local-step-n",
                &format!("{n} of {TOTAL}"),
                type_::CAPTION_MONO_SM,
                t.text_secondary,
            ))
            .child(label(
                "local-step-name",
                name,
                type_::CAPTION,
                t.text_secondary,
            )),
    )
}

/// The disabled look of a primary action: same shape, washed out, no press.
fn primary_off(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(32.0)
        .px(16.0)
        .center()
        .radius(6.0)
        .fill(t.hover)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LABEL,
            t.text_tertiary,
        ))
}

/// Four segments, filled up to the strength level of `password_check`.
fn meter(password: &str, t: &Theme) -> El {
    let level = if password.is_empty() {
        0
    } else {
        usize::from(LocalRoot::password_check(password).strength.level())
    };
    let lit = if level >= 3 { t.green } else { t.accent };
    let words = match level {
        0 => "",
        1 => "Too short.",
        2 => "Fair.",
        3 => "Good.",
        _ => "Strong.",
    };
    let mut bar = row().gap(4.0).h(4.0).grow(1.0);
    for i in 0..4 {
        bar = bar.child(el().grow(1.0).h(4.0).radius(2.0).fill(if i < level {
            lit
        } else {
            t.hover
        }));
    }
    row()
        .key("local-meter")
        .gap(10.0)
        .items_center()
        .child(bar)
        .child(label(
            "local-meter-label",
            words,
            type_::CAPTION,
            t.text_secondary,
        ))
}

fn password(s: &State, t: &Theme) -> El {
    let u = &s.local;
    let ok = u.password_ok();
    let hint = if u.password.text.is_empty() {
        String::new()
    } else {
        u.password_hint()
    };
    let shown = shown_now();
    // The reveal is the view's alone: a copy shows the characters, the state's own edit stays masked.
    let (mut pw, mut cf) = (u.password.clone(), u.confirm.clone());
    pw.set_revealed(shown);
    cf.set_revealed(shown);
    let eye = row()
        .key("local-eye")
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
        .child(eye_icon(shown, t))
        .on_press(|s: &mut State| {
            let _ = s;
            set_shown(!shown_now());
        });
    col()
        .gap(12.0)
        .child(back_top("local-back", t).on_press(|s: &mut State| {
            set_shown(false);
            s.go_welcome()
        }))
        .child(step_bar(1, "Password", t))
        .child(title("title", "Set a password", t))
        .child(lede(
            "lede",
            "It unlocks your vault on this computer. Beebeeb can't reset this password. Keep it safe.",
            t,
        ))
        .child(icon_field(
            "local-password",
            "Password",
            "At least 10 characters",
            &pw,
            t,
            |s: &mut State| &mut s.local.password,
            |_: &mut State, _| {},
            Some(eye),
        ))
        .child(meter(&u.password.text, t))
        .child(icon_field(
            "local-confirm",
            "Confirm password",
            "Type it again",
            &cf,
            t,
            |s: &mut State| &mut s.local.confirm,
            |s: &mut State, _| {
                set_shown(false);
                s.local_password_next()
            },
            None,
        ))
        .child(label("local-hint", &hint, type_::STATUS, t.text_secondary).wrap())
        .child(problem(s, t))
        .child(if ok && !s.busy {
            primary("local-continue", "Continue", t).on_press(|s: &mut State| {
                set_shown(false);
                s.local_password_next()
            })
        } else {
            primary_off("local-continue", if s.busy { "Creating…" } else { "Continue" }, t)
        })
}

fn platform(s: &State, t: &Theme) -> El {
    let name = crate::platform::unlock_name();
    let use_words = if s.busy {
        "Creating…".to_string()
    } else {
        format!("Use {name}")
    };
    col()
        .gap(12.0)
        .child(step_bar(2, "Unlock", t))
        .child(title("title", &format!("Unlock with {name}?"), t))
        .child(lede(
            "lede",
            &format!(
                "Open the vault on {} with {name}. Your password stays as the fallback.",
                crate::platform::device_name()
            ),
            t,
        ))
        .child(problem(s, t))
        .child(
            primary("local-hello-on", &use_words, t).on_press(|s: &mut State| s.local_create(true)),
        )
        .child(
            outline("local-hello-off", "Not now", t)
                .on_press(|s: &mut State| s.local_create(false)),
        )
}

/// Twelve numbered words, three per row.
fn word_grid(words: &[String], t: &Theme) -> El {
    let mut g = col().key("local-words").gap(6.0);
    for (r, chunk) in words.chunks(3).enumerate() {
        let mut line = row().gap(6.0);
        for (c, w) in chunk.iter().enumerate() {
            let n = r * 3 + c + 1;
            line = line.child(
                row()
                    .grow(1.0)
                    .px(8.0)
                    .py(6.0)
                    .gap(6.0)
                    .radius(6.0)
                    .fill(t.field)
                    .border(1.0, t.card_border)
                    .child(label(
                        &format!("local-word-{n}-n"),
                        &n.to_string(),
                        type_::CAPTION_MONO_SM,
                        t.text_tertiary,
                    ))
                    .child(label(
                        &format!("local-word-{n}"),
                        w,
                        type_::META_MONO,
                        t.text,
                    )),
            );
        }
        g = g.child(line);
    }
    g
}

fn phrase(s: &State, t: &Theme) -> El {
    col()
        .gap(12.0)
        .child(step_bar(3, "Recovery phrase", t))
        .child(title("title", "Your recovery phrase", t))
        .child(lede(
            "lede",
            "These 12 words open your vault if you forget the password. Write them down and keep them somewhere safe. Beebeeb can't recover them.",
            t,
        ))
        .child(word_grid(&s.local.words, t))
        .child(problem(s, t))
        .child(
            primary("local-wrote", "I wrote them down", t)
                .on_press(|s: &mut State| s.local_phrase_written()),
        )
        .child(outline("local-later", "Later", t).on_press(|s: &mut State| s.local_phrase_later()))
}

/// Up to three recovery words that start with what is typed (two letters or more), for the field being typed in.
fn suggestions(typed: &str) -> Vec<&'static str> {
    let w = typed.trim().to_lowercase();
    if w.len() < 2 {
        return Vec::new();
    }
    let all = bip39::Language::English.words_by_prefix(&w);
    if all.len() == 1 && all[0] == w {
        return Vec::new();
    }
    all.iter().copied().take(3).collect()
}

/// The field the chips belong to: the last one with letters in it that is not yet a whole word.
fn chips_for(u: &crate::app::LocalUi) -> Option<(usize, Vec<&'static str>)> {
    (0..3).rev().find_map(|i| {
        let sug = suggestions(&u.check[i].text);
        (!sug.is_empty()).then_some((i, sug))
    })
}

fn chip(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .px(10.0)
        .h(24.0)
        .center()
        .radius(12.0)
        .fill(t.hover)
        .press(t.press)
        .focusable(true)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::CAPTION_MONO_SM,
            t.text,
        ))
}

fn confirm(s: &State, t: &Theme) -> El {
    let u = &s.local;
    let mut c = col()
        .gap(12.0)
        .child(
            back_top("local-confirm-back-top", t)
                .on_press(|s: &mut State| s.local_back_to_phrase()),
        )
        .child(step_bar(4, "Confirm the phrase", t))
        .child(title("title", "Confirm your phrase", t))
        .child(lede("lede", "Type the words you wrote down.", t));
    for i in 0..3 {
        let at = u.check_at[i];
        c = c.child(match i {
            0 => input(
                "local-check-0",
                &format!("Word {}", at + 1),
                "",
                &u.check[0],
                t,
                |s: &mut State| &mut s.local.check[0],
            ),
            1 => input(
                "local-check-1",
                &format!("Word {}", at + 1),
                "",
                &u.check[1],
                t,
                |s: &mut State| &mut s.local.check[1],
            ),
            _ => input_submit(
                "local-check-2",
                &format!("Word {}", at + 1),
                "",
                &u.check[2],
                t,
                |s: &mut State| &mut s.local.check[2],
                |s: &mut State, _| s.local_confirm(),
            ),
        });
    }
    let mut chips = row().gap(8.0).items_center().child(label(
        "local-suggest-n",
        "Suggestions:",
        type_::CAPTION,
        t.text_secondary,
    ));
    if let Some((at, words)) = chips_for(u) {
        for (n, w) in words.into_iter().enumerate() {
            chips = chips.child(chip(&format!("local-suggest-{n}"), w, t).on_press(
                move |s: &mut State| {
                    s.local.check[at] = TextEdit::new(w);
                },
            ));
        }
    }
    c.child(
        chips.child(spacer()).child(
            link("local-confirm-back", "Show the words again", t)
                .on_press(|s: &mut State| s.local_back_to_phrase()),
        ),
    )
    .child(problem(s, t))
    .child(
        primary(
            "local-confirm-go",
            if s.busy { "Checking…" } else { "Confirm" },
            t,
        )
        .on_press(|s: &mut State| s.local_confirm()),
    )
}

fn import_step(s: &State, t: &Theme) -> El {
    col()
        .gap(12.0)
        .child(step_bar(5, "Bring your passwords", t))
        .child(title("title", "Bring your passwords", t))
        .child(lede(
            "lede",
            "Your vault is ready. Move over what you have now, or start empty.",
            t,
        ))
        .child(problem(s, t))
        .child(
            primary(
                "local-import",
                "Import from 1Password, Bitwarden, Chrome, KeePass...",
                t,
            )
            .on_press(|s: &mut State| s.local_import()),
        )
        .child(outline("local-skip", "Skip", t).on_press(|s: &mut State| s.local_finish()))
}

fn reveal(s: &State, t: &Theme) -> El {
    col()
        .gap(12.0)
        .child(title("title", "Show recovery phrase", t))
        .child(lede(
            "lede",
            "Enter your vault password to see the 12 words.",
            t,
        ))
        .child(input_submit(
            "local-reveal-password",
            "Vault password",
            "Your vault password",
            &s.local.password,
            t,
            |s: &mut State| &mut s.local.password,
            |s: &mut State, _| s.local_reveal(),
        ))
        .child(problem(s, t))
        .child(
            primary("local-reveal", if s.busy { "Checking…" } else { "Show" }, t)
                .on_press(|s: &mut State| s.local_reveal()),
        )
        .child(
            outline("local-reveal-cancel", "Cancel", t).on_press(|s: &mut State| s.local_finish()),
        )
}

fn shown(s: &State, t: &Theme) -> El {
    col()
        .gap(12.0)
        .child(title("title", "Your recovery phrase", t))
        .child(lede(
            "lede",
            "Anyone with these words can open your vault. Keep them offline.",
            t,
        ))
        .child(word_grid(&s.local.words, t))
        .child(primary("local-shown-done", "Done", t).on_press(|s: &mut State| s.local_finish()))
}
