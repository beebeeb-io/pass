//! Stub screen (po-08); a later item fills it in.

#[allow(unused_imports)]
use super::*;

pub(super) fn view(_s: &State, t: &Theme) -> El {
    super::lock::lock_card(
        t,
        super::travel::card(t).px(16.0).py(16.0).child(label(
            "upgrade-title",
            "Upgrade to an account",
            H1,
            t.text,
        )),
    )
}
