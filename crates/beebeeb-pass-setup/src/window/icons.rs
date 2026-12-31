//! The pictures of the setup's window. Without Rune's svg feature an icon has one colour, so the mark of
//! `desktop/macos/icon/pass-logo.svg` is one icon per colour, laid on top of each other.

use rune::Icon;

pub static MARK_B: Icon = Icon {
    name: "mark-b",
    view: 512.0,
    body: r#"<g transform="translate(116.8 360.7) scale(0.1723 -0.1723)"><path fill="currentColor" d="M754 -19Q663 -19 600.0 12.0Q537 43 497.5 88.5Q458 134 437 179H423V0H128V1490H428V930H437Q457 974 495.5 1021.0Q534 1068 597.5 1100.0Q661 1132 756 1132Q880 1132 983.0 1068.0Q1086 1004 1147.5 876.0Q1209 748 1209 557Q1209 371 1149.0 242.5Q1089 114 986.0 47.5Q883 -19 754 -19ZM662 222Q779 222 840.5 316.0Q902 410 902 558Q902 705 841.0 798.5Q780 892 662 892Q546 892 483.5 801.0Q421 710 421 558Q421 406 484.0 314.0Q547 222 662 222Z"/></g>"#,
};
pub static MARK_GAP: Icon = Icon {
    name: "mark-gap",
    view: 512.0,
    body: r#"<circle cx="378" cy="378" r="104" fill="currentColor"/>"#,
};
pub static MARK_DISC: Icon = Icon {
    name: "mark-disc",
    view: 512.0,
    body: r#"<circle cx="378" cy="378" r="88" fill="currentColor"/>"#,
};
pub static MARK_KEY: Icon = Icon {
    name: "mark-key",
    view: 512.0,
    body: r#"<g transform="translate(326 326) scale(4.3333)"><path fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round" d="M21 2l-2 2m-7.61 7.61a5.5 5.5 0 1 1-7.778 7.778 5.5 5.5 0 0 1 7.777-7.777zm0 0L15.5 7.5m0 0l3 3L22 7l-3-3m-3.5 3.5L19 4"/></g>"#,
};
pub static CHECK: Icon = Icon {
    name: "check",
    view: 24.0,
    body: r#"<path d="m5 12.5 4.5 4.5L19 7.5" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static RING: Icon = Icon {
    name: "ring",
    view: 18.0,
    body: r#"<circle cx="9" cy="9" r="8" fill="none" stroke="currentColor" stroke-width="2"/>"#,
};
pub static ARC: Icon = Icon {
    name: "arc",
    view: 18.0,
    body: r#"<path d="M3.343 3.343A8 8 0 0 1 14.657 3.343" fill="none" stroke="currentColor" stroke-width="2"/>"#,
};
