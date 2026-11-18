//! The lock area of the screens.

#[allow(unused_imports)]
use super::*;

/// The lock screen: one centred column with the lockup above the form.
pub(super) fn lock_card(t: &Theme, content: El) -> El {
    col().w_full().h_full().center().child(col().w(340.0).gap(14.0).child(lockup(t)).child(content))
}

/// The lock screen: password, and Windows Hello where the PC has it.
pub(super) fn locked(s: &State, t: &Theme) -> El {
    let mut c = col()
        .gap(12.0)
        .child(label("title", "Pass is locked", H1, t.text))
        .child(label("lede", "Your vault is encrypted on this device.", type_::BODY, t.text_secondary))
        .child(
            input("unlock-password", "Password", "Your Beebeeb password", &s.password, t)
                .on_edit(|s: &mut State| &mut s.password)
                .on_submit(|s: &mut State, _| s.submit_unlock()),
        )
        .child(problem(s, t))
        .child(primary("unlock-submit", if s.busy { "Unlocking…" } else { "Unlock" }, t).on_press(|s: &mut State| s.submit_unlock()));
    if s.hello_ok && s.keybag.as_ref().is_some_and(|k| k.has_hello()) {
        c = c.child(outline("unlock-hello", "Unlock with Windows Hello", t).on_press(|s: &mut State| s.unlock_hello()));
    }
    c = c.child(outline("unlock-sign-out", "Sign out", t).on_press(|s: &mut State| s.sign_out()));
    lock_card(t, c)
}
