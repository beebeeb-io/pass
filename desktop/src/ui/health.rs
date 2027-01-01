//! The health area of the screens: the summary with breach check (PM-25) and a kind's items (PM-25b).
//! No logic here: every answer comes from `app::health` and `flow::health`.

use super::travel::{callout, card, page, section, toggle};
#[allow(unused_imports)]
use super::*;
use crate::flow::emergency::date_words;
use crate::flow::health::{Kind, flagged, score, to_look, verdict};

pub(super) fn view(s: &State, t: &Theme) -> El {
    match s.health.detail {
        Some(kind) => detail(s, kind, t),
        None => summary(s, t),
    }
}

fn close(t: &Theme) -> El {
    outline("health-close", "Close", t).on_press(|s: &mut State| s.close_health())
}

fn count_row(key: &str, kind: Kind, n: usize, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(format!("{}: {n}", kind.title()))
        .items_center()
        .gap(10.0)
        .px(10.0)
        .py(9.0)
        .hover(t.hover)
        .focusable(true)
        .child(label(
            &format!("{key}-name"),
            kind.title(),
            type_::LIST_ITEM,
            t.text,
        ))
        .child(spacer())
        .child(label(
            &format!("{key}-count"),
            &n.to_string(),
            type_::BODY,
            t.text_secondary,
        ))
        .on_press(move |s: &mut State| s.health_show(Some(kind)))
}

fn summary(s: &State, t: &Theme) -> El {
    let h = &s.health;
    let local = s.is_local();
    let running = h.running;
    let busy = running.is_some();
    let mut body = col().gap(12.0);
    match &h.report {
        Some(r) => {
            let pct = score(r, h.total);
            let ring = row()
                .w(64.0)
                .h(64.0)
                .center()
                .radius(32.0)
                .border(6.0, t.accent)
                .child(label(
                    "health-score",
                    &format!("{pct}%"),
                    type_::BADGE,
                    t.text,
                ));
            let look = to_look(r);
            let mut words = col()
                .child(label("health-verdict", verdict(pct), type_::HEAD, t.text));
            if look > 0 {
                words = words.child(label(
                    "health-to-look",
                    &format!("{look} to look at"),
                    type_::BODY,
                    t.text_secondary,
                ));
            }
            body = body.child(
                row().items_center().gap(14.0).child(ring).child(
                    words.child(label(
                        "health-when",
                        &format!("Checked on this device on {}", date_words(h.at_ms, true)),
                        type_::BODY,
                        t.text_secondary,
                    )),
                ),
            );
            let mut fix = card(t);
            let kinds: &[Kind] = if local { &Kind::LOCAL } else { &Kind::TO_FIX };
            for (i, kind) in kinds.iter().copied().enumerate() {
                let n = if kind == Kind::Reused {
                    r.reused.len()
                } else {
                    flagged(r, kind).len()
                };
                if i > 0 {
                    fix = fix.child(el().h(1.0).fill(t.separator));
                }
                fix = fix.child(count_row(&format!("health-{i}"), kind, n, t));
            }
            body = body
                .child(section("health-fix-head", "To fix", t))
                .child(fix);
            if h.breach_on && !local {
                if running.is_some() {
                    body = body
                        .child(section("health-breach-head", "Breaches", t))
                        .child(
                            card(t)
                                .child(breach_head(
                                    "Checking for breaches…",
                                    "The lists above are ready.",
                                    false,
                                    t,
                                ))
                                .child(breach_switch(s, t)),
                        );
                } else {
                    let n = r.breached.len();
                    // Without this a check that stopped halfway would read as "nothing found".
                    let cut = r.breach_unavailable;
                    let (title, sub) = if n == 0 && cut {
                        (
                            "The breach check didn't finish".to_string(),
                            "Not every password was checked. Check again later.".to_string(),
                        )
                    } else if n == 0 {
                        (
                            "No passwords found in breaches".to_string(),
                            format!("Last checked {}", date_words(h.at_ms, true)),
                        )
                    } else {
                        (
                            format!(
                                "{n} {} found in breaches",
                                if n == 1 { "password" } else { "passwords" }
                            ),
                            if cut {
                                "Change them now. Not every password was checked."
                            } else {
                                "Change them now"
                            }
                            .to_string(),
                        )
                    };
                    body = body
                        .child(section("health-breach-head", "Breaches", t))
                        .child(
                            card(t)
                                .child(breach_head(&title, &sub, n > 0, t))
                                .child(breach_switch(s, t)),
                        );
                    if n > 0 {
                        body = body.child(card(t).child(count_row(
                            "health-breached",
                            Kind::Breached,
                            n,
                            t,
                        )));
                    }
                }
            }
        }
        None => {
            let words = if !busy && !h.breach_on && !local {
                &format!(
                    "Turn on Check for breaches to check this vault. Only a short hash prefix of each password leaves {}.",
                    crate::platform::device_name()
                )
            } else if h.problem.is_some() {
                ""
            } else {
                "Checking your vault on this device…"
            };
            body = body.child(label("health-wait", words, type_::BODY, t.text_secondary).wrap());
        }
    }
    if !local && (h.report.is_none() || !h.breach_on) {
        body = body.child(card(t).child(breach_switch(s, t)));
    }
    if let Some(words) = &h.problem {
        body = body.child(
            label(
                "health-problem",
                words,
                type_::STATUS,
                crate::tokens::red_text(t.dark),
            )
            .wrap(),
        );
    }
    let foot = if local {
        "Checks run on this device. Nothing leaves it. Breach checks need sync."
    } else {
        "Checks run on this device. Only a short hash prefix is sent to look up a breach list, never a password."
    };
    let rerun = outline(
        "health-rerun",
        if busy { "Checking…" } else { "Check again" },
        t,
    );
    let rerun = if busy {
        rerun.disabled(true).opacity(0.5)
    } else {
        rerun.on_press(|s: &mut State| s.health_run())
    };
    body = body
        .child(label("health-foot", foot, type_::BODY, t.text_secondary).wrap())
        .child(rerun);
    page(
        "health",
        "Health",
        Some("Checked on this device."),
        close(t),
        body,
        t,
    )
}

fn breach_head(title: &str, sub: &str, bad: bool, t: &Theme) -> El {
    row().items_center().gap(10.0).px(10.0).py(8.0).child(
        col()
            .child(label(
                "health-breach-title",
                title,
                type_::LIST_ITEM,
                if bad {
                    crate::tokens::red_text(t.dark)
                } else {
                    t.text
                },
            ))
            .child(label(
                "health-breach-sub",
                sub,
                type_::BODY,
                t.text_secondary,
            )),
    )
}

fn breach_switch(s: &State, t: &Theme) -> El {
    row()
        .items_center()
        .px(10.0)
        .py(9.0)
        .child(label(
            "health-breach-switch-name",
            "Check for breaches",
            type_::LIST_ITEM,
            t.text,
        ))
        .child(spacer())
        .child(
            toggle(
                "health-breach-switch",
                "Check for breaches",
                s.health.breach_on,
                t,
            )
            .on_press(|s: &mut State| s.health_breach_toggle()),
        )
}

fn detail(s: &State, kind: Kind, t: &Theme) -> El {
    let items = s.health_items(kind);
    let sub = "Checked on this device.";
    let mut body = col().gap(12.0).child(callout(
        "detail-banner",
        kind.title(),
        &kind.explain(items.len()),
        t.field,
        t,
    ));
    if items.is_empty() {
        body = body.child(label(
            "detail-empty",
            "Nothing to show.",
            type_::BODY,
            t.text_secondary,
        ));
    } else {
        let mut c = card(t);
        for (n, (i, _, title)) in items.iter().enumerate() {
            let i = *i;
            if n > 0 {
                c = c.child(el().h(1.0).fill(t.separator));
            }
            let sub = s
                .open
                .as_ref()
                .and_then(|o| o.items.get(i))
                .map(|(_, it)| subtitle(it))
                .unwrap_or_default();
            c = c.child(
                row()
                    .key(format!("detail-{n}"))
                    .items_center()
                    .gap(10.0)
                    .px(10.0)
                    .py(8.0)
                    .child(avatar(&format!("detail-{n}-icon"), title, 28.0, t))
                    .child(
                        col()
                            .grow(1.0)
                            .child(label(
                                &format!("detail-{n}-title"),
                                title,
                                type_::LIST_ITEM,
                                t.text,
                            ))
                            .child(label(
                                &format!("detail-{n}-sub"),
                                &sub,
                                type_::META_MONO,
                                t.text_secondary,
                            )),
                    )
                    .children((!s.plan_ended()).then(|| {
                        outline(&format!("detail-{n}-change"), "Change", t)
                            .on_press(move |s: &mut State| s.health_change(i))
                    })),
            );
        }
        body = body.child(c);
    }
    if matches!(kind, Kind::Weak | Kind::Reused | Kind::Old | Kind::Breached) && !items.is_empty() {
        body = body.child(
            primary("detail-generate", "Generate new passwords", t)
                .on_press(|s: &mut State| s.health_generate()),
        );
    }
    body =
        body.child(outline("detail-back", "Back", t).on_press(|s: &mut State| s.health_show(None)));
    page("health", kind.title(), Some(sub), close(t), body, t)
}
