//! The account-only gate: in local mode, screens that need an account show this card instead (po-08 seam).

#[allow(unused_imports)]
use super::*;

/// True for the screens that need an account.
pub(super) fn needs_account(screen: Screen) -> bool {
    matches!(
        screen,
        Screen::Share
            | Screen::Send
            | Screen::Emergency
            | Screen::Travel
            | Screen::Link
            | Screen::Account
    )
}

fn area(screen: Screen) -> &'static str {
    match screen {
        Screen::Share => "Share",
        Screen::Send => "Send",
        Screen::Emergency => "Emergency access",
        Screen::Travel => "Travel mode",
        Screen::Link => "Sign in a new device",
        _ => "Account",
    }
}

pub(super) fn view(s: &State, t: &Theme) -> El {
    let name = area(s.screen);
    super::lock::lock_card(
        t,
        super::travel::card(t)
            .px(16.0)
            .py(16.0)
            .gap(10.0)
            .child(label("gate-title", name, H1, t.text))
            .child(
                label(
                    "gate-body",
                    &format!(
                        "{name} needs sync. Your vault stays encrypted; we still can't read it."
                    ),
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            )
            .child(
                primary("gate-sync", "Turn on sync", t).on_press(|s: &mut State| s.start_upgrade()),
            )
            .child(
                outline("gate-get", "Get Beebeeb", t)
                    .on_press(|s: &mut State| s.open_get_beebeeb()),
            )
            .child(outline("gate-back", "Back", t).on_press(|s: &mut State| {
                s.screen = if s.open.is_some() {
                    Screen::Vault
                } else {
                    Screen::Locked
                };
            })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_account_areas_are_gated() {
        let gated = [
            Screen::Share,
            Screen::Send,
            Screen::Emergency,
            Screen::Travel,
            Screen::Link,
            Screen::Account,
        ];
        for sc in gated {
            assert!(needs_account(sc), "{sc:?}");
        }
        let open = [
            Screen::Vault,
            Screen::Locked,
            Screen::Settings,
            Screen::Health,
            Screen::Export,
            Screen::History,
            Screen::Attachments,
            Screen::Local,
            Screen::Upgrade,
            Screen::Downgrade,
            Screen::Welcome,
        ];
        for sc in open {
            assert!(!needs_account(sc), "{sc:?}");
        }
    }
}
