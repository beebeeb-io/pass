//! The auth area of the screens.

#[allow(unused_imports)]
use super::*;

/// First-run screens: brand panel on the left, the form centred on the right.
pub(super) fn auth_card(t: &Theme, content: El) -> El {
    row().w_full().h_full().child(brand_panel(t)).child(
        col().grow(1.0).h_full().fill(t.surface).center().child(col().w(340.0).gap(14.0).child(content)),
    )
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
            .child(label("title", "Welcome to Beebeeb Pass", H1, t.text))
            .child(label(
                "lede",
                "Sign in to your Beebeeb account. It works in every Beebeeb app.",
                type_::BODY,
                t.text_secondary,
            ).wrap())
            .child(primary("welcome-sign-in", "Sign in", t).on_press(|s: &mut State| s.go_sign_in()))
            .child(outline("welcome-link", "Sign in with another device", t).on_press(|s: &mut State| s.go_link_sign_in())),
    )
}

/// DW-A02: email and password.
pub(super) fn sign_in(s: &State, t: &Theme) -> El {
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(label("title", "Sign in to Pass", H1, t.text))
            .child(label("lede", "One Beebeeb account for Drive, Pass, VPN, Chat and Mail.", type_::BODY, t.text_secondary))
            .child(input("signin-email", "Email", "you@example.com", &s.email, t).on_edit(|s: &mut State| &mut s.email))
            .child(
                input("signin-password", "Password", "Your Beebeeb password", &s.password, t)
                    .on_edit(|s: &mut State| &mut s.password)
                    .on_submit(|s: &mut State, _| s.sign_in()),
            )
            .child(problem(s, t))
            .child(primary("signin-submit", if s.busy { "Signing in…" } else { "Sign in" }, t).on_press(|s: &mut State| s.sign_in())),
    )
}

/// The second step when the account has two-factor sign-in on.
pub(super) fn second_factor(s: &State, t: &Theme) -> El {
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(label("title", "Second step", H1, t.text))
            .child(label("lede", "Enter the code from your authenticator app, or a backup code.", type_::BODY, t.text_secondary))
            .child(
                input("code-input", "Code", "123456", &s.code, t)
                    .on_edit(|s: &mut State| &mut s.code)
                    .on_submit(|s: &mut State, _| s.submit_code()),
            )
            .child(problem(s, t))
            .child(primary("code-submit", if s.busy { "Checking…" } else { "Continue" }, t).on_press(|s: &mut State| s.submit_code())),
    )
}

/// The master key never leaves your devices: the recovery phrase opens it once, on this device.
pub(super) fn recovery(s: &State, t: &Theme) -> El {
    let hello_line = if s.hello_ok {
        format!(
            "{} will protect the key on {}; your password stays as the fallback.",
            crate::platform::unlock_name(),
            crate::platform::device_name()
        )
    } else {
        format!("Your password will protect the key on {}.", crate::platform::device_name())
    };
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(label("title", "Your recovery phrase", H1, t.text))
            .child(label(
                "lede",
                "Beebeeb can't read your vault, so it can't unlock it for you either. Enter your 12-word recovery phrase once.",
                type_::BODY,
                t.text_secondary,
            ))
            .child(
                input("recovery-input", "Recovery phrase", "twelve words separated by spaces", &s.phrase, t)
                    .on_edit(|s: &mut State| &mut s.phrase)
                    .on_submit(|s: &mut State, _| s.submit_recovery()),
            )
            .child(label("recovery-hello", &hello_line, type_::BODY, t.text_secondary))
            .child(problem(s, t))
            .child(primary("recovery-submit", if s.busy { "Unlocking…" } else { "Unlock" }, t).on_press(|s: &mut State| s.submit_recovery()))
            .child(outline("recovery-link", "Ask another device instead", t).on_press(|s: &mut State| s.start_link_new())),
    )
}
