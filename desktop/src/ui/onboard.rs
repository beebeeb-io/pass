//! The one-time offer after the first vault open on this computer: put the extension in the default browser.

#[allow(unused_imports)]
use super::*;

pub(super) fn view(s: &State, t: &Theme) -> El {
    let name = s.ext_browser.map_or("your browser", |b| b.name());
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(label("ext-title", &format!("Fill logins in {name}"), H1, t.text).wrap())
            .child(
                label(
                    "ext-lede",
                    "The Beebeeb Pass extension fills your logins and one-time codes on the sites you visit. It talks to this app and shows nothing until you unlock.",
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            )
            .child(primary("ext-install", &format!("Install for {name}"), t).on_press(|s: &mut State| s.ext_install()))
            .child(outline("ext-not-now", "Not now", t).on_press(|s: &mut State| s.ext_not_now()))
            .child(label("ext-note", "You can add it later in Settings.", type_::BODY, t.text_secondary).wrap()),
    )
}
