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
        usize::from(LocalRoot::password_check(password).level)
    };
    let mut bar = row().key("local-meter").gap(4.0).h(4.0);
    for i in 0..4 {
        let on = i < level;
        bar =
            bar.child(
                el().grow(1.0)
                    .h(4.0)
                    .radius(2.0)
                    .fill(if on { t.accent } else { t.hover }),
            );
    }
    bar
}

fn password(s: &State, t: &Theme) -> El {
    let u = &s.local;
    let ok = u.password_ok();
    let hint = if u.password.text.is_empty() {
        String::new()
    } else {
        u.password_hint()
    };
    col()
        .gap(12.0)
        .child(title("title", "Choose a password", t))
        .child(lede(
            "lede",
            "It unlocks your vault on this computer. Beebeeb can't reset this password. Keep it safe.",
            t,
        ))
        .child(input(
            "local-password",
            "Password",
            "At least 10 characters",
            &u.password,
            t,
            |s: &mut State| &mut s.local.password,
        ))
        .child(meter(&u.password.text, t))
        .child(input_submit(
            "local-confirm",
            "Confirm password",
            "Type it again",
            &u.confirm,
            t,
            |s: &mut State| &mut s.local.confirm,
            |s: &mut State, _| s.local_password_next(),
        ))
        .child(label("local-hint", &hint, type_::STATUS, t.text_secondary).wrap())
        .child(problem(s, t))
        .child(if ok && !s.busy {
            primary("local-continue", "Continue", t).on_press(|s: &mut State| s.local_password_next())
        } else {
            primary_off("local-continue", if s.busy { "Creating…" } else { "Continue" }, t)
        })
        .child(link("local-back", "‹ Back", t).on_press(|s: &mut State| s.go_welcome()))
}

fn platform(s: &State, t: &Theme) -> El {
    let name = crate::platform::unlock_name();
    col()
        .gap(12.0)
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
            primary(
                "local-hello-on",
                if s.busy {
                    "Creating…"
                } else {
                    &format!("Use {name}")
                },
                t,
            )
            .on_press(|s: &mut State| s.local_create(true)),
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

fn confirm(s: &State, t: &Theme) -> El {
    let u = &s.local;
    let mut c = col()
        .gap(12.0)
        .child(title("title", "Check your copy", t))
        .child(lede(
            "lede",
            "Type these three words from your recovery phrase.",
            t,
        ));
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
    c.child(problem(s, t))
        .child(
            primary(
                "local-confirm-go",
                if s.busy { "Checking…" } else { "Confirm" },
                t,
            )
            .on_press(|s: &mut State| s.local_confirm()),
        )
        .child(
            link("local-confirm-back", "‹ Show the words again", t)
                .on_press(|s: &mut State| s.local_back_to_phrase()),
        )
}

fn import_step(s: &State, t: &Theme) -> El {
    col()
        .gap(12.0)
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
