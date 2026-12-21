//! The auth area of the screens.

#[allow(unused_imports)]
use super::*;

/// First-run screens: brand panel on the left, the form centred on the right.
pub(super) fn auth_card(t: &Theme, content: El) -> El {
    row().w_full().h_full().child(brand_panel(t)).child(
        col()
            .grow(1.0)
            .h_full()
            .fill(t.surface)
            .center()
            .child(col().w(340.0).gap(14.0).child(content)),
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
pub(super) fn welcome(t: &Theme) -> El {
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
                    "Keep your passwords on this computer, or sign in to your Beebeeb account.",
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
                            "Your vault stays on this computer. No account.",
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

/// DW-A02: email and password.
pub(super) fn sign_in(s: &State, t: &Theme) -> El {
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
            .child(problem(s, t))
            .child(
                primary(
                    "signin-submit",
                    if s.busy { "Signing in…" } else { "Sign in" },
                    t,
                )
                .on_press(|s: &mut State| s.sign_in()),
            ),
    )
}

/// The second step when the account has two-factor sign-in on.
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
            .child(label("title", "Second step", H1, t.text))
            .child(
                label(
                    "lede",
                    if backup {
                        "Enter one of your backup codes."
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
                    "xxxx-xxxx",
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

/// The master key never leaves your devices: the 12 words of your master key open it once, on this device.
pub(super) fn recovery(s: &State, t: &Theme) -> El {
    let hello_line = if s.hello_ok {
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
    let key_eye = row()
        .key("recovery-eye")
        .role("button")
        .label(
            if shown {
                "Hide master key"
            } else {
                "Show master key"
            }
            .to_string(),
        )
        .w(24.0)
        .h(24.0)
        .center()
        .radius(4.0)
        .hover(t.hover)
        .focusable(true)
        .child(local::eye_icon(shown, t))
        .on_press(|_: &mut State| local::set_shown(!local::shown_now()));
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(label("title", "Your master key", H1, t.text))
            .child(label(
                "lede",
                "Beebeeb can't read your vault, so it can't unlock it for you either. Enter your master key (12 words) once.",
                type_::BODY,
                t.text_secondary,
            ).wrap())
            .child(
                local::icon_field(
                    ("recovery-input", "Master key", "twelve words separated by spaces"),
                    &key_view,
                    t,
                    |s: &mut State| &mut s.phrase,
                    |s: &mut State, _| {
                        local::set_shown(false);
                        s.submit_recovery()
                    },
                    Some(key_eye),
                ),
            )
            .child(label("recovery-hello", &hello_line, type_::BODY, t.text_secondary).wrap())
            .child(problem(s, t))
            .child(primary("recovery-submit", if s.busy { "Unlocking…" } else { "Unlock" }, t).on_press(|s: &mut State| s.submit_recovery()))
            .child(outline("recovery-link", "Ask another device instead", t).on_press(|s: &mut State| s.start_link_new())),
    )
}

/// Pass is in closed beta and off for this account (403 `pass_not_enabled`, or `/me` without `pass`).
pub(super) fn not_enabled(s: &State, t: &Theme) -> El {
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(beta_pill(t))
            .child(label("title", "Pass isn't enabled for your account yet", H1, t.text).wrap())
            .child(label(
                "lede",
                "Pass is in beta and opens to a few accounts at a time. Your vault and your data are safe.",
                type_::BODY,
                t.text_secondary,
            ).wrap())
            .child(label("not-enabled-email", s.account_email(), type_::BODY, t.text))
            .child(problem(s, t))
            .child(primary("not-enabled-check", if s.busy { "Checking…" } else { "Check again" }, t).on_press(|s: &mut State| s.check_pass()))
            .child(outline("not-enabled-get", "Get Beebeeb", t).on_press(|s: &mut State| s.open_get_beebeeb()))
            .child(outline("not-enabled-sign-out", "Sign out", t).on_press(|s: &mut State| s.sign_out())),
    )
}
