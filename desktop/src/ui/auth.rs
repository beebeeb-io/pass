//! The auth area of the screens.

use super::emergency_contact::step_button;
#[allow(unused_imports)]
use super::*;
use super::icons;
use crate::flow::continue_as::{Account, Refused};

/// First-run screens: brand panel on the left, the form centred on the right.
pub(super) fn auth_card(t: &Theme, content: El) -> El {
    row().w_full().h_full().child(brand_panel(t)).child(
        col()
            .grow(1.0)
            .h_full()
            .fill(t.surface)
            .items_center()
            .py(8.0)
            // What doesn't fit scrolls from the top: the spacers only take room that is left.
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .child(spacer())
            .child(col().w(340.0).gap(14.0).child(content))
            .child(spacer()),
    )
}

/// The closed-beta mark: a small amber-washed pill.
pub(super) fn beta_pill(t: &Theme) -> El {
    row()
        .key("beta-pill")
        .px(8.0)
        .py(2.0)
        .radius(10.0)
        .fill(t.accent_wash)
        .child(label("beta-pill-label", "Beta", type_::BADGE, t.text))
}

/// The Pass app tile from the design (`desktop/macos/icon/pass-logo.svg`): the Beebeeb "b" with the key badge.
/// Decoded once, on first use, so the first frame already has pixels (the tile is 160 px, a few ms).
pub(super) fn logo_mark(size: f32) -> El {
    use std::sync::OnceLock;
    static LOGO: OnceLock<(rune::ImageCache, rune::Image)> = OnceLock::new();
    let (_, image) = LOGO.get_or_init(|| {
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let image = cache.load(include_bytes!("../../assets/pass-logo.png").as_slice());
        let _ = image.wait();
        (cache, image)
    });
    el().w(size).h(size).pixels(image.pixels())
}

// ---------------------------------------------------------------------------
// Screens
// ---------------------------------------------------------------------------

/// DW-A01.
pub(super) fn welcome(s: &State, t: &Theme) -> El {
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(
                row()
                    .items_center()
                    .gap(8.0)
                    .child(label("title", "Welcome to Beebeeb Pass", H1, t.text))
                    .child(beta_pill(t)),
            )
            .child(
                label(
                    "lede",
                    &format!(
                        "Keep your passwords on {}, or sign in to your Beebeeb account.",
                        crate::platform::device_name()
                    ),
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            )
            .child(
                col()
                    .gap(4.0)
                    .child(
                        primary("welcome-offline", "Use offline", t)
                            .on_press(|s: &mut State| s.start_local()),
                    )
                    .child(
                        label(
                            "welcome-offline-note",
                            &format!(
                                "Your vault stays on {}. No account.",
                                crate::platform::device_name()
                            ),
                            type_::CAPTION,
                            t.text_secondary,
                        )
                        .wrap(),
                    ),
            )
            .child(
                outline("welcome-sign-in", "Sign in", t).on_press(|s: &mut State| s.go_sign_in()),
            )
            .child(
                outline("welcome-link", "Sign in with another device", t)
                    .on_press(|s: &mut State| s.go_link_sign_in()),
            )
            .child(
                outline("welcome-backup", "Open a backup", t)
                    .on_press(|s: &mut State| s.start_restore()),
            )
            .children(s.problem.map(|_| problem(s, t)))
            .child(get_beebeeb_link(t)),
    )
}

/// The small "No Beebeeb account? Get Beebeeb" link.
fn get_beebeeb_link(t: &Theme) -> El {
    row()
        .key("get-beebeeb")
        .role("button")
        .label("Get Beebeeb".to_string())
        .focusable(true)
        .gap(4.0)
        .child(label(
            "get-beebeeb-q",
            "No Beebeeb account?",
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(label(
            "get-beebeeb-go",
            "Get Beebeeb",
            type_::CAPTION,
            t.text,
        ))
        .on_press(|s: &mut State| s.open_get_beebeeb())
}

/// "Forgot password?" under the password field: the web page takes the email, the master key and a new password.
/// Once it is pressed, a line gives the address and says to come back here.
pub(super) fn forgot_password(t: &Theme) -> El {
    let link = row()
        .key("signin-forgot")
        .role("button")
        .label("Forgot password?".to_string())
        .focusable(true)
        .child(
            col()
                .child(label(
                    "signin-forgot-label",
                    "Forgot password?",
                    type_::BODY,
                    t.text_secondary,
                ))
                .child(el().h(1.0).fill(t.text_secondary)),
        )
        .on_press_tx(|s: &mut State, tx| s.open_recovery_page(tx));
    let mut c = col().gap(4.0).child(row().child(link));
    if State::recovery_opened() {
        c = c.child(
            label(
                "signin-forgot-note",
                &format!(
                    "Set a new password in your browser at {}, then sign in here with it.",
                    State::recovery_address()
                ),
                type_::CAPTION,
                t.text_secondary,
            )
            .wrap(),
        );
    }
    c
}

/// The round initials of an account.
fn account_initials(key: &str, who: &str, size: f32, t: &Theme) -> El {
    row()
        .w(size)
        .h(size)
        .radius(size / 2.0)
        .fill(t.selection_row)
        .center()
        .child(label(
            key,
            &crate::app::account::initials(&who.replace(' ', ".")).to_uppercase(),
            type_::LABEL,
            t.text_secondary,
        ))
}

/// AM-A02: the account of another Beebeeb app on this computer, above the email.
fn continue_card(s: &State, account: &Account, t: &Theme) -> El {
    let who = account.who();
    let mut words = col().w(0.0).grow(1.0).gap(2.0).child(
        label(
            "continue-who",
            &format!("Continue as {who}"),
            type_::LABEL,
            t.text,
        )
        .wrap_anywhere(),
    );
    if account.person_name.is_some() {
        words = words.child(
            label(
                "continue-email",
                &account.email,
                type_::META_MONO,
                t.text_secondary,
            )
            .wrap_anywhere(),
        );
    }
    words = words.child(
        label(
            "continue-app",
            &format!(
                "Signed in to {} on {}",
                account.app,
                crate::platform::device_name()
            ),
            type_::CAPTION,
            t.text_secondary,
        )
        .wrap(),
    );
    col()
        .gap(12.0)
        .child(
            col()
                .gap(12.0)
                .px(14.0)
                .py(14.0)
                .radius(16.0)
                .fill(t.card)
                .border(1.0, t.card_border)
                .child(
                    row()
                        .gap(10.0)
                        .items_center()
                        .child(account_initials("continue-initials", who, 40.0, t))
                        .child(words),
                )
                .child(step_button(
                    primary("continue-open", &continue_words(), t),
                    s,
                    |s: &mut State| s.continue_open(),
                )),
        )
        .child(
            row()
                .gap(10.0)
                .items_center()
                .child(el().h(1.0).w(0.0).grow(1.0).fill(t.card_border))
                .child(label(
                    "continue-or",
                    "or use email and password",
                    type_::CAPTION,
                    t.text_secondary,
                ))
                .child(el().h(1.0).w(0.0).grow(1.0).fill(t.card_border)),
        )
}

fn continue_words() -> String {
    format!("Continue with {}", crate::platform::unlock_name())
}

/// AM-A04 to A06: the page behind the Touch ID question, and why nobody was signed in.
pub(super) fn continue_as(s: &State, t: &Theme) -> El {
    let Some(account) = &s.cont.page else {
        return sign_in(s, t);
    };
    let who = account.who();
    let refused = s.cont.refused;
    let ring = if refused == Some(Refused::NotRecognized) {
        t.red
    } else {
        t.text
    };
    let mut c = col()
        .gap(12.0)
        .child(
            row()
                .key("continue-back")
                .role("button")
                .label("Sign in".to_string())
                .focusable(true)
                .child(label(
                    "continue-back-label",
                    "‹ Sign in",
                    type_::CAPTION,
                    t.text_secondary,
                ))
                .on_press(|s: &mut State| s.continue_leave()),
        )
        .child(
            row().w_full().center().child(
                row()
                    .w(104.0)
                    .h(104.0)
                    .radius(52.0)
                    .border(3.0, ring)
                    .center()
                    .child(account_initials("continue-ring", who, 64.0, t)),
            ),
        )
        .child(
            label("title", &format!("Continue as {who}"), H1, t.text)
                .wrap_anywhere()
                .w_full()
                .align(rune::Align::Center),
        )
        .child(
            label(
                "lede",
                &format!(
                    "Pass joins your Beebeeb account on {}. Confirm with {} first: it never happens silently.",
                    crate::platform::device_name(),
                    crate::platform::unlock_name()
                ),
                type_::BODY,
                t.text_secondary,
            )
            .wrap()
            .w_full()
            .align(rune::Align::Center),
        );
    if account.person_name.is_some() {
        c = c.child(
            label(
                "continue-email",
                &account.email,
                type_::META_MONO,
                t.text_secondary,
            )
            .wrap_anywhere()
            .w_full()
            .align(rune::Align::Center),
        );
    }
    if let Some(refused) = refused {
        c = c.child(refusal(refused, &account.app, t));
    }
    c = c.child(problem(s, t));
    if refused.is_none_or(Refused::again) {
        let words = if s.busy {
            "Signing in…".to_string()
        } else if refused.is_some() {
            format!("Try {} again", crate::platform::unlock_name())
        } else {
            continue_words()
        };
        c = c.child(step_button(
            primary("continue-ask", &words, t),
            s,
            |s: &mut State| s.continue_ask(),
        ));
    }
    auth_card(
        t,
        c.child(
            outline("continue-other", "Use another way to sign in", t)
                .on_press(|s: &mut State| s.continue_leave()),
        ),
    )
}

/// The banner of a refusal: red only when the person was not recognized.
fn refusal(refused: Refused, app: &str, t: &Theme) -> El {
    let bad = refused == Refused::NotRecognized;
    super::lock::notice_card(
        "continue-no",
        &refused.title(app),
        refused.text(),
        bad,
        true,
        t,
    )
}

/// DW-A02: email and password. With the account of another app on this computer that one comes first.
pub(super) fn sign_in(s: &State, t: &Theme) -> El {
    let words = if s.busy { "Signing in…" } else { "Sign in" };
    let card = s.cont.card.as_ref();
    let submit = if card.is_some() {
        outline("signin-submit", words, t)
    } else {
        primary("signin-submit", words, t)
    };
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(
                row()
                    .items_center()
                    .gap(8.0)
                    .child(label("title", "Sign in to Pass", H1, t.text))
                    .child(beta_pill(t)),
            )
            .child(label(
                "lede",
                "One Beebeeb account for Drive, Pass, VPN, Chat and Mail.",
                type_::BODY,
                t.text_secondary,
            ))
            .children(State::sign_out_note().then(|| {
                label(
                    "signin-stays",
                    "This computer stays in your list of devices. You can sign it out there from another device.",
                    type_::CAPTION,
                    t.text_secondary,
                )
                .wrap()
            }))
            .children(card.map(|account| continue_card(s, account, t)))
            .child(input(
                "signin-email",
                "Email",
                "you@example.com",
                &s.email,
                t,
                |s: &mut State| &mut s.email,
            ))
            .child(input_submit(
                "signin-password",
                "Password",
                "Your Beebeeb password",
                &s.password,
                t,
                |s: &mut State| &mut s.password,
                |s: &mut State, _| s.sign_in(),
            ))
            .child(forgot_password(t))
            .child(problem(s, t))
            .child(submit.on_press(|s: &mut State| s.sign_in())),
    )
}

/// The second step when the account has two-factor authentication on.
pub(super) fn second_factor(s: &State, t: &Theme) -> El {
    let backup = code_input::backup();
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(
                row()
                    .key("code-back")
                    .role("button")
                    .label("Sign in".to_string())
                    .focusable(true)
                    .child(label(
                        "code-back-label",
                        "‹ Sign in",
                        type_::CAPTION,
                        t.text_secondary,
                    ))
                    .on_press(|s: &mut State| s.leave_second_step()),
            )
            .child(label("title", "Two-factor authentication", H1, t.text))
            .child(
                label(
                    "lede",
                    if backup {
                        "Enter one of your 8-digit backup codes."
                    } else {
                        "Enter the 6-digit code from your authenticator app."
                    },
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            )
            .child(if backup {
                input_submit(
                    "code-input",
                    "Backup code",
                    "8 digits",
                    &s.code,
                    t,
                    |s: &mut State| &mut s.code,
                    |s: &mut State, _| s.submit_code(),
                )
            } else {
                code_input::code_boxes(&s.code, t, |s: &mut State, _| s.submit_code())
            })
            .child(problem(s, t))
            .child(
                row()
                    .key("code-toggle")
                    .role("button")
                    .label("Switch code type".to_string())
                    .focusable(true)
                    .child(label(
                        "code-toggle-label",
                        if backup {
                            "Use the authenticator code"
                        } else {
                            "Use a backup code"
                        },
                        type_::CAPTION,
                        t.text_secondary,
                    ))
                    .on_press(|s: &mut State| {
                        s.code.clear();
                        code_input::set_backup(!code_input::backup());
                    }),
            )
            .child(
                primary(
                    "code-submit",
                    if s.busy { "Checking…" } else { "Continue" },
                    t,
                )
                .on_press(|s: &mut State| s.submit_code()),
            ),
    )
}

/// The 12-words field with the padlock in front, autofocus optional (the changed-elsewhere step focuses it).
fn words_field(
    name: &str,
    hint: &str,
    key_view: &TextEdit,
    t: &Theme,
    trailing: Option<El>,
    focus: bool,
) -> El {
    let mut field = text_input(key_view, type_::LIST_ITEM)
        .caret(t.text, t.accent_wash)
        .on_edit(|s: &mut State| &mut s.phrase)
        .on_submit(|s: &mut State, _| {
            local::set_shown(false);
            s.submit_recovery()
        })
        .key("recovery-input".to_string())
        .label(name.to_string())
        .single_line()
        .color(t.text)
        .placeholder(hint.to_string(), t.text_tertiary)
        .w(0.0)
        .grow(1.0);
    if focus {
        field = field.autofocus();
    }
    let mut r = row()
        .h(36.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(t.field)
        .border(1.0, t.card_border)
        .focus_within_ring(2.0, 0.0, crate::tokens::amber())
        .child(local::lock_icon(t))
        .child(field);
    if let Some(x) = trailing {
        r = r.child(x);
    }
    col()
        .gap(4.0)
        .child(label(
            "recovery-input-name",
            name,
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(r)
}

/// The master key never leaves your devices: the 12 words of your master key open it once, on this device.
/// On the lock screen after a password that the server took and that opens nothing here (old keybag present), the same
/// step asks for the 12 words once and offers Back instead of another device.
pub(super) fn recovery(s: &State, t: &Theme) -> El {
    let words_once = s.keybag.is_some() && !s.is_local();
    // After "Continue as" no password was typed on this computer yet: nothing was changed elsewhere.
    let first_password = words_once && s.keybag.as_ref().is_some_and(|k| !k.has_password());
    let hello_line = if words_once {
        let password = if first_password {
            "your password"
        } else {
            "your new password"
        };
        if s.hello_ok {
            format!(
                "After this, {} or {password} opens Pass.",
                crate::platform::unlock_name()
            )
        } else {
            format!("After this, {password} opens Pass.")
        }
    } else if s.hello_ok {
        format!(
            "{} will protect the key on {}; your password stays as the fallback.",
            crate::platform::unlock_name(),
            crate::platform::device_name()
        )
    } else {
        format!(
            "Your password will protect the key on {}.",
            crate::platform::device_name()
        )
    };
    // Masked like a password; the reveal is the view's alone (the state's edit is not changed).
    let shown = local::shown_now();
    let mut key_view = s.phrase.clone().secure();
    key_view.set_revealed(shown);
    let eye_name = match (words_once, shown) {
        (true, true) => "Hide 12 words",
        (true, false) => "Show 12 words",
        (false, true) => "Hide master key",
        (false, false) => "Show master key",
    };
    let key_eye = row()
        .key("recovery-eye")
        .role("button")
        .label(eye_name.to_string())
        .w(24.0)
        .h(24.0)
        .center()
        .radius(4.0)
        .hover(t.hover)
        .focusable(true)
        .child(icons::draw(if shown { &icons::EYE_OFF } else { &icons::EYE }, 16.0, t.text_secondary))
        .on_press(|_: &mut State| local::set_shown(!local::shown_now()));
    let (title, lede) = if first_password {
        (
            "Enter your 12 words",
            "Your password is right. Enter your 12 words once to open Pass here.",
        )
    } else if words_once {
        (
            "Enter your 12 words",
            "Your password was changed on another device. Enter your 12 words once to open Pass here.",
        )
    } else {
        (
            "Your master key",
            "Beebeeb can't read your vault, so it can't unlock it for you either. Enter your master key (12 words) once.",
        )
    };
    let field = if words_once {
        words_field(
            "12 words",
            "12 words, separated by spaces",
            &key_view,
            t,
            Some(key_eye),
            true,
        )
    } else {
        local::icon_field(
            (
                "recovery-input",
                "Master key",
                "12 words, separated by spaces",
            ),
            &key_view,
            t,
            |s: &mut State| &mut s.phrase,
            |s: &mut State, _| {
                local::set_shown(false);
                s.submit_recovery()
            },
            Some(key_eye),
        )
    };
    let last = if words_once {
        outline("recovery-back", "Back", t).on_press(|s: &mut State| s.leave_words())
    } else {
        outline("recovery-link", "Ask another device instead", t)
            .on_press(|s: &mut State| s.start_link_new())
    };
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(label("title", title, H1, t.text))
            .child(label("lede", lede, type_::BODY, t.text_secondary).wrap())
            .child(field)
            .child(label("recovery-hello", &hello_line, type_::BODY, t.text_secondary).wrap())
            .child(problem(s, t))
            .child(
                primary(
                    "recovery-submit",
                    if s.busy { "Unlocking…" } else { "Unlock" },
                    t,
                )
                .on_press(|s: &mut State| s.submit_recovery()),
            )
            .child(last),
    )
}

/// Pass is off for this account (403 `pass_not_enabled`, or `/me` without `pass`): the words of the web vault
/// without a vault, so an account that never had a vault or a plan sees the same page as one whose plan ended.
pub(super) fn not_enabled(s: &State, t: &Theme) -> El {
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(label("title", "Read only", H1, t.text).wrap())
            .child(label(
                "lede",
                "Your plan has ended. You can open, copy and fill everything, but not add or change.",
                type_::BODY,
                t.text_secondary,
            ).wrap())
            .child(label("not-enabled-email", s.account_email(), type_::BODY, t.text))
            .child(problem(s, t))
            .child(primary("not-enabled-choose", "Choose a plan", t).on_press(|s: &mut State| s.open_plans()))
            .child(outline("not-enabled-check", if s.busy { "Checking…" } else { "Check again" }, t).on_press(|s: &mut State| s.check_pass()))
            .child(outline("not-enabled-sign-out", "Sign out", t).on_press(|s: &mut State| s.ask(crate::app::account::Confirm::ThisApp))),
    )
}
