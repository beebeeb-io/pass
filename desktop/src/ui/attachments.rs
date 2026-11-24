//! The attachments area of the screens (PM-19): the selected item's files, add, download, remove, and the
//! storage meter.

#[allow(unused_imports)]
use super::*;

const BAR_W: f32 = 420.0;

/// 1.2 MB, 840 KB, 6 KB, 3 B. Decimal units, as the board shows.
pub(super) fn human_size(bytes: u64) -> String {
    const UNITS: [(&str, f64); 3] = [("GB", 1e9), ("MB", 1e6), ("KB", 1e3)];
    for (name, size) in UNITS {
        if bytes as f64 >= size {
            let v = bytes as f64 / size;
            return if v >= 100.0 || name == "KB" {
                format!("{v:.0} {name}")
            } else {
                format!("{v:.1} {name}")
            };
        }
    }
    format!("{bytes} B")
}

/// "1.2 of 5 GB used", from `(used, quota)`.
pub(super) fn meter_words(used: u64, quota: u64) -> String {
    if quota == 0 {
        // Local mode: no account, no quota.
        return format!("{} on this computer", human_size(used));
    }
    let q = human_size(quota);
    let (num, unit) = q.split_once(' ').unwrap_or((&q, ""));
    let u = human_size(used);
    let (un, uu) = u.split_once(' ').unwrap_or((&u, ""));
    if uu == unit {
        format!("{un} of {num} {unit} used")
    } else {
        format!("{un} {uu} of {num} {unit} used")
    }
}

/// The entry point on an item: a line of buttons under the item's details.
pub(super) fn strip(s: &State, t: &Theme) -> El {
    let n = s.shown_item().map_or(0, |i| i.attachments.len());
    let words = if n == 0 {
        "Attachments".to_string()
    } else {
        format!("Attachments ({n})")
    };
    row()
        .gap(8.0)
        .child(
            outline("item-attachments", &words, t).on_press(|s: &mut State| s.open_attachments()),
        )
        .child(outline("item-history", "History", t).on_press(|s: &mut State| s.open_history()))
}

/// The path field: the text sits in the middle of the box (the shared `input` only centres on macOS).
fn path_field(edit: &TextEdit, t: &Theme) -> El {
    col()
        .gap(4.0)
        .child(label(
            "files-path-name",
            "Add a file",
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(
            row()
                .h(36.0)
                .px(10.0)
                .center_y()
                .radius(6.0)
                .fill(t.field)
                .border(1.0, t.card_border)
                .child(
                    text_input(edit, type_::LIST_ITEM)
                        .on_edit(|s: &mut State| &mut s.files.path)
                        .key("files-path".to_string())
                        .label("Add a file".to_string())
                        .single_line()
                        .color(t.text)
                        .placeholder(
                            "C:\\Users\\you\\Documents\\lease.pdf".to_string(),
                            t.text_tertiary,
                        )
                        .grow(1.0),
                ),
        )
}

pub(super) fn view(s: &State, t: &Theme) -> El {
    // This screen is a body of the page column, not a pane in a row: w(0) + grow would make it 0 wide.
    let pane = pane_frame(t).w_full();
    let Some(item) = s.shown_item() else {
        return pane.child(
            outline("files-back", "Back", t).on_press(|s: &mut State| s.close_attachments()),
        );
    };
    let online = s.open.as_ref().is_some_and(|o| o.online);
    let local = s.is_local();
    let total: u64 = item.attachments.iter().map(|a| a.size).sum();
    let count = match item.attachments.len() {
        1 => format!("1 file · {}", human_size(total)),
        n => format!("{n} files · {}", human_size(total)),
    };
    let mut pane = pane
        .child(
            row()
                .gap(12.0)
                .items_center()
                .child(
                    outline("files-back", "Back", t)
                        .on_press(|s: &mut State| s.close_attachments()),
                )
                .child(label("files-title", &item.title, type_::TITLE, t.text))
                .child(spacer()),
        )
        .child(
            row()
                .items_center()
                .child(label("files-heading", "Attachments", type_::HEAD, t.text))
                .child(spacer())
                .child(label(
                    "files-count",
                    &count,
                    type_::META_MONO,
                    t.text_secondary,
                )),
        );
    if item.attachments.is_empty() {
        pane = pane.child(label(
            "files-empty",
            "No files yet. Add one below.",
            type_::BODY,
            t.text_secondary,
        ));
    }
    let mut list = col().radius(8.0).fill(t.paper).border(1.0, t.card_border);
    for (n, a) in item.attachments.iter().enumerate() {
        let (id, name) = (a.id.clone(), a.name.clone());
        let id2 = a.id.clone();
        let sure = s.files.confirm.as_deref() == Some(a.id.as_str());
        list = list.child(
            row()
                .gap(10.0)
                .px(12.0)
                .py(8.0)
                .items_center()
                .child(
                    col()
                        .grow(1.0)
                        .child(label(
                            &format!("file-{n}-name"),
                            &a.name,
                            type_::LIST_ITEM,
                            t.text,
                        ))
                        .child(label(
                            &format!("file-{n}-size"),
                            &human_size(a.size),
                            type_::META_MONO,
                            t.text_secondary,
                        )),
                )
                .child(
                    outline(&format!("file-{n}-download"), "Download", t).on_press(
                        move |s: &mut State| s.download_attachment(id.clone(), name.clone()),
                    ),
                )
                .child(
                    outline(
                        &format!("file-{n}-remove"),
                        if sure {
                            "Press again to remove"
                        } else {
                            "Remove"
                        },
                        t,
                    )
                    .on_press(move |s: &mut State| s.remove_attachment(id2.clone())),
                ),
        );
    }
    if !item.attachments.is_empty() {
        pane = pane.child(list);
    }
    if !online {
        pane = pane.child(label("files-offline", "You're offline. Files can be downloaded again once Beebeeb is reachable; adding and removing need a connection.", type_::STATUS, t.text_secondary).wrap().w_full());
    } else if s.files.uploading {
        let w = (BAR_W * s.files.fraction()).max(6.0);
        pane = pane
            .child(label(
                "files-uploading",
                if local {
                    "Encrypting and saving…"
                } else {
                    "Encrypting and uploading…"
                },
                type_::BODY,
                t.text,
            ))
            .child(
                row()
                    .key("files-progress".to_string())
                    .w(BAR_W)
                    .h(6.0)
                    .radius(3.0)
                    .fill(t.field)
                    .child(el().w(w).h(6.0).radius(3.0).fill(t.accent)),
            );
    } else {
        pane = pane.child(path_field(&s.files.path, t)).child(
            primary("files-add", "Add attachment", t)
                .w(180.0)
                .on_press(|s: &mut State| s.add_attachment()),
        );
    }
    if let Some(words) = s
        .files
        .status
        .as_ref()
        .filter(|w| !w.starts_with("Added. The file was encrypted"))
    {
        let color = if s.files.failed {
            crate::tokens::red_text(t.dark)
        } else {
            t.text_secondary
        };
        // The footnote below already says it (encrypted, saved or uploaded): no second line for the same thing.
        let words = words.clone();
        pane = pane.child(
            label("files-status", &words, type_::STATUS, color)
                .wrap()
                .w_full(),
        );
    }
    pane = pane.child(
        label(
            "files-note",
            &if local {
                format!(
                    "Files are encrypted and saved on {}. Nothing is uploaded.",
                    crate::platform::device_name()
                )
            } else {
                format!(
                    "Files are encrypted on {} before they upload. Beebeeb can't read them.",
                    crate::platform::device_name()
                )
            },
            type_::CAPTION,
            t.text_secondary,
        )
        .wrap()
        .w_full(),
    );
    if let Some((used, quota)) = s.files.usage {
        let frac = if quota == 0 {
            0.0
        } else {
            (used as f32 / quota as f32).clamp(0.0, 1.0)
        };
        pane = pane
            .child(label(
                "files-meter",
                &meter_words(used, quota),
                type_::CAPTION,
                t.text_secondary,
            ))
            .child(
                row()
                    .key("files-meter-bar".to_string())
                    .w(BAR_W)
                    .h(6.0)
                    .radius(3.0)
                    .fill(t.field)
                    .child(
                        el().w((BAR_W * frac).max(if used > 0 { 3.0 } else { 0.0 }))
                            .h(6.0)
                            .radius(3.0)
                            .fill(t.accent),
                    ),
            );
    }
    pane
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_the_board() {
        assert_eq!(human_size(1_200_000), "1.2 MB");
        assert_eq!(human_size(840_000), "840 KB");
        assert_eq!(human_size(6_000), "6 KB");
        assert_eq!(human_size(12), "12 B");
        assert_eq!(human_size(5_000_000_000), "5.0 GB");
    }

    #[test]
    fn meter_matches_the_board() {
        assert_eq!(
            meter_words(1_200_000_000, 5_000_000_000),
            "1.2 of 5.0 GB used"
        );
        assert_eq!(
            meter_words(800_000_000, 5_000_000_000),
            "800 MB of 5.0 GB used"
        );
    }
}
