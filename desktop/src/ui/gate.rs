//! The account-only gate: in local mode, screens that need an account show this card instead (po-08 seam).

#[allow(unused_imports)]
use super::*;

/// True for the screens that need an account. Filled in by the item that owns the gate.
pub(super) fn needs_account(_screen: Screen) -> bool {
    false
}

pub(super) fn view(_s: &State, t: &Theme) -> El {
    super::lock::lock_card(
        t,
        super::travel::card(t).px(16.0).py(16.0).child(label(
            "gate-title",
            "This needs a Beebeeb account",
            H1,
            t.text,
        )),
    )
}
