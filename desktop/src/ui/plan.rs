//! The plan's line over the vault: what still works after a plan has ended, the two rows behind its dots,
//! the editor's "Not saved" card, and the page shown when this device holds no copy of the account.
//! No logic here: every answer comes from `app::plan`, `app::downgrade` and `app::export`.

#[allow(unused_imports)]
use super::*;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// "19 February" or, in another year, "19 February 2027", on this computer's clock. The day and month are kept on one line.
pub(super) fn day_words(ms: i64, now_ms: i64) -> String {
    let here = |ms| super::history::civil(ms + crate::platform::local_offset_secs(ms) * 1000);
    let (y, m, d, _, _) = here(ms);
    let now_y = here(now_ms).0;
    let month = MONTHS[(m as usize).saturating_sub(1).min(11)];
    let mut s = format!("{d}\u{a0}{month}");
    if y != now_y {
        s += &format!(" {y}");
    }
    s
}

/// A small ring with an "i" in it, for a card that explains rather than warns.
fn info_icon(c: rune::Color) -> El {
    col()
        .w(16.0)
        .h(16.0)
        .center()
        .shrink()
        .radius(8.0)
        .border(1.5, c)
        .gap(1.5)
        .child(el().w(1.5).h(1.5).fill(c))
        .child(el().w(1.5).h(5.0).fill(c))
}

/// A cloud with a line through it: the vault stays on this device and nothing syncs.
fn i_frame(w: f32, h: f32) -> El {
    el().w(w).h(h).shrink()
}

fn i_stroke(x: f32, y: f32, w: f32, h: f32, rot: f32, c: rune::Color) -> El {
    el()
        .w(w)
        .h(h)
        .shrink()
        .radius(h / 2.0)
        .fill(c)
        .absolute(x, y)
        .rotate(rot)
}

fn i_outline(x: f32, y: f32, w: f32, h: f32, r: f32, c: rune::Color) -> El {
    el()
        .w(w)
        .h(h)
        .shrink()
        .absolute(x, y)
        .radius(r)
        .border(1.5, c)
}

const QUARTER: f32 = 0.785;

fn cloud_off_icon(c: rune::Color, bg: rune::Color) -> El {
    i_frame(16.0, 14.0)
        .child(i_outline(3.5, 1.5, 7.0, 7.0, 3.5, c))
        .child(
            el()
                .w(14.0)
                .h(7.5)
                .shrink()
                .radius(3.75)
                .border(1.5, c)
                .fill(bg)
                .absolute(1.0, 5.0),
        )
        .child(i_stroke(-1.5, 6.25, 19.0, 1.5, QUARTER, c))
}

/// The line's amber button, at the height of the line's dots.
fn small_primary(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(28.0)
        .px(12.0)
        .center()
        .radius(crate::tokens::radius::LG)
        .fill(t.accent)
        .hover(t.accent.alpha(0.9))
        .press(t.accent.alpha(0.8))
        .focusable(true)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::BUTTON,
            t.accent_text_on,
        ))
}

/// The line's white button, the same height.
fn small_outline(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(28.0)
        .px(12.0)
        .center()
        .radius(crate::tokens::radius::LG)
        .fill(t.paper)
        .border(1.0, t.card_border)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(label(&format!("{key}-label"), words, type_::BUTTON, t.text))
}

/// The dots button that opens the line's menu.
fn more_chip(t: &Theme) -> El {
    row()
        .key("plan-more")
        .role("button")
        .label("More")
        .w(28.0)
        .h(28.0)
        .center()
        .radius(crate::tokens::radius::LG)
        .fill(t.paper)
        .border(1.0, t.card_border)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(label("plan-more-label", "\u{2026}", type_::BUTTON, t.text))
}

/// A text-sized "Turn off" button inside a note.
fn turn_off(key: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label("Turn off")
        .h(22.0)
        .px(10.0)
        .center()
        .radius(crate::tokens::radius::CONTROL)
        .fill(t.paper)
        .border(1.0, t.card_border)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(label(
            &format!("{key}-label"),
            "Turn off",
            type_::BUTTON_SM,
            t.text,
        ))
}

/// The line over the vault when the plan has ended: what still works, and what to do. Nothing when the plan is
/// active.
pub(super) fn plan_line(s: &State, t: &Theme) -> El {
    if !s.plan_ended() {
        return el().h(0.0);
    }
    let offline = s.plan_offline();
    let title = if offline {
        format!("Works offline on {}", crate::platform::device_name())
    } else {
        "Read only".to_string()
    };
    let words = if offline {
        "Your plan has ended, so nothing syncs any more. Everything here stays.".to_string()
    } else {
        let mut w = "Your plan has ended. You can open, copy and fill everything, but not add or change.".to_string();
        if let Some(ms) = s.sync_ends_ms() {
            w += &format!(" Sync stops on {}.", day_words(ms, crate::app::now_ms()));
        }
        w
    };
    let icon = if offline {
        cloud_off_icon(t.icon_secondary, t.selection_row)
    } else {
        info_icon(t.icon_secondary)
    };
    let mut acts = row()
        .shrink()
        .items_center()
        .gap(8.0)
        .ml(14.0)
        .child(small_primary("plan-choose", "Choose a plan", t).on_press(|s: &mut State| s.open_plans()));
    if offline {
        acts = acts
            .child(small_outline("plan-export", "Export", t).on_press(|s: &mut State| s.open_export()))
            .child(more_chip(t).on_press(|s: &mut State| s.plan_menu()));
    }
    row()
        .key("plan-line")
        .w_full()
        .px(18.0)
        .py(10.0)
        .gap(10.0)
        .items_start()
        .fill(t.selection_row)
        .border_sides([0.0, 0.0, 0.5, 0.0], t.separator)
        .role("status")
        .child(row().shrink().mt(1.0).child(icon))
        .child(
            col()
                .w(0.0)
                .grow(1.0)
                .gap(2.0)
                .child(label("plan-line-title", &title, type_::HEAD, t.text).wrap())
                .child(label("plan-line-text", &words, type_::SEARCH, t.text_secondary).wrap()),
        )
        .child(acts)
}

/// One row of the line's menu.
fn menu_row(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(28.0)
        .px(12.0)
        .items_center()
        .radius(crate::tokens::radius::MD)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LIST_ITEM,
            t.text,
        ))
}

/// The two rows behind the line's dots, under the dots and flush with their right edge. Only offline, and only
/// while open.
pub(super) fn plan_menu(s: &State, t: &Theme) -> Option<El> {
    if !(s.plan.menu && s.plan_offline()) {
        return None;
    }
    let menu = col()
        .key("plan-menu")
        .w(200.0)
        .px(6.0)
        .py(6.0)
        .gap(1.0)
        .radius(crate::tokens::radius::LG)
        .fill(t.card)
        .border(0.5, t.separator)
        .shadow(12.0, 40.0, t.shadow_menu)
        .child(
            menu_row("plan-menu-check", "Check again", t)
                .fill(t.selection_row)
                .on_press(|s: &mut State| s.check_plan_again()),
        )
        .child(
            menu_row("plan-menu-offline", "Use without an account", t).on_press(|s: &mut State| {
                s.plan.menu = false;
                s.start_downgrade();
            }),
        )
        .anchored("plan-more", rune::Side::Bottom, rune::Align::End, 6.0)
        .anchored_round();
    Some(
        col()
            .key("plan-menu-layer")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .modal(true, |s: &mut State| s.plan.menu = false)
            .on_press(|s: &mut State| s.plan.menu = false)
            .child(menu),
    )
}

/// The editor's card when Save was refused because the plan has ended: what was typed is still here.
pub(super) fn not_saved(t: &Theme) -> El {
    row()
        .key("edit-not-saved")
        .role("alert")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .radius(crate::tokens::radius::LG)
        .fill(t.selection_row)
        .child(info_icon(t.icon_secondary))
        .child(
            col()
                .w(0.0)
                .grow(1.0)
                .gap(2.0)
                .child(label("edit-not-saved-title", "Not saved", type_::HEAD, t.text))
                .child(
                    label(
                        "edit-not-saved-text",
                        crate::app::SAVE_REFUSED,
                        type_::SEARCH,
                        t.text_secondary,
                    )
                    .wrap(),
                ),
        )
        .child(
            row()
                .shrink()
                .ml(14.0)
                .child(
                    small_outline("edit-not-saved-plan", "Choose a plan", t)
                        .on_press(|s: &mut State| s.open_plans()),
                ),
        )
}

/// The page when the plan has ended and this device has no copy of the account's vaults: choose a plan, or get
/// one copy.
pub(super) fn no_copy(s: &State, t: &Theme) -> El {
    let mut body = col()
        .gap(12.0)
        .child(
            label(
                "nocopy-title",
                &format!("Nothing on {} yet", crate::platform::device_name()),
                H1,
                t.text,
            )
            .wrap(),
        )
        .child(
            label(
                "nocopy-lede",
                "Your plan has ended, so Pass no longer syncs. Choose a plan, or get one copy of your vaults.",
                type_::BODY,
                t.text_secondary,
            )
            .wrap(),
        );
    if s.travel.on {
        body = body.child(
            row()
                .key("nocopy-travel")
                .w_full()
                .px(12.0)
                .py(8.0)
                .pr(8.0)
                .gap(10.0)
                .items_center()
                .radius(crate::tokens::radius::LG)
                .fill(t.selection_row)
                .child(super::list::icon(super::list::Ic::Travel, t.icon_secondary))
                .child(
                    label(
                        "nocopy-travel-text",
                        "Travel mode is on, so some vaults are hidden.",
                        type_::BODY,
                        t.text,
                    )
                    .wrap()
                    .grow(1.0),
                )
                .child(turn_off("nocopy-travel-off", t).on_press(|s: &mut State| s.open_travel())),
        );
    }
    body = body.child(problem(s, t));
    if s.plan.asking_copy {
        body = body.child(input_submit(
            "nocopy-password",
            "Password",
            "Your Beebeeb password",
            &s.plan.password,
            t,
            |s: &mut State| &mut s.plan.password,
            |s: &mut State, _| s.get_copy(),
        ));
    }
    let copy = (if s.plan.asking_copy {
        primary(
            "nocopy-copy",
            if s.busy {
                "Getting a copy\u{2026}"
            } else {
                "Get a copy"
            },
            t,
        )
    } else {
        outline("nocopy-copy", "Get a copy", t)
    })
    .w_full()
    .on_press(|s: &mut State| {
        if s.plan.asking_copy {
            s.get_copy();
        } else {
            s.ask_copy();
        }
    });
    let sign_out = row()
        .key("nocopy-signout")
        .role("button")
        .label("Sign out")
        .h(32.0)
        .w_full()
        .center()
        .radius(crate::tokens::radius::LG)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(label("nocopy-signout-label", "Sign out", type_::BUTTON, t.text))
        .on_press(|s: &mut State| s.ask(crate::app::account::Confirm::ThisApp));
    let body = body.child(
        col()
            .w_full()
            .gap(6.0)
            .mt(8.0)
            .child(
                // Under a question it is the quiet button: only the question has a coloured one.
                (if s.acct.confirm.is_some() {
                    outline("nocopy-choose", "Choose a plan", t)
                } else {
                    primary("nocopy-choose", "Choose a plan", t)
                })
                .w_full()
                .on_press(|s: &mut State| s.open_plans()),
            )
            .child(copy)
            .child(sign_out),
    );
    super::auth::auth_card(t, body)
}
