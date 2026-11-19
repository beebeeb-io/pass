//! The auth area of the screens.

#[allow(unused_imports)]
use super::*;

/// First-run screens: brand panel on the left, the form centred on the right.
pub(super) fn auth_card(t: &Theme, content: El) -> El {
    row().w_full().h_full().child(brand_panel(t)).child(
        col().grow(1.0).h_full().fill(t.surface).center().child(col().w(340.0).gap(14.0).child(content)),
    )
}

/// The closed-beta mark: a small amber-washed pill.
pub(super) fn beta_pill(t: &Theme) -> El {
    row().key("beta-pill").px(8.0).py(2.0).radius(10.0).fill(t.accent_wash).child(label("beta-pill-label", "Beta", type_::BADGE, t.text))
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
            .child(row().items_center().gap(8.0).child(label("title", "Welcome to Beebeeb Pass", H1, t.text)).child(beta_pill(t)))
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
            .child(row().items_center().gap(8.0).child(label("title", "Sign in to Pass", H1, t.text)).child(beta_pill(t)))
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

/// The master key never leaves your devices: the recovery phrase opens it once, on this PC.
pub(super) fn recovery(s: &State, t: &Theme) -> El {
    let hello_line = if s.hello_ok {
        "Windows Hello will protect the key on this PC; your password stays as the fallback."
    } else {
        "Your password will protect the key on this PC."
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
            .child(label("recovery-hello", hello_line, type_::BODY, t.text_secondary))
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
            .child(label("not-enabled-email", &s.account_email(), type_::BODY, t.text))
            .child(problem(s, t))
            .child(primary("not-enabled-check", if s.busy { "Checking…" } else { "Check again" }, t).on_press(|s: &mut State| s.check_pass()))
            .child(outline("not-enabled-sign-out", "Sign out", t).on_press(|s: &mut State| s.sign_out())),
    )
}
