//! The send area of the screens: the Send links list (PM-23c), the new-link form (PM-23) and the link ready to
//! copy (PM-23b). No logic here: times, counts and wording come from `flow::send`.

use super::share::{dialog, pill, seg};
#[allow(unused_imports)]
use super::*;
use crate::app::send::Mode;
use crate::flow::send::{self as fsend, EXPIRES, VIEWS};

fn note(s: &State, t: &Theme) -> El {
    match &s.send.problem {
        Some(words) => label(
            "send-problem",
            words,
            type_::STATUS,
            crate::tokens::red_text(t.dark),
        )
        .wrap(),
        None => el().h(0.0),
    }
}

pub(super) fn view(s: &State, t: &Theme) -> El {
    match s.send.mode {
        Mode::List => list(s, t),
        Mode::Form => form(s, t),
        Mode::Ready => ready(s, t),
    }
}

fn list(s: &State, t: &Theme) -> El {
    let now = crate::app::now_ms() / 1000;
    let mut c = col()
        .gap(12.0)
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(
                    col()
                        .child(label("send-title", "Send links", H1, t.text))
                        .child(label(
                            "send-lede",
                            "One-time links for a secret you want to hand over.",
                            type_::BODY,
                            t.text_secondary,
                        )),
                )
                .child(spacer())
                .children((!s.plan_ended()).then(|| {
                    primary("send-new", "New Send link", t).on_press(|s: &mut State| s.new_send())
                }))
                .child(outline("send-close", "Close", t).on_press(|s: &mut State| s.close_send())),
        )
        .child(note(s, t));
    let Some(all) = &s.send.list else {
        return col()
            .w_full()
            .h_full()
            .px(24.0)
            .py(20.0)
            // With a problem the red line above says it; nothing is being looked for any more.
            .child(
                c.children(
                    s.send
                        .problem
                        .is_none()
                        .then(|| label("send-wait", "Looking…", type_::BODY, t.text_secondary)),
                ),
            );
    };
    let (active, finished) = fsend::split(all, now);
    if all.is_empty() {
        c = c.child(label(
            "send-empty",
            "No Send links yet.",
            type_::BODY,
            t.text_secondary,
        ));
    }
    if !active.is_empty() {
        c = c.child(label(
            "send-active",
            "Active",
            type_::SECTION_LABEL,
            t.text_secondary,
        ));
        let mut card = col()
            .w(600.0)
            .fill(t.paper)
            .border(1.0, t.card_border)
            .radius(8.0);
        for (i, info) in active.iter().enumerate() {
            let id = info.id.clone();
            card = card.child(
                row()
                    .key(format!("send-a-{i}"))
                    .items_center()
                    .gap(8.0)
                    .px(10.0)
                    .py(8.0)
                    .child(
                        col()
                            .child(label(
                                &format!("send-a-{i}-name"),
                                if info.has_password {
                                    "Send link (password)"
                                } else {
                                    "Send link"
                                },
                                type_::LIST_ITEM,
                                t.text,
                            ))
                            .child(label(
                                &format!("send-a-{i}-sub"),
                                &fsend::detail_line(info, now),
                                type_::BODY_SM,
                                t.text_secondary,
                            )),
                    )
                    .child(spacer())
                    .child(
                        outline(&format!("send-a-{i}-revoke"), "Revoke", t)
                            .on_press(move |s: &mut State| s.revoke_send(id.clone())),
                    ),
            );
        }
        c = c.child(card);
    }
    if !finished.is_empty() {
        c = c.child(label(
            "send-finished",
            "Finished",
            type_::SECTION_LABEL,
            t.text_secondary,
        ));
        let mut card = col()
            .w(600.0)
            .fill(t.paper)
            .border(1.0, t.card_border)
            .radius(8.0);
        for (i, info) in finished.iter().enumerate() {
            card = card.child(
                row()
                    .key(format!("send-f-{i}"))
                    .items_center()
                    .gap(8.0)
                    .px(10.0)
                    .py(8.0)
                    .child(
                        col()
                            .child(label(
                                &format!("send-f-{i}-name"),
                                "Send link",
                                type_::LIST_ITEM,
                                t.text,
                            ))
                            .child(label(
                                &format!("send-f-{i}-sub"),
                                &fsend::detail_line(info, now),
                                type_::BODY_SM,
                                t.text_secondary,
                            )),
                    )
                    .child(spacer())
                    .child(pill(
                        &format!("send-f-{i}-state"),
                        fsend::finished_word(info),
                        t,
                    )),
            );
        }
        c = c.child(card);
    }
    col()
        .w_full()
        .h_full()
        .px(24.0)
        .py(20.0)
        .child(c.child(label(
            "send-foot",
            "Revoke a link before it is opened and it stops working at once.",
            type_::BODY_SM,
            t.text_tertiary,
        )))
}

fn form(s: &State, t: &Theme) -> El {
    let sd = &s.send;
    let title = sd
        .target
        .as_ref()
        .map_or("this item", |(_, _, n)| n.as_str());
    let mut expires = row().gap(2.0);
    for (i, (words, _)) in EXPIRES.iter().enumerate() {
        expires = expires.child(
            seg(&format!("send-exp-{i}"), words, sd.expires == i, t)
                .on_press(move |s: &mut State| s.send_expires(i)),
        );
    }
    let mut views = row().gap(2.0);
    for (i, (words, _)) in VIEWS.iter().enumerate() {
        views = views.child(
            seg(&format!("send-views-{i}"), words, sd.views == i, t)
                .on_press(move |s: &mut State| s.send_views(i)),
        );
    }
    let mut body = col()
        .gap(12.0)
        .child(label(
            "send-what-name",
            "Item to send",
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(label("send-what", title, type_::LIST_ITEM, t.text))
        .child(
            row()
                .items_center()
                .child(label(
                    "send-expires-label",
                    "Expires after",
                    type_::LIST_ITEM,
                    t.text,
                ))
                .child(spacer())
                .child(expires),
        )
        .child(
            row()
                .items_center()
                .child(label(
                    "send-views-label",
                    "Opens at most",
                    type_::LIST_ITEM,
                    t.text,
                ))
                .child(spacer())
                .child(views),
        )
        .child(
            row()
                .items_center()
                .child(
                    col()
                        .child(label(
                            "send-pw-label",
                            "Ask for a password",
                            type_::LIST_ITEM,
                            t.text,
                        ))
                        .child(label(
                            "send-pw-sub",
                            "The recipient needs it as well as the link",
                            type_::BODY_SM,
                            t.text_secondary,
                        )),
                )
                .child(spacer())
                .child(
                    seg(
                        "send-pw",
                        if sd.ask_password { "On" } else { "Off" },
                        sd.ask_password,
                        t,
                    )
                    .on_press(|s: &mut State| s.send_toggle_password()),
                ),
        );
    if sd.ask_password {
        body = body.child(input_submit(
            "send-password",
            "Password for the link",
            "At least something you can tell them",
            &sd.password,
            t,
            |s: &mut State| &mut s.send.password,
            |s: &mut State, _| s.create_send(),
        ));
    }
    body = body
        .child(label("send-trust", "The key is in the part of the link after #. It never reaches Beebeeb, so Beebeeb can't read what you send.", type_::BODY, t.text_secondary).wrap())
        .child(note(s, t))
        .child(
            row()
                .gap(8.0)
                .child(outline("send-cancel", "Cancel", t).on_press(|s: &mut State| s.send_cancel_form()))
                .child(spacer())
                .child(primary("send-create", if s.busy { "Creating…" } else { "Create link" }, t).on_press(|s: &mut State| s.create_send())),
        );
    dialog("New Send link", el().h(0.0), body, t)
}

fn ready(s: &State, t: &Theme) -> El {
    let Some(made) = &s.send.created else {
        return dialog("Send link", el().h(0.0), el(), t);
    };
    let url = made.url.clone();
    let body = col()
        .gap(12.0)
        .child(label("send-made", &s.send.created_words, type_::BODY_SEMI, t.text).wrap())
        .child(label(
            "send-link-name",
            "Send link",
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(
            row().px(10.0).py(8.0).radius(6.0).fill(t.field).child(
                label(
                    "send-link",
                    fsend::shown_link(&made.url),
                    type_::META_MONO,
                    t.text,
                )
                .wrap(),
            ),
        )
        .child(label(
            "send-made-note",
            "It disappears after it is opened or runs out of time.",
            type_::BODY_SM,
            t.text_secondary,
        ))
        .child(
            row()
                .gap(8.0)
                .child(outline("send-done", "Done", t).on_press(|s: &mut State| s.send_done()))
                .child(spacer())
                .child(
                    primary("send-copy", "Copy link", t)
                        .on_press_tx(move |_s: &mut State, tx| copy_secret(tx, url.clone())),
                ),
        );
    dialog("Send link", el().h(0.0), body, t)
}
