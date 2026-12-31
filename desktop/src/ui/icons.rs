//! The icons of the web vault (`ui/src/app/dom.ts`), drawn by Rune's SVG icon renderer.
#![allow(dead_code)]

use rune::El;

macro_rules! path {
    ($d:literal) => {
        concat!(
            r#"<path d=""#,
            $d,
            r#"" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
        )
    };
}

macro_rules! circle {
    ($cx:literal, $cy:literal, $r:literal) => {
        concat!(
            r#"<circle cx=""#,
            $cx,
            r#"" cy=""#,
            $cy,
            r#"" r=""#,
            $r,
            r#"" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
        )
    };
}

macro_rules! rect {
    ($x:literal, $y:literal, $w:literal, $h:literal, $rx:literal) => {
        concat!(
            r#"<rect x=""#,
            $x,
            r#"" y=""#,
            $y,
            r#"" width=""#,
            $w,
            r#"" height=""#,
            $h,
            r#"" rx=""#,
            $rx,
            r#"" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
        )
    };
}

macro_rules! icon {
    ($name:literal, $($body:expr),+ $(,)?) => {
        rune::Icon {
            name: $name,
            view: 24.0,
            body: concat!($($body),+),
        }
    };
}

pub static ALL: rune::Icon = icon!("all", circle!("8", "15", "3.5"), path!("m10.5 12.5 8-8M15.5 7.5l2 2"));

/// The lock: Logins and the lock button (PM-03).
pub static LOGIN: rune::Icon = icon!(
    "login",
    rect!("5", "10.5", "14", "9.5", "2.5"),
    path!("M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5")
);

pub static NOTE: rune::Icon = icon!(
    "note",
    path!("M6 3.5h8l4 4V20a.5.5 0 0 1-.5.5h-11A.5.5 0 0 1 6 20Z"),
    path!("M14 3.5v4h4M9 12h6M9 15.5h6")
);

/// The prompt: Servers in the side column and on a tile (PM-03).
pub static SERVER: rune::Icon = icon!("server", path!("m5 8 4 4-4 4M11 17h8"));

pub static CARD: rune::Icon = icon!(
    "card",
    rect!("3", "5.5", "18", "13", "2.5"),
    path!("M3 10h18M7 15h3")
);

pub static IDENTITY: rune::Icon = icon!(
    "identity",
    rect!("3", "5", "18", "14", "2.5"),
    circle!("9", "11", "2"),
    path!("M6 16c.6-1.4 1.8-2 3-2s2.4.6 3 2M14.5 10h4M14.5 13.5h3")
);

pub static PASSKEY: rune::Icon = icon!(
    "passkey",
    circle!("9.5", "8", "3.5"),
    path!("M3.5 19.5c.7-3.3 3.1-5 6-5 .9 0 1.8.2 2.6.5"),
    circle!("17", "13.5", "2.5"),
    path!("M17 16v5l1.6-1.4")
);

pub static STAR: rune::Icon = icon!(
    "star",
    path!("m12 3.8 2.5 5.1 5.6.8-4 3.9.9 5.6-5-2.6-5 2.6.9-5.6-4-3.9 5.6-.8Z")
);

pub static ARCHIVE: rune::Icon = icon!(
    "archive",
    rect!("3.5", "5", "17", "4", "1.5"),
    path!("M5 9v9.5h14V9M10 13h4")
);

pub static TRASH: rune::Icon = icon!(
    "trash",
    path!("M4 7h16M10 11v6M14 11v6M6 7l1 12.5h10L18 7M9 7V4.5h6V7")
);

pub static TAG: rune::Icon = icon!(
    "tag",
    path!("M9 4 7.5 20M16.5 4 15 20M4.5 9h15.5M4 15h15.5")
);

pub static GENERATOR: rune::Icon = icon!(
    "generator",
    path!("M4 12a8 8 0 0 1 13.7-5.6L20 8.5M20 4v4.5h-4.5M20 12a8 8 0 0 1-13.7 5.6L4 15.5M4 20v-4.5h4.5")
);

pub static IMPORT: rune::Icon = icon!(
    "import",
    path!("M12 4v11M7.5 10.5 12 15l4.5-4.5M5 19.5h14")
);

pub static EXPORT: rune::Icon = icon!(
    "export",
    path!("M12 16V5M7.5 9.5 12 5l4.5 4.5M5 19.5h14")
);

pub static SEND: rune::Icon = icon!(
    "send",
    path!("M20 4 10 14M20 4l-6 16-4-6-6-4Z")
);

pub static SHARED: rune::Icon = icon!(
    "shared",
    circle!("9", "9", "3"),
    path!("M3.5 19c.6-3 3-4.5 5.5-4.5s4.9 1.5 5.5 4.5M16 6.5a3 3 0 0 1 0 5.5M18.5 15c1.4.6 2.3 1.8 2.5 4")
);

pub static HEALTH: rune::Icon = icon!(
    "health",
    path!("M12 19s-7-4.3-7-9.5A4 4 0 0 1 12 8a4 4 0 0 1 7 1.5C19 14.7 12 19 12 19Z")
);

/// The person with the key, as PM-03 draws Emergency access.
pub static EMERGENCY: rune::Icon = icon!("emergency", circle!("9.5", "8", "3.5"), path!("M3.5 19.5c.7-3.3 3.1-5 6-5 .9 0 1.8.2 2.6.5"), circle!("17", "13.5", "2.5"), path!("M17 16v5l1.6-1.4"));

pub static TRAVEL: rune::Icon = icon!(
    "travel",
    path!("M3 13.5 21 5l-4.5 15-4.2-5.2L9 18l.5-4.5Z")
);

pub static GEAR: rune::Icon = icon!(
    "gear",
    path!("M9.83 5.14L10.36 2.64L13.64 2.64L14.17 5.14L15.32 5.61L17.46 4.22L19.78 6.54L18.39 8.68L18.86 9.83L21.36 10.36L21.36 13.64L18.86 14.17L18.39 15.32L19.78 17.46L17.46 19.78L15.32 18.39L14.17 18.86L13.64 21.36L10.36 21.36L9.83 18.86L8.68 18.39L6.54 19.78L4.22 17.46L5.61 15.32L5.14 14.17L2.64 13.64L2.64 10.36L5.14 9.83L5.61 8.68L4.22 6.54L6.54 4.22L8.68 5.61Z"),
    circle!("12", "12", "2.8")
);

pub static SEARCH: rune::Icon = icon!(
    "search",
    circle!("11", "11", "6.5"),
    path!("m16 16 4.5 4.5")
);

pub static PEOPLE: rune::Icon = icon!(
    "people",
    circle!("9", "9", "3"),
    path!("M3.5 19c.6-3 3-4.5 5.5-4.5s4.9 1.5 5.5 4.5M16 6.5a3 3 0 0 1 0 5.5M18.5 15c1.4.6 2.3 1.8 2.5 4")
);

pub static PERSON: rune::Icon = icon!(
    "person",
    circle!("12", "8.5", "3.5"),
    path!("M5 20c.8-3.6 3.5-5.5 7-5.5s6.2 1.9 7 5.5")
);

pub static GLOBE: rune::Icon = icon!(
    "globe",
    circle!("12", "12", "8.5"),
    path!("M3.5 12h17M12 3.5a13 13 0 0 1 0 17M12 3.5a13 13 0 0 0 0 17")
);

pub static SIGN_OUT: rune::Icon = icon!(
    "sign-out",
    path!("M10 4H6.5A1.5 1.5 0 0 0 5 5.5v13A1.5 1.5 0 0 0 6.5 20H10M15 8l4 4-4 4M19 12H9.5")
);

pub static LOCK: rune::Icon = icon!(
    "lock",
    rect!("5", "10.5", "14", "9.5", "2.5"),
    path!("M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5")
);

pub static COPY: rune::Icon = icon!(
    "copy",
    rect!("9", "9", "11", "11", "2.5"),
    path!("M5 15V6.5A2.5 2.5 0 0 1 7.5 4H15")
);

pub static EYE: rune::Icon = icon!(
    "eye",
    path!("M2 12s3.6-6.5 10-6.5S22 12 22 12s-3.6 6.5-10 6.5S2 12 2 12Z"),
    circle!("12", "12", "3")
);

pub static EYE_OFF: rune::Icon = icon!(
    "eye-off",
    path!("M3 3l18 18"),
    path!("M10.6 5.7A10 10 0 0 1 12 5.5c6.4 0 10 6.5 10 6.5a17 17 0 0 1-3.2 3.9M6.4 7.4A16.5 16.5 0 0 0 2 12s3.6 6.5 10 6.5a9.6 9.6 0 0 0 4-.9"),
    path!("M9.9 9.9a3 3 0 0 0 4.2 4.2")
);

pub static LINK: rune::Icon = icon!(
    "link",
    path!("M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3A4 4 0 0 0 11 18.7l1-1")
);

pub static MAIL: rune::Icon = icon!(
    "mail",
    rect!("3", "5.5", "18", "13", "2.5"),
    path!("m4 7.5 8 6 8-6")
);

pub static CALENDAR: rune::Icon = icon!(
    "calendar",
    rect!("3.5", "5", "17", "15", "2.5"),
    path!("M3.5 10h17M8 3v4M16 3v4")
);

pub static CLOCK: rune::Icon = icon!(
    "clock",
    circle!("12", "12", "8.5"),
    path!("M12 7.5V12l3 2")
);

pub static KEY: rune::Icon = icon!(
    "key",
    circle!("8", "15", "3.5"),
    path!("m10.5 12.5 8-8M15.5 7.5l2 2")
);

pub static SHIELD: rune::Icon = icon!(
    "shield",
    path!("M12 3.5 5 6v5.5c0 4.3 2.9 7.3 7 9 4.1-1.7 7-4.7 7-9V6Z"),
    path!("m9 12 2.2 2.2L15 10")
);

pub static CHEVRON_RIGHT: rune::Icon = icon!(
    "chevron-right",
    path!("m9 6 6 6-6 6")
);

pub static EDIT: rune::Icon = icon!(
    "edit",
    path!("M4 20h4L19 9a2.1 2.1 0 0 0-3-3L5 17Z"),
    path!("m14.5 7.5 3 3")
);

pub static SHARE: rune::Icon = icon!(
    "share",
    path!("M12 15V4M8 8l4-4 4 4M5 12v7.5h14V12")
);

/// Draws `i` at `size` points in colour `c`.
pub(super) fn draw(i: &'static rune::Icon, size: f32, c: rune::Color) -> El {
    rune::icon(i, size).color(c)
}
