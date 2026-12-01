//! "Go offline": the plan, a new vault password, the copy, the verified report with the optional delete.
//! No logic here: every answer comes from `app::downgrade` and `flow::downgrade`.

#[allow(unused_imports)]
use super::*;
use crate::app::{DELETE_WORD, DownStep};

pub(super) fn view(s: &State, t: &Theme) -> El {
    let body = match s.downgrade.step {
        DownStep::Plan => plan(s, t),
        DownStep::Password => password(s, t),
        DownStep::Running => running(s, t),
        DownStep::Verified => verified(s, t),
    };
    super::auth::auth_card(t, body)
}

fn title(key: &str, words: &str, t: &Theme) -> El {
    label(key, words, H1, t.text).wrap()
}

fn lede(key: &str, words: &str, t: &Theme) -> El {
    label(key, words, type_::BODY, t.text_secondary).wrap()
}

fn off(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(32.0)
        .px(16.0)
        .center()
        .radius(6.0)
        .fill(t.hover)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LABEL,
            t.text_tertiary,
        ))
}

fn cancel(t: &Theme) -> El {
    outline("down-cancel", "Cancel", t).on_press(|s: &mut State| s.close_downgrade())
}

fn counts(v: &beebeeb_pass::upgrade::PlanVault) -> String {
    let mut out = format!("{} item{}", v.items, if v.items == 1 { "" } else { "s" });
    if v.attachments > 0 {
        out += &format!(
            ", {} attachment{}",
            v.attachments,
            if v.attachments == 1 { "" } else { "s" }
        );
    }
    out
}

fn plan(s: &State, t: &Theme) -> El {
    let mut c = col()
        .gap(12.0)
        .child(title("down-title", "Go offline", t))
        .child(lede(
            "down-lede",
            "Copy your vaults to this computer. Pass signs out of your account here and opens the copy without a network.",
            t,
        ));
    match &s.downgrade.plan {
        None if s.problem.is_none() => {
            c = c.child(lede("down-loading", "Checking your vaults…", t));
        }
        None => {}
        Some(p) => {
            for (i, v) in p.vaults.iter().enumerate() {
                c = c.child(
                    col()
                        .key(format!("down-vault-{i}"))
                        .gap(2.0)
                        .child(label(
                            &format!("down-vault-{i}-name"),
                            &v.name,
                            type_::BODY_SEMI,
                            t.text,
                        ))
                        .child(label(
                            &format!("down-vault-{i}-count"),
                            &counts(v),
                            type_::CAPTION,
                            t.text_secondary,
                        )),
                );
            }
            let dropped: usize = p.vaults.iter().map(|v| v.history_dropped).sum();
            if dropped > 0 {
                c = c.child(lede(
                    "down-history",
                    &format!("Older versions of items ({dropped}) are not copied."),
                    t,
                ));
            }
            if !p.skipped_shared.is_empty() {
                c = c.child(label(
                    "down-shared-title",
                    "Vaults shared with you are not copied",
                    type_::BODY_SEMI,
                    t.text,
                ));
                for (i, (_, name)) in p.skipped_shared.iter().enumerate() {
                    c = c.child(label(
                        &format!("down-shared-{i}"),
                        name,
                        type_::CAPTION,
                        t.text_secondary,
                    ));
                }
            }
        }
    }
    let ready = s.downgrade.plan.is_some() && !s.busy;
    c.child(problem(s, t))
        .child(if ready {
            primary("down-continue", "Continue", t)
                .on_press(|s: &mut State| s.downgrade_plan_next())
        } else {
            off("down-continue", "Continue", t)
        })
        .child(cancel(t))
}

fn password(s: &State, t: &Theme) -> El {
    let u = &s.downgrade;
    let ok = u.password_ok() && !s.busy;
    let hint = if u.password.text.is_empty() {
        String::new()
    } else {
        u.password_hint()
    };
    col()
        .gap(12.0)
        .child(title("down-title", "Choose a vault password", t))
        .child(lede(
            "down-lede",
            "It unlocks the offline vault on this computer. Beebeeb can't reset it. It can differ from your account password.",
            t,
        ))
        .child(input(
            "down-password",
            "Password",
            "At least 10 characters",
            &u.password,
            t,
            |s: &mut State| &mut s.downgrade.password,
        ))
        .child(input_submit(
            "down-confirm",
            "Confirm password",
            "Type it again",
            &u.confirm,
            t,
            |s: &mut State| &mut s.downgrade.confirm,
            |s: &mut State, _| s.downgrade_start(),
        ))
        .child(label("down-hint", &hint, type_::STATUS, t.text_secondary).wrap())
        .child(problem(s, t))
        .child(if ok {
            primary("down-start", "Copy my vaults", t).on_press(|s: &mut State| s.downgrade_start())
        } else {
            off("down-start", "Copy my vaults", t)
        })
        .child(cancel(t))
}

fn running(s: &State, t: &Theme) -> El {
    let f = s.downgrade.fraction().clamp(0.0, 1.0);
    let bar = row()
        .key("down-progress")
        .w_full()
        .h(6.0)
        .radius(3.0)
        .fill(t.hover)
        .child(el().w(340.0 * f).h(6.0).radius(3.0).fill(t.accent));
    col()
        .gap(12.0)
        .child(title("down-title", "Copying your vaults", t))
        .child(lede(
            "down-lede",
            "Every item is copied and checked. Your account is not changed.",
            t,
        ))
        .child(bar)
        .child(label(
            "down-percent",
            &format!("{}%", (f * 100.0) as u32),
            type_::CAPTION,
            t.text_secondary,
        ))
}

fn verified(s: &State, t: &Theme) -> El {
    let u = &s.downgrade;
    let (items, atts) = u
        .copied
        .as_ref()
        .map_or((0, 0), |c| (c.report.items_ok, c.report.attachments_ok));
    let mut c = col()
        .gap(12.0)
        .child(title("down-title", "Copied and checked", t))
        .child(lede(
            "down-lede",
            &format!(
                "{items} item{} and {atts} attachment{} are on this computer, byte for byte. Next, Pass signs out of your account here and opens the copy.",
                if items == 1 { "" } else { "s" },
                if atts == 1 { "" } else { "s" },
            ),
            t,
        ))
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(
                    super::travel::toggle(
                        "down-delete",
                        "Delete these vaults from your Beebeeb account",
                        u.delete,
                        t,
                    )
                    .on_press(|s: &mut State| s.downgrade_toggle_delete()),
                )
                .child(
                    label(
                        "down-delete-label",
                        "Delete these vaults from your Beebeeb account",
                        type_::BODY,
                        t.text,
                    )
                    .wrap(),
                ),
        );
    if u.delete {
        c = c
            .child(lede(
                "down-delete-warn",
                "This removes the vaults and their items from your account. It can't be undone. Your offline copy stays.",
                t,
            ))
            .child(input_submit(
                "down-typed",
                &format!("Type {DELETE_WORD} to confirm"),
                DELETE_WORD,
                &u.typed,
                t,
                |s: &mut State| &mut s.downgrade.typed,
                |s: &mut State, _| s.downgrade_finish(),
            ));
    }
    let ok = u.finish_ok() && !s.busy;
    c.child(problem(s, t))
        .child(if ok {
            primary("down-finish", "Go offline", t).on_press(|s: &mut State| s.downgrade_finish())
        } else {
            off(
                "down-finish",
                if s.busy {
                    "Going offline…"
                } else {
                    "Go offline"
                },
                t,
            )
        })
        .child(cancel(t))
}
