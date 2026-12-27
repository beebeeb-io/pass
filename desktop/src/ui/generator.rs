//! The generator area of the screens.

#[allow(unused_imports)]
use super::*;
use crate::app::GenMode;
use beebeeb_pass::generator::{MAX_PIN, MAX_WORDS, MIN_PIN, MIN_WORDS};

fn stepper(key: &str, title: String, t: &Theme, less: fn(&mut State), more: fn(&mut State)) -> El {
    row()
        .gap(8.0)
        .child(label(
            &format!("{key}-value"),
            &title,
            type_::LIST_ITEM,
            t.text,
        ))
        .child(outline(&format!("{key}-less"), "−", t).on_press(less))
        .child(outline(&format!("{key}-more"), "+", t).on_press(more))
}

pub(super) fn generator(s: &State, t: &Theme) -> El {
    let (o, d) = (s.gen_opts, &s.data);
    let entropy = s.gen_entropy().map_or_else(
        |_| "Pick at least one kind of character.".to_string(),
        |b| format!("{b:.0} bits of entropy"),
    );
    let out = if s.gen_out.is_empty() {
        "—".to_string()
    } else {
        s.gen_out.clone()
    };
    let modes = [
        (GenMode::Password, "Password"),
        (GenMode::Passphrase, "Passphrase"),
        (GenMode::Pin, "PIN"),
    ];
    let mut opts = col().gap(8.0);
    match d.gen_mode {
        GenMode::Password => {
            opts = opts
                .child(stepper(
                    "gen-length",
                    format!("Length {}", o.length),
                    t,
                    |s| {
                        s.gen_opts.length = s.gen_opts.length.saturating_sub(1).max(MIN_LEN);
                        s.regenerate();
                    },
                    |s| {
                        s.gen_opts.length = (s.gen_opts.length + 1).min(MAX_LEN);
                        s.regenerate();
                    },
                ))
                .child(
                    row()
                        .gap(8.0)
                        .child(toggle("gen-lower", "a–z", o.lowercase, t).on_press(
                            |s: &mut State| {
                                s.gen_opts.lowercase = !s.gen_opts.lowercase;
                                s.regenerate();
                            },
                        ))
                        .child(toggle("gen-upper", "A–Z", o.uppercase, t).on_press(
                            |s: &mut State| {
                                s.gen_opts.uppercase = !s.gen_opts.uppercase;
                                s.regenerate();
                            },
                        ))
                        .child(toggle("gen-digits", "0–9", o.digits, t).on_press(
                            |s: &mut State| {
                                s.gen_opts.digits = !s.gen_opts.digits;
                                s.regenerate();
                            },
                        ))
                        .child(toggle("gen-symbols", "#$%", o.symbols, t).on_press(
                            |s: &mut State| {
                                s.gen_opts.symbols = !s.gen_opts.symbols;
                                s.regenerate();
                            },
                        )),
                );
        }
        GenMode::Passphrase => {
            let sep = if d.phrase.separator.is_empty() {
                "none".to_string()
            } else {
                d.phrase.separator.clone()
            };
            opts = opts
                .child(stepper(
                    "gen-words",
                    format!("{} words", d.phrase.words),
                    t,
                    |s| {
                        s.data.phrase.words = s.data.phrase.words.saturating_sub(1).max(MIN_WORDS);
                        s.regenerate();
                    },
                    |s| {
                        s.data.phrase.words = (s.data.phrase.words + 1).min(MAX_WORDS);
                        s.regenerate();
                    },
                ))
                .child(
                    row()
                        .gap(8.0)
                        .child(label(
                            "gen-sep-value",
                            &format!("Separator {sep}"),
                            type_::LIST_ITEM,
                            t.text,
                        ))
                        .children(["-", ".", " ", ""].iter().enumerate().map(|(i, c)| {
                            let c = *c;
                            let name = match c {
                                "" => "none",
                                " " => "space",
                                c => c,
                            };
                            toggle(&format!("gen-sep-{i}"), name, d.phrase.separator == c, t)
                                .on_press(move |s: &mut State| {
                                    s.data.phrase.separator = c.to_string();
                                    s.regenerate();
                                })
                        })),
                )
                .child(
                    row()
                        .gap(8.0)
                        .child(
                            toggle("gen-capital", "Capitalise", d.phrase.capitalize, t).on_press(
                                |s: &mut State| {
                                    s.data.phrase.capitalize = !s.data.phrase.capitalize;
                                    s.regenerate();
                                },
                            ),
                        )
                        .child(
                            toggle("gen-number", "Add a number", d.phrase.number, t).on_press(
                                |s: &mut State| {
                                    s.data.phrase.number = !s.data.phrase.number;
                                    s.regenerate();
                                },
                            ),
                        ),
                );
        }
        GenMode::Pin => {
            opts = opts.child(stepper(
                "gen-pin-len",
                format!("{} digits", d.pin_len),
                t,
                |s| {
                    s.data.pin_len = s.data.pin_len.saturating_sub(1).max(MIN_PIN);
                    s.regenerate();
                },
                |s| {
                    s.data.pin_len = (s.data.pin_len + 1).min(MAX_PIN);
                    s.regenerate();
                },
            ));
        }
    }
    pane_frame(t)
        .key("generator-page")
        .child(label("gen-title", "Generator", type_::TITLE, t.text))
        .child(
            row()
                .gap(8.0)
                .children(modes.iter().enumerate().map(|(i, (m, name))| {
                    let m = *m;
                    toggle(&format!("gen-mode-{i}"), name, d.gen_mode == m, t).on_press(
                        move |s: &mut State| {
                            s.data.gen_mode = m;
                            s.regenerate();
                        },
                    )
                })),
        )
        .child(label("gen-output", &out, type_::LIST_ITEM, t.text).wrap())
        .child(label(
            "gen-entropy",
            &entropy,
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(opts)
        .child(
            row()
                .gap(8.0)
                .child(primary("gen-again", "Generate", t).on_press(|s: &mut State| s.regenerate()))
                .child(
                    outline("gen-copy", if d.gen_copied { "Copied" } else { "Copy" }, t)
                        .on_press_tx(|s: &mut State, tx| {
                            s.touch();
                            if !s.gen_out.is_empty() {
                                s.data.gen_copied = true;
                                copy_secret(tx, s.gen_out.clone());
                            }
                        }),
                ),
        )
}
