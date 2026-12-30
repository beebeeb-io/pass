//! The travel area of the screens (PM-26), and the few pieces the emergency and health screens share with it.
//! No logic here: every answer comes from `app::travel` and `flow::travel`.

#[allow(unused_imports)]
use super::*;
use crate::flow::travel::{banner_words, safe_words};

/// The page every tools screen sits in: a title with Close, a line under it, then the body.
pub(super) fn page(
    key: &str,
    title: &str,
    sub: Option<&str>,
    close: El,
    body: El,
    t: &Theme,
) -> El {
    let mut head = col()
        .gap(2.0)
        .child(label(&format!("{key}-title"), title, H1, t.text));
    if let Some(sub) = sub {
        head = head.child(label(
            &format!("{key}-sub"),
            sub,
            type_::BODY,
            t.text_secondary,
        ));
    }
    row().w_full().h_full().px(32.0).py(24.0).child(
        col()
            .w(592.0)
            .h_full()
            .gap(12.0)
            .child(
                row()
                    .items_center()
                    .child(head)
                    .child(spacer())
                    .child(close),
            )
            // Only what stands under the title scrolls when it is higher than the window.
            .child(
                col()
                    .key(format!("{key}-scroll"))
                    .w_full()
                    .shrink()
                    .min_h(0.0)
                    .scroll(rune::ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(body),
            ),
    )
}

/// A grey callout with a bold line over its words.
pub(super) fn callout(key: &str, title: &str, words: &str, fill: rune::Color, t: &Theme) -> El {
    col()
        .key(key.to_string())
        .gap(2.0)
        .px(14.0)
        .py(12.0)
        .radius(10.0)
        .fill(fill)
        .child(label(
            &format!("{key}-title"),
            title,
            type_::BODY_SEMI,
            t.text,
        ))
        .child(label(&format!("{key}-body"), words, type_::BODY, t.text_secondary).wrap())
}

pub(super) fn section(key: &str, words: &str, t: &Theme) -> El {
    el().px(14.0)
        .child(label(key, words, type_::SECTION_LABEL, t.text_secondary))
}

/// The white card the board's rows sit in.
pub(super) fn card(t: &Theme) -> El {
    col().fill(t.paper).border(1.0, t.card_border).radius(10.0)
}

/// A switch: Beebeeb yellow with a dark dot when on, grey with a white dot when off.
pub(super) fn toggle(key: &str, words: &str, on: bool, t: &Theme) -> El {
    let knob = el()
        .w(14.0)
        .h(14.0)
        .radius(7.0)
        .fill(if on { t.accent_text_on } else { t.white });
    let track = row()
        .w(36.0)
        .h(20.0)
        .px(3.0)
        .items_center()
        .radius(10.0)
        .fill(if on { t.accent } else { t.separator_strong });
    row()
        .key(key.to_string())
        .role("switch")
        .label(format!("{words}: {}", if on { "on" } else { "off" }))
        .focusable(true)
        .child(if on {
            track.justify_end().child(knob)
        } else {
            track.child(knob)
        })
}

pub(super) fn view(s: &State, t: &Theme) -> El {
    let tv = &s.travel;
    let close = outline("travel-close", "Close", t).on_press(|s: &mut State| s.close_travel());
    let mut body = col().gap(12.0);
    body = body.child(
        card(t).child(
            row()
                .items_center()
                .gap(10.0)
                .px(10.0)
                .py(10.0)
                .child(
                    col()
                        .w(0.0)
                        .grow(1.0)
                        .child(label(
                            "travel-mode-name",
                            "Travel mode",
                            type_::LIST_ITEM,
                            t.text,
                        ))
                        .child(
                            label(
                                "travel-mode-sub",
                                "Hide vaults you don't need while you cross a border",
                                type_::BODY,
                                t.text_secondary,
                            )
                            .wrap(),
                        ),
                )
                .children((tv.on || !s.plan_ended()).then(|| {
                    toggle("travel-switch", "Travel mode", tv.on, t)
                        .on_press(|s: &mut State| s.travel_toggle())
                })),
        ),
    );
    if tv.on {
        body = body.child(callout(
            "travel-banner",
            "Travel mode is on",
            &banner_words(tv.hidden()),
            t.field,
            t,
        ));
    }
    if tv.asking {
        body = body.child(
            col()
                .key("travel-step-up")
                .gap(8.0)
                .px(14.0)
                .py(12.0)
                .radius(10.0)
                .fill(t.card)
                .border(1.0, t.card_border)
                .child(label(
                    "travel-step-title",
                    "Turn travel mode off",
                    type_::BODY_SEMI,
                    t.text,
                ))
                .child(input_submit(
                    "travel-password",
                    "Password",
                    "Your Beebeeb password",
                    &tv.password,
                    t,
                    |s: &mut State| &mut s.travel.password,
                    |s: &mut State, _| s.travel_confirm_off(),
                ))
                .child(
                    row()
                        .gap(8.0)
                        .child(
                            outline("travel-step-cancel", "Cancel", t)
                                .on_press(|s: &mut State| s.travel_cancel_off()),
                        )
                        .child(spacer())
                        .child(
                            primary(
                                "travel-step-submit",
                                if s.busy { "Checking…" } else { "Turn off" },
                                t,
                            )
                            .on_press(|s: &mut State| s.travel_confirm_off()),
                        ),
                ),
        );
    }
    if let Some(words) = &tv.problem {
        body = body.child(
            label(
                "travel-problem",
                words,
                type_::STATUS,
                crate::tokens::red_text(t.dark),
            )
            .wrap(),
        );
    }
    if !tv.vaults.is_empty() {
        let mut list = card(t);
        for (i, (id, name, role)) in tv.vaults.iter().enumerate() {
            let id = *id;
            let safe = tv.is_safe(&id);
            let own = *role == beebeeb_pass::api::Role::Owner;
            if i > 0 {
                list = list.child(el().h(1.0).fill(t.separator));
            }
            list = list.child(
                row()
                    .items_center()
                    .gap(10.0)
                    .px(10.0)
                    .py(8.0)
                    .child(avatar(&format!("travel-vault-{i}-icon"), name, 28.0, t))
                    .child(
                        col()
                            .w(0.0)
                            .grow(1.0)
                            .child(
                                label(
                                    &format!("travel-vault-{i}-name"),
                                    name,
                                    type_::LIST_ITEM,
                                    t.text,
                                )
                                .truncate(),
                            )
                            .child(
                                label(
                                    &format!("travel-vault-{i}-sub"),
                                    &if own {
                                        safe_words(safe).to_string()
                                    } else {
                                        format!("{}. The owner decides this.", safe_words(safe))
                                    },
                                    type_::BODY,
                                    t.text_secondary,
                                )
                                .wrap(),
                            ),
                    )
                    .children((own && !s.plan_ended()).then(|| {
                        toggle(
                            &format!("travel-vault-{i}-safe"),
                            &format!("{name} safe for travel"),
                            safe,
                            t,
                        )
                        .on_press(move |s: &mut State| s.travel_safe_toggle(id))
                    })),
            );
        }
        body = body
            .child(section("travel-safe-head", "Safe for travel", t))
            .child(list);
    } else if !tv.loaded && tv.problem.is_none() {
        body = body.child(label(
            "travel-loading",
            "Loading your vaults…",
            type_::BODY,
            t.text_secondary,
        ));
    }
    body = body.child(
        label(
            "travel-foot",
            "Turning it off brings the hidden vaults back.",
            type_::BODY,
            t.text_secondary,
        )
        .wrap(),
    );
    page("travel", "Travel mode", None, close, body, t)
}
