//! The lock area of the screens.

#[allow(unused_imports)]
use super::*;
use crate::app::Step;

/// The lock screen: one centred column with the lockup above the form.
pub(super) fn lock_card(t: &Theme, content: El) -> El {
    col()
        .w_full()
        .h_full()
        .center()
        .child(col().w(340.0).gap(14.0).child(lockup(t)).child(content))
}

/// A notice card on the lock screen: a bold line and a plain one. `bad` paints it as a failure.
fn notice(key: &str, title: &str, body: &str, bad: bool, t: &Theme) -> El {
    let fill = if bad {
        crate::tokens::red_fill()
    } else {
        t.hover
    };
    col()
        .gap(2.0)
        .px(12.0)
        .py(10.0)
        .radius(8.0)
        .fill(fill)
        .child(label(&format!("{key}-title"), title, type_::LABEL, t.text).wrap())
        .child(
            label(
                &format!("{key}-body"),
                body,
                type_::STATUS,
                t.text_secondary,
            )
            .wrap(),
        )
}

/// The lock screen: password, the platform unlock and PIN where this device and account have them.
pub(super) fn locked(s: &State, t: &Theme) -> El {
    let u = &s.lock_ui;
    match u.step {
        Some(Step::Offer) => return hello_offer(s, t),
        Some(Step::Unavailable) => return hello_unavailable(t),
        None => {}
    }
    if s.is_local() {
        return local_locked(s, t);
    }
    let hello_on = s.hello_ok
        && s.keybag.as_ref().is_some_and(|k| k.has_hello())
        && !u.hello_paused()
        && !u.ended;
    let mut c = col()
        .gap(12.0)
        .child(label("title", "Pass is locked", H1, t.text))
        .child(label(
            "lede",
            "Your vault is encrypted on this device.",
            type_::BODY,
            t.text_secondary,
        ));
    if u.ended {
        c = c.child(notice(
            "ended",
            "You were signed out",
            "Your session ended. The vault is still encrypted here. Sign in to open it.",
            false,
            t,
        ));
    } else if u.hello_paused() {
        c = c.child(notice(
            "paused",
            &format!(
                "{} is paused after 5 failed tries",
                crate::platform::unlock_name()
            ),
            "Enter your password. Nothing was unlocked.",
            true,
            t,
        ));
    } else if u.hello_fails > 0 {
        c = c.child(notice(
            "hello-failed",
            &format!("{} check failed", crate::platform::unlock_name()),
            "Nothing was unlocked. Try again, or use your password.",
            true,
            t,
        ));
    }
    let pin = u.pin_mode && u.has_pin && !u.ended;
    if u.code_pw.is_some() {
        c = c
            .child(notice(
                "code-needed",
                "Your password was changed on another device",
                "Enter the code from your authenticator app (or a backup code) to open the vault with the new password.",
                false,
                t,
            ))
            .child(input_submit(
                "unlock-code",
                "Code",
                "6-digit or backup code",
                &u.code,
                t,
                |s: &mut State| &mut s.lock_ui.code,
                |s: &mut State, _| s.submit_lock_code(),
            ))
            .child(problem(s, t))
            .child(
                primary("unlock-code-submit", if s.busy { "Unlocking…" } else { "Unlock" }, t)
                    .on_press(|s: &mut State| s.submit_lock_code()),
            )
            .child(
                outline("unlock-code-back", "Back", t)
                    .on_press(|s: &mut State| s.cancel_lock_code()),
            );
        return lock_card(t, c);
    }
    if pin {
        c = c
            .child(input_submit(
                "unlock-pin",
                "PIN",
                "6 digits",
                &u.pin,
                t,
                |s: &mut State| &mut s.lock_ui.pin,
                |s: &mut State, _| s.submit_pin(),
            ))
            .child(problem(s, t))
            .child(
                primary(
                    "unlock-pin-submit",
                    if s.busy { "Unlocking…" } else { "Unlock" },
                    t,
                )
                .on_press(|s: &mut State| s.submit_pin()),
            )
            .child(
                outline("unlock-use-password", "Use password instead", t)
                    .on_press(|s: &mut State| s.toggle_pin_mode()),
            );
    } else {
        let go = if u.ended { "Sign in" } else { "Unlock" };
        c = c
            .child(super::local::icon_field(
                (
                    "unlock-password",
                    "Password",
                    if u.ended {
                        "Password"
                    } else {
                        "Your Beebeeb password"
                    },
                ),
                &s.password,
                t,
                |s: &mut State| &mut s.password,
                |s: &mut State, _| s.submit_unlock(),
                None,
            ))
            .child(problem(s, t))
            .child(
                primary("unlock-submit", if s.busy { "Unlocking…" } else { go }, t)
                    .on_press(|s: &mut State| s.submit_unlock()),
            );
        if hello_on {
            c = c.child(
                outline(
                    "unlock-hello",
                    &format!("Unlock with {}", crate::platform::unlock_name()),
                    t,
                )
                .on_press(|s: &mut State| s.unlock_hello()),
            );
        }
        if u.has_pin && !u.ended {
            c = c.child(
                outline("unlock-use-pin", "Unlock with PIN", t)
                    .on_press(|s: &mut State| s.toggle_pin_mode()),
            );
        }
        if s.hello_ok && !u.ended && s.keybag.as_ref().is_some_and(|k| !k.has_hello()) {
            c = c.child(
                outline(
                    "unlock-hello-offer",
                    &format!("Turn on {}", crate::platform::unlock_name()),
                    t,
                )
                .on_press(|s: &mut State| s.show_hello_step(true)),
            );
        }
    }
    c = c.child(outline("unlock-sign-out", "Sign out", t).on_press(|s: &mut State| s.sign_out()));
    lock_card(t, c)
}

/// The offline vault's lock screen: no account, no email, no PIN.
fn local_locked(s: &State, t: &Theme) -> El {
    let u = &s.lock_ui;
    let name = crate::platform::unlock_name();
    if let Some(Step::Offer) = u.step {
        return hello_offer(s, t);
    }
    let mut c = col()
        .gap(12.0)
        .child(label("title", "Pass is locked", H1, t.text))
        .child(label(
            "lede",
            "Your vault is encrypted on this device.",
            type_::BODY,
            t.text_secondary,
        ));
    if u.forgot {
        c = c
            .child(input_submit(
                "recover-phrase",
                "Recovery phrase",
                "12 words",
                &u.phrase,
                t,
                |s: &mut State| &mut s.lock_ui.phrase,
                |s: &mut State, _| s.submit_recover(),
            ))
            .child(input_submit(
                "recover-password",
                "New password",
                "A new password",
                &u.new_password,
                t,
                |s: &mut State| &mut s.lock_ui.new_password,
                |s: &mut State, _| s.submit_recover(),
            ))
            .child(problem(s, t))
            .child(
                primary(
                    "recover-submit",
                    if s.busy {
                        "Unlocking…"
                    } else {
                        "Set password and unlock"
                    },
                    t,
                )
                .on_press(|s: &mut State| s.submit_recover()),
            )
            .child(
                outline("recover-back", "Back to password", t)
                    .on_press(|s: &mut State| s.toggle_forgot()),
            );
        return lock_card(t, c);
    }
    c = c
        .child(super::local::icon_field(
            ("unlock-password", "Password", "Your vault password"),
            &s.password,
            t,
            |s: &mut State| &mut s.password,
            |s: &mut State, _| s.submit_unlock(),
            None,
        ))
        .child(problem(s, t))
        .child(
            primary(
                "unlock-submit",
                if s.busy { "Unlocking…" } else { "Unlock" },
                t,
            )
            .on_press(|s: &mut State| s.submit_unlock()),
        );
    if s.local_hello_on() {
        c = c.child(
            outline("unlock-hello", &format!("Unlock with {name}"), t)
                .on_press(|s: &mut State| s.unlock_hello()),
        );
    } else if s.hello_ok {
        c = c.child(
            outline("unlock-hello-offer", &format!("Turn on {name}"), t)
                .on_press(|s: &mut State| s.show_hello_step(true)),
        );
    }
    c = c.child(
        row()
            .key("unlock-forgot")
            .role("button")
            .label("Forgot your password? Use your recovery phrase".to_string())
            .focusable(true)
            .child(label(
                "unlock-forgot-label",
                "Forgot your password? Use your recovery phrase",
                type_::CAPTION,
                t.text_secondary,
            ))
            .on_press(|s: &mut State| s.toggle_forgot()),
    );
    lock_card(t, c)
}

/// "Turn on" the platform unlock: the password once, then the key is bound to this device.
fn hello_offer(s: &State, t: &Theme) -> El {
    lock_card(
        t,
        col()
            .gap(12.0)
            .child(label("hello-title", &format!("Turn on {}", crate::platform::unlock_name()), H1, t.text))
            .child(
                label(
                    "hello-lede",
                    &format!("Unlock Pass with your face, fingerprint or PIN instead of typing your password. {} keeps your biometric data; Pass never sees it.", crate::platform::os_name()),
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            )
            .child(
                input_submit("hello-password", "Password", "Your Beebeeb password", &s.password, t, |s: &mut State| &mut s.password, |s: &mut State, _| s.turn_on_hello()),
            )
            .child(problem(s, t))
            .child(primary("hello-on", &if s.busy { "Turning on…".to_string() } else { format!("Turn on {}", crate::platform::unlock_name()) }, t).on_press(|s: &mut State| s.turn_on_hello()))
            .child(outline("hello-not-now", "Not now, I'll use my password", t).on_press(|s: &mut State| s.show_hello_step(false))),
    )
}

/// &format!("{} isn't available", crate::platform::unlock_name()): back to the password.
fn hello_unavailable(t: &Theme) -> El {
    lock_card(
        t,
        col()
            .gap(12.0)
            .child(label("hello-off-title", &format!("{} isn't available", crate::platform::unlock_name()), H1, t.text))
            .child(
                label(
                    "hello-off-lede",
                    &format!("{} has no {} set up, or Pass isn't allowed to use it. Unlock with your account password.", crate::platform::device_name_cap(), crate::platform::unlock_name()),
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            )
            .child(primary("hello-off-continue", "Continue with password", t).on_press(|s: &mut State| s.show_hello_step(false))),
    )
}

/// The auto-lock picker: one row per preset, the current one marked. For the settings screen to place.
#[allow(dead_code)]
pub(super) fn auto_lock_picker(s: &State, t: &Theme) -> El {
    col().gap(2.0).children((0..AUTO_LOCK.len()).map(|i| {
        let on = s.auto_lock == i;
        row()
            .key(format!("auto-lock-{i}"))
            .role("button")
            .label(crate::app::auto_lock_words(i))
            .h(32.0)
            .px(12.0)
            .gap(8.0)
            .radius(6.0)
            .fill(if on { t.hover } else { t.paper })
            .hover(t.hover)
            .focusable(true)
            .on_press(move |s: &mut State| s.set_auto_lock(i))
            .child(
                label(
                    &format!("auto-lock-{i}-label"),
                    &crate::app::auto_lock_words(i),
                    type_::LIST_ITEM,
                    t.text,
                )
                .grow(1.0),
            )
            .child(label(
                &format!("auto-lock-{i}-mark"),
                if on { "✓" } else { "" },
                type_::LIST_ITEM,
                t.text,
            ))
    }))
}
