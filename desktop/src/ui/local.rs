//! The offline-vault screens: create (master key first, password, platform unlock, import) and show the master key.

#[allow(unused_imports)]
use super::*;
use super::icons;
use crate::app::LocalStep;
use beebeeb_pass::local::LocalRoot;

pub(super) fn view(s: &State, t: &Theme) -> El {
    let u = &s.local;
    let body = match u.step {
        LocalStep::Password => password(s, t),
        LocalStep::Platform => platform(s, t),
        LocalStep::Phrase => phrase(s, t),
        LocalStep::Import => import_step(s, t),
        LocalStep::Reveal => reveal(s, t),
        LocalStep::Shown => shown(s, t),
    };
    auth_card(t, body)
}

/// 20 px: "Choose a password for this device" stays on one line in the 340 px column (the frames).
const TITLE: TextStyle = TextStyle::new(20.0, 650.0).lh(25.0).tracking(-0.5);

fn title(key: &str, words: &str, t: &Theme) -> El {
    label(key, words, TITLE, t.text).wrap()
}

/// The long title of the password step: one line in the 340 px column (the frame's tighter tracking).
fn title_long(key: &str, words: &str, t: &Theme) -> El {
    label(
        key,
        words,
        TextStyle::new(20.0, 650.0).lh(25.0).tracking(-0.7),
        t.text,
    )
    .wrap()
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

/// A labelled field with a padlock in front and an optional control behind (the frames' password fields).
pub(super) fn icon_field(
    words: (&str, &str, &str),
    edit: &TextEdit,
    t: &Theme,
    access: impl super::Access,
    submit: impl Fn(&mut State, &mut rune::Tx) + 'static,
    trailing: Option<El>,
) -> El {
    icon_field_h(36.0, words, edit, t, access, submit, trailing)
}

/// The same at another height: 28 on the import and export pages, like the plain fields next to it there.
pub(super) fn icon_field_h(
    h: f32,
    (key, name, hint): (&str, &str, &str),
    edit: &TextEdit,
    t: &Theme,
    access: impl super::Access,
    submit: impl Fn(&mut State, &mut rune::Tx) + 'static,
    trailing: Option<El>,
) -> El {
    let mut r = row()
        .h(h)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(t.field)
        .border(1.0, t.card_border)
        .focus_within_ring(2.0, 0.0, crate::tokens::amber())
        .child(lock_icon(t))
        .child(
            text_input(edit, type_::LIST_ITEM)
                .caret(t.text, t.accent_wash)
                .on_edit(access)
                .on_submit(submit)
                .key(key.to_string())
                .label(name.to_string())
                .single_line()
                .color(t.text)
                .placeholder(hint.to_string(), t.text_tertiary)
                .w(0.0)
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

pub(super) fn shown_now() -> bool {
    SHOW.load(std::sync::atomic::Ordering::Relaxed)
}

pub(super) fn set_shown(on: bool) {
    SHOW.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// "‹ <previous step>" above the step bar, as in the frames.
fn back_top(key: &str, to: &str, t: &Theme) -> El {
    link(key, &format!("‹  {to}"), t)
}

/// The frames' step bar: filled segments up to `n`, then "n of N" and the step's name.
fn step_bar(n: usize, name: &str, t: &Theme) -> El {
    const TOTAL: usize = 4;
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
        .radius(crate::tokens::radius::LG)
        .fill(t.accent.alpha(0.5))
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LABEL,
            t.accent_text_on.alpha(0.5),
        ))
}

/// Four segments, filled up to the strength level of `password_check`.
fn meter(password: &str, meets_minimum: bool, t: &Theme) -> El {
    let level = if password.is_empty() {
        0
    } else {
        usize::from(LocalRoot::password_check(password).strength.level())
    };
    let lit = if level >= 3 {
        t.green
    } else if level == 1 {
        t.red
    } else {
        t.text_tertiary
    };
    let more = format!(
        "Needs at least 12 characters, {} more.",
        12usize.saturating_sub(password.chars().count())
    );
    let words: &str = match level {
        0 => "",
        1 if !meets_minimum => &more,
        1 => "Too short.",
        2 => "Fair.",
        3 => "Good.",
        _ => "Strong.",
    };
    strength_bar("local-meter", level, lit, words, t)
}

/// The bar of a password's strength: four segments, `level` of them lit, and the word for it.
pub(super) fn strength_bar(
    key: &str,
    level: usize,
    lit: rune::Color,
    words: &str,
    t: &Theme,
) -> El {
    let mut bar = row().gap(4.0).h(4.0).grow(1.0);
    for i in 0..4 {
        bar = bar.child(el().grow(1.0).h(4.0).radius(2.0).fill(if i < level {
            lit
        } else {
            t.separator
        }));
    }
    row()
        .key(key.to_string())
        .gap(10.0)
        .items_center()
        .child(bar)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::STATUS,
            t.text_tertiary,
        ))
}

/// The yellow notice under the password fields: an info mark, a bold line and a plain one.
fn reset_warning(t: &Theme) -> El {
    let mark = row()
        .w(16.0)
        .h(16.0)
        .radius(8.0)
        .border(1.5, t.accent_deep)
        .center()
        .child(label("local-warning-i", "i", type_::CAPTION, t.accent_deep));
    row()
        .key("local-warning")
        .gap(10.0)
        .px(12.0)
        .py(10.0)
        .radius(10.0)
        .fill(t.accent_wash)
        .child(mark)
        .child(
            col()
                .grow(1.0)
                .gap(2.0)
                .child(
                    label(
                        "local-warning-title",
                        "Beebeeb can't reset this password",
                        type_::LABEL,
                        t.text,
                    )
                    .wrap(),
                )
                .child(
                    label(
                        "local-warning-body",
                        "There's no account behind this vault. If you forget it, only your master key opens it.",
                        type_::STATUS,
                        t.text_secondary,
                    )
                    .wrap(),
                ),
        )
}

fn password(s: &State, t: &Theme) -> El {
    let u = &s.local;
    let ok = u.password_ok();
    let check = LocalRoot::password_check(&u.password.text);
    let hint = if u.password.text.is_empty() {
        String::new()
    } else if !check.meets_minimum {
        "Mix upper and lowercase, and add a number or symbol.".to_string()
    } else if u.password.text != u.confirm.text {
        "The two passwords are different.".to_string()
    } else {
        String::new()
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
        .child(icons::draw(if shown { &icons::EYE_OFF } else { &icons::EYE }, 16.0, t.text_secondary))
        .on_press(|s: &mut State| {
            let _ = s;
            set_shown(!shown_now());
        });
    col()
        .gap(12.0)
        .child(
            back_top("local-back", "Master key", t).on_press(|s: &mut State| {
                set_shown(false);
                s.local_back_to_phrase()
            }),
        )
        .child(step_bar(2, "Password", t))
        .child(title_long("title", "Choose a password for this device", t))
        .child(lede(
            "lede",
            "Your password only unlocks your master key on this device.",
            t,
        ))
        .child(icon_field(
            ("local-password", "Password", "At least 12 characters"),
            &pw,
            t,
            |s: &mut State| &mut s.local.password,
            |_: &mut State, _| {},
            Some(eye),
        ))
        .child(meter(&u.password.text, check.meets_minimum, t))
        .child(icon_field(
            ("local-confirm", "Confirm password", "Type it again"),
            &cf,
            t,
            |s: &mut State| &mut s.local.confirm,
            |s: &mut State, _| {
                set_shown(false);
                s.local_password_next()
            },
            None,
        ))
        .children(
            (!hint.is_empty())
                .then(|| label("local-hint", &hint, type_::STATUS, t.text_secondary).wrap()),
        )
        .child(reset_warning(t))
        .child(problem(s, t))
        .child(if ok && !s.busy {
            primary("local-continue", "Continue", t).on_press(|s: &mut State| {
                set_shown(false);
                s.local_password_next()
            })
        } else {
            primary_off("local-continue", "Continue", t)
        })
}

/// The ring above the platform step; \`off\` greys it (unavailable). Concentric rings stand for the fingerprint.
/// One corner bracket of the face-scan glyph: `top`/`left` say which corner.
/// The Hello ring with its face glyph, exported from the board's frames (PW-K13, PW-K13b; light and dark).
/// Decoded once per variant, on first use.
fn hello_art(off: bool, dark: bool) -> rune::Image {
    use std::sync::OnceLock;
    type Slot = OnceLock<(rune::ImageCache, rune::Image)>;
    static SLOTS: [Slot; 4] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    let bytes: [&[u8]; 4] = [
        include_bytes!("../../assets/hello-ring.png"),
        include_bytes!("../../assets/hello-ring-dark.png"),
        include_bytes!("../../assets/hello-ring-off.png"),
        include_bytes!("../../assets/hello-ring-off-dark.png"),
    ];
    let n = usize::from(off) * 2 + usize::from(dark);
    SLOTS[n]
        .get_or_init(|| {
            let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
            let image = cache.load(bytes[n]);
            let _ = image.wait();
            (cache, image)
        })
        .1
        .clone()
}

/// The small Hello glyph in front of the primary button's words (dark ink on amber, both themes).
fn hello_btn_glyph() -> El {
    use std::sync::OnceLock;
    static SLOT: OnceLock<(rune::ImageCache, rune::Image)> = OnceLock::new();
    let (_, image) = SLOT.get_or_init(|| {
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let image = cache.load(include_bytes!("../../assets/hello-glyph-btn.png").as_slice());
        let _ = image.wait();
        (cache, image)
    });
    el().w(14.0).h(14.0).pixels(image.pixels())
}

/// The amber primary with the Hello glyph before its words (PW-K13).
fn primary_hello(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(32.0)
        .px(16.0)
        .gap(8.0)
        .center()
        .radius(crate::tokens::radius::LG)
        .fill(t.accent)
        .focusable(true)
        .child(hello_btn_glyph())
        .child(label(
            &format!("{key}-label"),
            words,
            type_::BUTTON,
            t.accent_text_on,
        ))
}

fn unlock_ring(off: bool, t: &Theme) -> El {
    el().key("local-unlock-ring")
        .w(96.0)
        .h(96.0)
        .pixels(hello_art(off, t.dark).pixels())
}

/// A centred, dark link under a button ("Not now, I'll use my password").
fn link_center(key: &str, words: &str, t: &Theme, on: impl Fn(&mut State) + 'static) -> El {
    // The press goes on the keyed, focusable row (the one UIA clicks), not on the full-width wrapper.
    row().center().child(
        row()
            .key(key.to_string())
            .role("button")
            .label(words.to_string())
            .focusable(true)
            .on_press(on)
            .child(label(
                &format!("{key}-label"),
                words,
                type_::LIST_ITEM,
                t.text,
            )),
    )
}

fn platform(s: &State, t: &Theme) -> El {
    let name = crate::platform::unlock_name();
    let device = crate::platform::device_name();
    let available = s.platform_unlock_available();
    let mut c = col()
        .gap(12.0)
        .child(
            back_top("local-back", "Password", t)
                .on_press(|s: &mut State| s.local_back_to_password()),
        )
        .child(step_bar(3, name, t))
        .child(col().items_center().child(unlock_ring(!available, t)));
    if available {
        let use_words = if s.busy {
            "Creating…".to_string()
        } else {
            format!("Turn on {name}")
        };
        let how = if cfg!(windows) {
            "your face, fingerprint or Windows PIN"
        } else {
            "your fingerprint"
        };
        c = c
            .child(title("title", &format!("Turn on {name}"), t).mt(4.0))
            .child(
                lede(
                    "lede",
                    &format!(
                        "Unlock Pass with {how} instead of typing your password. It only unlocks Pass on {device}."
                    ),
                    t,
                )
                .mt(-6.0),
            );
        if s.problem.is_some() {
            c = c.child(problem(s, t));
        }
        c.child(
            primary_hello("local-hello-on", &use_words, t)
                .mt(4.0)
                .on_press(|s: &mut State| s.local_create(true)),
        )
        .child(link_center(
            "local-hello-off",
            "Not now, I'll use my password",
            t,
            |s: &mut State| s.local_create(false),
        ))
    } else {
        c = c
            .child(title("title", &format!("{name} isn't available"), t).mt(4.0))
            .child(
                lede(
                    "lede",
                    &format!(
                        "{name} isn't set up on {device}, or Pass isn't allowed to use it. Unlock with your password. You can turn it on later in Settings."
                    ),
                    t,
                )
                .mt(-6.0),
            );
        if s.problem.is_some() {
            c = c.child(problem(s, t));
        }
        c = c.child(
            primary(
                "local-hello-off",
                if s.busy {
                    "Creating…"
                } else {
                    "Continue with password"
                },
                t,
            )
            .mt(4.0)
            .on_press(|s: &mut State| s.local_create(false)),
        );
        c.child(link_center(
            "local-open-settings",
            if cfg!(windows) {
                "Open Windows settings"
            } else {
                "Open System Settings"
            },
            t,
            |s: &mut State| s.open_unlock_settings(),
        ))
    }
}

/// Twelve numbered words, three per row.
/// The index in a word cell: 11 px regular mono, light grey (PW-K10).
const INDEX: TextStyle = TextStyle::new(11.0, 400.0)
    .family(rune::tok::Family::Mono)
    .lh(14.0);

fn word_grid(words: &[String], t: &Theme) -> El {
    let mut g = col().key("local-words").gap(6.0);
    for (r, chunk) in words.chunks(3).enumerate() {
        let mut line = row().gap(6.0);
        for (c, w) in chunk.iter().enumerate() {
            let n = r * 3 + c + 1;
            line = line.child(
                row()
                    .grow(1.0)
                    .px(10.0)
                    .py(9.0)
                    .gap(6.0)
                    .radius(10.0)
                    .fill(t.field)
                    .border(1.0, t.card_border)
                    .child(row().w(17.0).child(label(
                        &format!("local-word-{n}-n"),
                        &n.to_string(),
                        INDEX,
                        t.text_tertiary,
                    )))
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

/// The box and its words, as in the frames.
fn saved_box(on: bool, t: &Theme) -> El {
    let mut b = row().w(16.0).h(16.0).radius(4.0).center().border(
        1.5,
        if on {
            crate::tokens::amber_deep()
        } else {
            t.accent
        },
    );
    if on {
        // A tick drawn from two bars: the short stroke down-right, the long one up-right.
        let tick = row()
            .w(12.0)
            .h(12.0)
            .center()
            .child(
                el().w(2.0)
                    .h(5.0)
                    .radius(1.0)
                    .fill(t.accent_text_on)
                    .rotate(-0.78)
                    .ml(1.0),
            )
            .child(
                el().w(2.0)
                    .h(9.0)
                    .radius(1.0)
                    .fill(t.accent_text_on)
                    .rotate(0.78)
                    .ml(2.0),
            );
        b = b.fill(t.accent).child(tick);
    }
    row()
        .key("local-saved")
        .role("checkbox")
        .label("I have saved my master key somewhere safe, outside Beebeeb.".to_string())
        .gap(10.0)
        .focusable(true)
        .child(b)
        .child(
            label(
                "local-saved-label",
                "I have saved my master key somewhere safe, outside Beebeeb.",
                type_::BODY,
                t.text,
            )
            .wrap()
            .grow(1.0),
        )
        .on_press(|s: &mut State| s.local_toggle_saved())
}

/// Step 1: the master key. (A vault that already exists, after "Go offline", shows its new words without the step bar.)
fn phrase(s: &State, t: &Theme) -> El {
    let creating = s.local.create.is_some();
    let words = s.local.words.join(" ");
    let mut c = col().gap(12.0);
    if creating {
        c = c
            .child(back_top("local-back", "Welcome", t).on_press(|s: &mut State| s.go_welcome()))
            .child(step_bar(1, "Master key", t));
    }
    let name = if creating {
        "Your master key"
    } else {
        "Your new master key"
    };
    c = c
        .child(title("title", name, t))
        .child(lede(
            "lede",
            "Your master key: 12 words. Your password only unlocks it on this device. Anyone with these words can open your vault; without them, a forgotten password means the data is gone. Beebeeb can't recover it.",
            t,
        ))
        .child(word_grid(&s.local.words, t))
        .child(
            row()
                .gap(8.0)
                .child(
                    icon_button("local-copy", 0, "Copy", true, t).on_press_tx(
                        move |s: &mut State, tx| {
                            s.touch();
                            crate::app::copy_secret(tx, words.clone());
                        },
                    ),
                )
                .child(
                    icon_button("local-save-file", 1, "Save as file", true, t)
                        .on_press(|s: &mut State| s.local_save_key()),
                ),
        );
    if let Some(note) = &s.local.save_note {
        c = c.child(label("local-save-note", note, type_::STATUS, t.text_secondary).wrap());
    }
    c = c.child(
        label(
            "local-paper",
            "Write them on paper. Don't screenshot them or send them.",
            type_::STATUS,
            t.text_secondary,
        )
        .wrap(),
    );
    c = c.child(saved_box(s.local.saved_ack, t).mb(4.0));
    if s.problem.is_some() {
        c = c.child(problem(s, t));
    }
    if s.local.saved_ack && !s.busy {
        c.child(
            primary("local-wrote", "Continue", t)
                .on_press(|s: &mut State| s.local_phrase_written()),
        )
    } else {
        c.child(primary_off("local-wrote", "Continue", t))
    }
}

/// The button icons (copy, download), exported from PW-K10 / PW-K10-dark: 0 copy, 1 download.
fn button_icon(kind: usize, dark: bool) -> El {
    use std::sync::OnceLock;
    type Slot = OnceLock<(rune::ImageCache, rune::Image)>;
    static SLOTS: [Slot; 4] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    let bytes: [&[u8]; 4] = [
        include_bytes!("../../assets/btn-copy.png"),
        include_bytes!("../../assets/btn-copy-dark.png"),
        include_bytes!("../../assets/btn-save.png"),
        include_bytes!("../../assets/btn-save-dark.png"),
    ];
    let n = kind.min(1) * 2 + usize::from(dark);
    let (_, image) = SLOTS[n].get_or_init(|| {
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let image = cache.load(bytes[n]);
        let _ = image.wait();
        (cache, image)
    });
    el().w(16.0).h(16.0).pixels(image.pixels())
}

/// An outline button with a leading icon (Copy, Save as file). `on` false: drawn, washed out, no press.
fn icon_button(key: &str, icon: usize, words: &str, on: bool, t: &Theme) -> El {
    // Drawn in the same ink as Copy and Save as file whether or not it can be pressed (frame PM-K10).
    let c = t.text;
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(22.0)
        .px(10.0)
        .gap(6.0)
        .center()
        .radius(6.0)
        .fill(t.paper)
        .border(1.0, t.card_border)
        .hover(if on { t.hover } else { t.paper })
        .focusable(on)
        .child(button_icon(icon, t.dark))
        .child(label(&format!("{key}-label"), words, type_::LIST_ITEM, c))
}

/// One import source row: a letter tile, the name, what it exports, a chevron.
fn source_row(n: usize, tile: &str, name: &str, kind: &str, source_id: &'static str, t: &Theme) -> El {
    row()
        .key(format!("local-import-{n}"))
        .role("button")
        .label(format!("{name} {kind}"))
        .gap(10.0)
        .px(10.0)
        .py(6.0)
        .items_center()
        .hover(t.hover)
        .focusable(true)
        .child(
            row()
                .w(28.0)
                .h(28.0)
                .radius(6.0)
                .fill(t.hover)
                .center()
                .child(label(
                    &format!("local-import-{n}-tile"),
                    tile,
                    type_::LABEL,
                    t.text,
                )),
        )
        .child(
            col()
                .grow(1.0)
                .child(label(
                    &format!("local-import-{n}-name"),
                    name,
                    type_::LABEL,
                    t.text,
                ))
                .child(label(
                    &format!("local-import-{n}-kind"),
                    kind,
                    type_::CAPTION,
                    t.text_secondary,
                )),
        )
        .child(label(
            &format!("local-import-{n}-go"),
            "›",
            type_::BODY,
            t.text_tertiary,
        ))
        .on_press(move |s: &mut State| s.local_import(source_id))
}

fn import_step(s: &State, t: &Theme) -> El {
    let mut list = col()
        .key("local-sources")
        .radius(10.0)
        .border(1.0, t.card_border)
        .fill(t.paper);
    for (n, (tile, name, kind, source_id)) in [
        ("1", "1Password", ".1pux export", "1password"),
        ("B", "Bitwarden", ".json export", "bitwarden"),
        ("C", "Chrome", "Passwords .csv", "chrome"),
        ("P", "Proton", "Proton Pass export", "proton-pass"),
    ]
    .into_iter()
    .enumerate()
    {
        if n > 0 {
            list = list.child(
                row()
                    .px(10.0)
                    .child(el().grow(1.0).h(1.0).fill(t.card_border)),
            );
        }
        list = list.child(source_row(n, tile, name, kind, source_id, t));
    }
    col()
        .gap(12.0)
        .child(step_bar(4, "Import", t))
        .child(title("title", "Bring your passwords", t))
        .child(lede(
            "lede",
            "Import from another password manager now, or start with an empty vault.",
            t,
        ))
        .child(list)
        .child(
            label(
                "local-import-note",
                &format!(
                    "The file is read and encrypted on {}. Nothing is sent anywhere.",
                    crate::platform::device_name()
                ),
                type_::STATUS,
                t.text_secondary,
            )
            .wrap(),
        )
        .child(problem(s, t))
        .child(primary("local-skip", "Open my vault", t).on_press(|s: &mut State| s.local_finish()))
        .child(row().center().child(label(
            "local-later-note",
            "You can import later from Settings › Data.",
            type_::STATUS,
            t.text_secondary,
        )))
}

fn reveal(s: &State, t: &Theme) -> El {
    col()
        .gap(12.0)
        .child(title("title", "Show master key", t))
        .child(lede(
            "lede",
            "Enter your vault password to see your master key.",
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
    // Not noted as saved yet (Pass closed on the words after "Go offline"): the box is here too, and ends the reminder.
    let unsaved = s.local.file.as_ref().is_some_and(|f| !f.phrase_saved);
    col()
        .gap(12.0)
        .child(title("title", "Your master key", t))
        .child(lede(
            "lede",
            "Anyone with these words can open your vault. Keep them offline.",
            t,
        ))
        .child(word_grid(&s.local.words, t))
        .children(unsaved.then(|| saved_box(s.local.saved_ack, t).mb(4.0)))
        .child(problem(s, t))
        .child(
            primary("local-shown-done", "Done", t).on_press(|s: &mut State| s.local_shown_done()),
        )
}
