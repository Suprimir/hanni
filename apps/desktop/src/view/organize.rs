//! Native library organization and review views.
mod pages;
use super::*;
use crate::organize::{Page, Work};
use hanni_desktop::catalog::organizer::{FIELDS, Patch, Query, fold};
pub(super) use pages::{all_clear, books_count};

fn line(value: impl Into<String>, p: Theme) -> El {
    text(value.into())
        .font(TextStyle::new(15., 430.).lh(21.))
        .color(p.ink)
        .wrap_anywhere()
        .w_full()
}
fn hint(value: impl Into<String>, p: Theme) -> El {
    line(value, p).color(p.soft)
}
fn rule(p: Theme) -> El {
    el().h(1.).w_full().fill(p.line)
}
fn title(value: &str, p: Theme) -> El {
    heading(value, 25., p).w_full().wrap_anywhere()
}
pub(super) fn tag_term(field: &str, name: &str) -> String {
    format!(
        "{field}:\"{}\"",
        name.replace('\\', "\\\\").replace('"', "\\\"")
    )
}
fn choice(
    name: &str,
    id: String,
    on: bool,
    p: Theme,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    action("choice", name, p, f)
        .key(id)
        .border(1., if on { p.accent } else { p.line })
        .fill(if on { p.selected } else { p.paper })
        .description(if on { "Selected" } else { "Choose" })
}
fn page_controls(s: &State, total: usize, p: Theme) -> El {
    let offset = s.desk.offset;
    let mut bar = row().center_y().gap(8.);
    if offset > 0 {
        bar = bar.child(action("earlier", "Previous", p, |s, tx| {
            s.desk.offset = s.desk.offset.saturating_sub(25);
            s.desk_focus(tx)
        }))
    }
    bar = bar.child(label(
        format!(
            "{}–{} of {total}",
            (offset + 1).min(total),
            (offset + 25).min(total)
        ),
        14.,
        p.soft,
    ));
    if offset + 25 < total {
        bar = bar.child(action("later", "Next", p, |s, tx| {
            s.desk.offset += 25;
            s.desk_focus(tx)
        }))
    }
    bar
}
pub(super) const READING_STATUSES: &[(&str, &str)] = &[
    ("unread", "Unread"),
    ("reading", "Reading"),
    ("finished", "Finished"),
    ("paused", "Paused"),
    ("abandoned", "Abandoned"),
];

/// What a list row says under the title: "Dune 3  ·  Reading".
pub(super) fn series_and_status(b: &LibraryBook) -> String {
    let d = &b.details;
    let status = READING_STATUSES.iter().find(|(key, _)| *key == d.status);
    [
        format!("{} {}", d.series, d.volume).trim(),
        status.map_or("", |(_, name)| name),
    ]
    .into_iter()
    .filter(|v| !v.is_empty())
    .collect::<Vec<_>>()
    .join("  ·  ")
}
pub(super) fn summary(mut body: El, b: &LibraryBook, p: Theme) -> El {
    let d = &b.details;
    let mut short = vec![];
    if !d.series.is_empty() {
        short.push(format!("{} {}", d.series, d.volume))
    }
    for v in [&d.publisher, &d.year, &d.language] {
        if !v.is_empty() {
            short.push(v.clone())
        }
    }
    if let Some(&(_, label)) = READING_STATUSES.iter().find(|(key, _)| *key == d.status) {
        short.push(label.to_owned());
    }
    if let Ok(value) = d.rating.parse::<usize>() {
        let mut stars = row()
            .gap(2.)
            .role("img")
            .label(format!("Rating: {value} out of 5 stars"));
        for i in 1..=5 {
            stars = stars.child(star(value, i, 18., p));
        }
        body = body.child(stars);
    }
    if !short.is_empty() {
        body = body.child(hint(short.join("  ·  "), p))
    }
    if !d.tags.is_empty() {
        body = body.child(line(d.tags.join("  ·  "), p))
    }
    if !d.collections.is_empty() {
        body = body.child(hint(format!("In {}", d.collections.join(", ")), p))
    }
    body
}
/// A tool with what it is for.
fn tool(
    id: &'static str,
    name: &str,
    about: &str,
    p: Theme,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    button(id, name, p, f)
        .description(about.to_owned())
        .w_full()
        .h(66.)
        .px(16.)
        .gap(12.)
        .radius(8.)
        .fill(p.pane)
        .border(1., p.line)
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(4.)
                .child(label(name, 15., p.ink).font(TextStyle::new(15., 620.)))
                .child(label(about, 13., p.soft)),
        )
        .child(rune::icon(&rune_kit::glyphs::CHEVRON_RIGHT, 16.).color(p.soft))
}
fn home(s: &State, p: Theme, w: f32) -> El {
    let blank = s
        .books
        .iter()
        .filter(|b| !b.details.missing(&b.author).is_empty())
        .count();
    let blank = match blank {
        0 => "Every book has all its details.".into(),
        1 => "1 book lacks details such as author or year.".into(),
        n => format!("{n} books lack details such as author or year."),
    };
    let (cw, wide) = pages::half(w);
    let section = |name: &str| col().w(cw).gap(10.).child(label(name, 14., p.soft).pt(8.));
    let tidy = section("Keep the library tidy")
        .child(
            tool(
                "duplicates",
                "Find duplicates",
                "Compare books that may be the same.",
                p,
                |s, tx| {
                    s.go(Page::Duplicates, tx);
                    s.organize_work(Work::Groups, tx)
                },
            )
            .label(s.result_label("duplicates", "Find duplicates")),
        )
        .child(tool("quality", "Missing details", &blank, p, |s, tx| {
            s.go(Page::Quality, tx)
        }));
    let organize = section("Organize your books").child(tool(
        "find",
        "Smart shelves",
        "Save a search that updates as your library changes.",
        p,
        |s, tx| s.go(Page::Search, tx),
    ));
    pages::beside(wide, tidy, organize).w(w)
}
fn pick_cover(s: &mut State, tx: &mut Tx) {
    let Some(id) = s.desk.selected.iter().next().cloned() else {
        return;
    };
    tx.open_file(
        FileDialogOptions {
            title: "Choose a library cover".into(),
            filters: vec![(
                "Images".into(),
                ["png", "jpg", "jpeg", "webp"].map(String::from).to_vec(),
            )],
            add_to_recent: false,
            ..Default::default()
        },
        move |s: &mut State, result, tx| {
            if !s.desk.open
                || s.desk.page != Page::Edit
                || s.desk.bulk
                || !s.desk.selected.contains(&id)
            {
                return;
            }
            match result {
                Ok(Some(path)) => s.organize_work(Work::PreviewCover(id, Some(path)), tx),
                Err(_) => s.desk.notice = "Could not open the file chooser.".into(),
                Ok(None) => {}
            }
        },
    );
}

fn cover_editor(s: &State, p: Theme, w: f32, side: bool) -> El {
    let Some(b) = s.books.iter().find(|b| s.desk.selected.contains(&b.id)) else {
        return el();
    };
    let size = if side { w } else { (w * 0.28).min(106.) };
    let draft = s.desk.cover.as_ref();
    let image = match draft {
        None => cover(s, b, size, p),
        Some(d) => {
            let frame = el().size(size, size * 1.5).radius(2.);
            match &d.preview {
                Some(im) => frame.pixels_fit(im, SurfaceFit::Fit),
                None => frame.fill(p.pane).border(1., p.line).center().child(label(
                    b.title.chars().next().unwrap_or('?').to_string(),
                    size * 0.44,
                    p.accent,
                )),
            }
        }
    };
    let custom = s
        .covers
        .iter()
        .any(|(id, _, custom)| id == &b.id && *custom);
    let fade = rune::Curve::tween(0.16, rune::Easing::EASE_OUT);
    let overlay = el()
        .key("cover-pencil")
        .absolute(0., 0.)
        .size(size, size * 1.5)
        .radius(3.)
        .backdrop_blur(5.)
        .fill(Color::srgb(0x103f36).alpha(0.56))
        .group_opacity(0., 1.)
        .group_motion(fade, fade)
        .center()
        .child(rune::icon(&EDIT, (size * 0.26).clamp(24., 44.)).color(Color::WHITE));
    let target = el()
        .key("change-cover")
        .size(size, size * 1.5)
        .role("button")
        .label("Change cover")
        .focusable(true)
        .press_on_return()
        .cursor(rune::Cursor::Pointer)
        .focus_ring(2., 2., p.focus)
        .hover_group()
        .on_press(pick_cover)
        .child(image)
        .child(overlay);
    let control = if draft.is_some() {
        Some(action("discard-cover", "Cancel change", p, |s, _| {
            s.desk.cover = None
        }))
    } else if custom {
        let id = b.id.clone();
        Some(action(
            "restore-cover",
            "Restore original",
            p,
            move |s, tx| s.organize_work(Work::PreviewCover(id.clone(), None), tx),
        ))
    } else {
        None
    };
    let pane = if side {
        col()
    } else {
        row().center_y().justify_center()
    };
    let pane = pane.key("cover-editor").w(w).gap(12.).child(target);
    if let Some(control) = control {
        pane.child(control)
    } else {
        pane
    }
}

fn star(value: usize, index: usize, size: f32, p: Theme) -> El {
    use rune_kit::glyphs::{STAR, STAR_FILLED};
    if index <= value {
        rune::icon(&STAR_FILLED, size).color(if p.dark {
            Color::srgb(0xffc65a)
        } else {
            Color::srgb(0xb56a05)
        })
    } else {
        rune::icon(&STAR, size).color(p.soft)
    }
}

fn favorite_heart(s: &State, p: Theme) -> El {
    let favorite = s
        .desk
        .fields
        .get("favorite")
        .is_some_and(|v| v.text == "true");
    let name = if favorite {
        "Remove from favorites"
    } else {
        "Add to favorites"
    };
    button("edit-favorite", name, p, move |s, _| {
        s.desk
            .fields
            .insert("favorite".into(), TextEdit::new((!favorite).to_string()));
    })
    .help(name)
    .size(36., 36.)
    .px(0.)
    .cursor(rune::Cursor::Pointer)
    .hover_scale(1.08)
    .child(label(
        if favorite { "♥" } else { "♡" },
        26.,
        if favorite { p.rust } else { p.soft },
    ))
}

fn rating_picker(value: &str, p: Theme, width: f32) -> El {
    let selected = value.parse::<usize>().unwrap_or_default();
    let mut stars = row().gap(2.);
    let target = ((width - 8.) / 5.).min(36.);
    for i in 1..=5 {
        let name = format!("Rate {i} out of 5 stars");
        stars = stars.child(
            button("rating", &name, p, move |s, _| {
                let rating = i.to_string();
                if s.desk.bulk
                    && s.desk
                        .fields
                        .get("rating")
                        .is_some_and(|v| v.text == rating)
                {
                    s.desk.fields.remove("rating");
                } else {
                    s.desk.fields.insert("rating".into(), TextEdit::new(rating));
                }
            })
            .key(format!("rating-{i}"))
            .size(target, 36.)
            .px(0.)
            .description(if selected == i {
                "Selected"
            } else {
                "Choose rating"
            })
            .cursor(rune::Cursor::Pointer)
            .hover_scale(1.08)
            .child(star(selected, i, 26., p)),
        );
    }
    stars
}

fn field_pair(s: &State, p: Theme, w: f32, left: &'static str, right: &'static str) -> El {
    if w < 490. {
        return col()
            .w(w)
            .gap(10.)
            .child(edit_field(s, p, w, left))
            .child(edit_field(s, p, w, right));
    }
    let half = (w - 18.) / 2.;
    row()
        .w(w)
        .gap(18.)
        .child(edit_field(s, p, half, left))
        .child(edit_field(s, p, half, right))
}

fn metadata(s: &State, p: Theme, w: f32) -> El {
    let side = w >= 742.;
    let rail = (w * 0.22).clamp(206., 244.);
    let fw = if side { w - rail - 28. } else { w };
    let section = |name| {
        row()
            .w(fw)
            .center_y()
            .gap(12.)
            .mt(4.)
            .child(heading(name, 20., p))
            .child(el().grow(1.).h(1.).fill(p.line))
    };
    let fields = col()
        .w(fw)
        .gap(10.)
        .child(section("Book and series"))
        .child(field_pair(s, p, fw, "title", "author"))
        .child(field_pair(s, p, fw, "series", "volume"))
        .child(section("Publication"))
        .child(field_pair(s, p, fw, "publisher", "year"))
        .child(field_pair(s, p, fw, "language", "isbn"))
        .child(section("Library and reading"))
        .child(field_pair(s, p, fw, "tags", "collections"))
        .child(edit_field(s, p, fw, "status"));
    let aside_width = if side { rail } else { w };
    let aside = col()
        .w(aside_width)
        .gap(10.)
        .child(cover_editor(s, p, aside_width, side))
        .child(row().w_full().justify_center().child(edit_field(
            s,
            p,
            aside_width.min(234.),
            "rating",
        )));
    let layout = if side { row().gap(28.) } else { col().gap(14.) };
    layout
        .w(w)
        .child(aside)
        .child(fields.child(edit_field(s, p, fw, "description")))
}

fn edit_field(s: &State, p: Theme, w: f32, k: &'static str) -> El {
    let d = &s.desk;
    let blank = TextEdit::default();
    let mut body = col().w(w).gap(5.);
    let name = FIELDS.iter().find(|v| v.0 == k).unwrap().1;
    let clear = d.clear.contains(k);
    let mut bar = row()
        .center_y()
        .gap(8.)
        .child(label(name, 15., p.ink))
        .child(el().grow(1.));
    if (d.bulk && k != "favorite") || matches!(k, "status" | "rating") {
        bar = bar.child(
            action(
                "clear-field",
                if clear { "Keep" } else { "Clear" },
                p,
                move |s, _| {
                    if !s.desk.clear.remove(k) {
                        s.desk.clear.insert(k.to_string());
                    }
                },
            )
            .key(format!("clear-{k}"))
            .description(format!("Clear or restore {name}")),
        )
    }
    body = body.child(bar);
    if k == "rating" && !d.bulk {
        let stars = if clear {
            label("Will be cleared", 15., p.soft).grow(1.)
        } else {
            rating_picker(&d.fields.get(k).unwrap_or(&blank).text, p, w - 46.)
        };
        return body.child(
            row()
                .w(w)
                .center_y()
                .gap(10.)
                .child(stars)
                .child(favorite_heart(s, p)),
        );
    }
    if clear {
        body = body.child(hint("Will be cleared", p));
        return body;
    }
    let value = d.fields.get(k).unwrap_or(&blank);
    if k == "rating" {
        return body.child(rating_picker(&value.text, p, w));
    }
    let choices: &[(&str, &str)] = match k {
        "status" => READING_STATUSES,
        "favorite" => &[("true", "Yes"), ("false", "No")],
        _ => &[],
    };
    if !choices.is_empty() {
        let per_row = if k != "status" || w >= 510. {
            5
        } else if w >= 330. {
            3
        } else {
            2
        };
        for chunk in choices.chunks(per_row) {
            let mut bar = row().gap(5.);
            for &(v, label) in chunk {
                bar = bar.child(
                    choice(
                        label,
                        format!("{k}-{v}"),
                        value.text == v,
                        p,
                        move |s, _| {
                            if s.desk.bulk && s.desk.fields.get(k).is_some_and(|e| e.text == v) {
                                s.desk.fields.remove(k);
                            } else {
                                s.desk.fields.insert(k.into(), TextEdit::new(v));
                            }
                        },
                    )
                    .description(format!(
                        "{name}: {label}{}",
                        if value.text == v { ", selected" } else { "" }
                    )),
                );
            }
            body = body.child(bar)
        }
    } else if k == "description" {
        body = body.child(
            rune_kit::TextArea::new(value)
                .label(name)
                .width(Some(w))
                .auto_grow(4, 9)
                .return_inserts_newline(true)
                .wrap_anywhere()
                .on_edit(move |s: &mut State| s.desk.fields.entry(k.into()).or_default())
                .build(&kit(p))
                .key("edit-description"),
        );
    } else {
        let placeholder = match k {
            "tags" | "collections" => "Separate names with commas",
            "language" => "es, en, pt-BR…",
            "volume" => "1, 2, 2.5…",
            "isbn" => "ISBN-10 or ISBN-13",
            "year" => "YYYY",
            _ => name,
        };
        let key = format!("edit-{k}");
        body = body.child(
            TextInput::new(value)
                .label(s.result_label(&key, name))
                .on_change(|s: &mut State, _| s.clear_result_label())
                .placeholder(placeholder)
                .width(Some(w))
                .on_edit(move |s: &mut State| s.desk.fields.entry(k.into()).or_default())
                .build(&kit(p))
                .key(key),
        );
    }
    body
}

fn empty(v: &str) -> &str {
    if v.is_empty() { "—" } else { v }
}
fn labels<'a>(b: &'a LibraryBook, category: &str) -> Vec<&'a str> {
    let d = &b.details;
    match category {
        "tag" => d.tags.iter().map(String::as_str).collect(),
        "collection" => d.collections.iter().map(String::as_str).collect(),
        "series" => vec![&d.series],
        "format" => b.stored.iter().map(String::as_str).collect(),
        _ => vec![],
    }
}
fn edit_action(id: &'static str, name: &'static str, p: Theme, width: f32) -> El {
    let shortcut = crate::keys("Ctrl+S");
    // VoiceOver skips the shortcut when it is a separate child of the button.
    let spoken = if cfg!(target_os = "macos") {
        "Command S"
    } else {
        "Ctrl+S"
    };
    primary_button(id, &format!("{name}, {spoken}"), p, State::submit_edits)
        .shortcut_hint(shortcut.clone())
        .help(format!("{name} · {shortcut}"))
        .gap(8.)
        .child(label(name, 15., p.on).a11y_hidden())
        .children((width >= 600.).then(|| label(shortcut, 13., p.on).a11y_hidden()))
}

pub(super) fn workspace(s: &State, p: Theme, width: f32) -> El {
    let d = &s.desk;
    let single = d.page == Page::Edit && !d.bulk;
    let most = match d.page {
        Page::Edit if single => 1120.,
        Page::Home => 1000.,
        _ => 1240.,
    };
    let w = (width - 36.).clamp(276., most);
    let header = row()
        .w_full()
        .h(56.)
        .px(12.)
        .gap(14.)
        .center_y()
        .fill(p.pane);
    let mut header = titlebar(s, header, 12.);
    if !d.busy || d.cancel.is_some() {
        let back = if d.cancel.is_some() {
            "Cancel"
        } else if d.back.is_empty() {
            "‹ Library"
        } else {
            "‹ Back"
        };
        header = header.child(
            action("desk-back", back, p, State::desk_back).label(s.result_label("desk-back", back)),
        )
    }
    if single {
        if width >= 490. {
            header = header.child(heading("Edit metadata", 21., p));
        }
        header = header.child(el().grow(1.));
        if !d.busy {
            header = header.child(edit_action("save-metadata", "Save changes", p, width));
        }
    } else {
        if d.page != Page::Edit || width >= 490. {
            let several = d.bulk && matches!(d.page, Page::Edit | Page::Review);
            let name = if several {
                "Edit metadata"
            } else {
                "Library tools"
            };
            header = header.child(heading(name, 21., p));
        }
        header = header
            .child(el().grow(1.))
            .child(if d.page == Page::Edit && !d.busy {
                edit_action("review-edits", "Review changes", p, width)
            } else {
                label(s.count_label(), 14., p.soft)
            });
    }
    let mut body = col().w(w).gap(14.).py(18.);
    if !d.notice.is_empty() {
        body = body.child(
            row()
                .w(w)
                .gap(12.)
                .center_y()
                .child(
                    text(d.notice.clone())
                        .font(TextStyle::new(15., 430.).lh(21.))
                        .color(p.ink)
                        .wrap_anywhere()
                        .key("desk-notice")
                        .shrink()
                        .min_w(0.),
                )
                .children(undo_button(s, &d.notice, p)),
        )
    }
    if !d.busy {
        body = body.child(
            match d.page {
                Page::Home => home(s, p, w),
                Page::Edit if single => metadata(s, p, w),
                Page::Edit => pages::several(s, p, w),
                Page::Review => pages::review(s, p, w),
                Page::Rename => pages::rename(s, p, w),
                Page::Search => pages::search(s, p, w),
                Page::Quality => pages::quality(s, p, w),
                Page::Duplicates => pages::duplicates(s, p, w),
                Page::Compare => pages::compare(s, p, w),
            }
            .key(format!("desk-{:?}", d.page)),
        )
    }
    col()
        .w_full()
        .h_full()
        .fill(p.paper)
        .on_key_preview(|s: &mut State, e, tx| {
            // The default text field handler would only blur on the first Escape.
            matches!(s.desk.page, Page::Edit | Page::Review)
                && e.key == rune::Key::Escape
                && s.desk_key(e, tx)
        })
        .child(header)
        .child(
            col()
                .w_full()
                .grow(1.)
                .min_h(0.)
                .key("desk-scroll")
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(row().w_full().justify_center().child(body)),
        )
}

#[test]
fn bulk_favorite_offers_yes_no_or_unchanged() {
    use rune::{Env, Runtime};
    let mut s = State::default();
    s.desk.bulk = true;
    let mut rt = Runtime::new(
        s,
        |s, _| edit_field(s, palette(false), 400., "favorite"),
        (400., 200.),
        Env::new(false, 1.),
    );
    rt.frame(0.);
    assert!(rt.presented("clear-favorite").is_none());
    for (key, expected) in [
        ("favorite-true", Some("true")),
        ("favorite-false", Some("false")),
        ("favorite-false", None),
    ] {
        let [x, y, w, h] = rt.presented(key).unwrap().0;
        let (x, y) = (x + w / 2., y + h / 2.);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_eq!(
            rt.state
                .desk
                .fields
                .get("favorite")
                .map(|v| v.text.as_str()),
            expected
        );
    }
}
#[test]
fn metadata_layout_fits_the_window_and_keeps_save_visible() {
    use rune::{Env, Runtime};
    let books = sample_books();
    for width in [320., 600., 780., 1280.] {
        let mut s = State {
            ready: true,
            ..Default::default()
        };
        s.replace_books(books.clone());
        s.refresh();
        let mut rt = Runtime::new(s, library, (width, 800.), Env::new(false, 1.));
        rt.frame(0.);
        rt.update(State::edit_metadata);
        for _ in 0..6 {
            rt.frame(0.1);
        }
        let rect = |key: &str| {
            rt.presented(key)
                .unwrap_or_else(|| panic!("missing {key} at {width}"))
                .0
        };
        let title = rect("edit-title");
        let author = rect("edit-author");
        let cover = rect("cover-editor");
        for key in [
            "edit-author",
            "edit-title",
            "change-cover",
            "save-metadata",
            "edit-isbn",
            "edit-favorite",
            "rating-5",
            "status-abandoned",
            "edit-description",
        ] {
            let r = rect(key);
            assert!(
                r[0] >= 0. && r[0] + r[2] <= width + 1. && r[2] > 0.,
                "{width}: {key}: {r:?}"
            );
        }
        assert!(rect("save-metadata")[1] < 56.);
        let star = rect("rating-5");
        let heart = rect("edit-favorite");
        assert!(
            star[0] + star[2] <= heart[0] && (star[1] - heart[1]).abs() < 1.,
            "{width} {star:?} {heart:?}"
        );
        if width >= 780. {
            assert!(cover[0] + cover[2] <= title[0]);
        }
        if width >= 600. {
            assert!((title[1] - author[1]).abs() < 1.);
            assert!(title[0] + title[2] <= author[0]);
        } else {
            assert!(title[1] + title[3] <= author[1]);
        }
    }
}

#[test]
fn cover_overlay_fades_and_rating_and_favorite_are_staged() {
    use rune::{Env, Runtime};
    let mut s = State {
        ready: true,
        ..Default::default()
    };
    s.replace_books(sample_books());
    s.refresh();
    let (jobs, rx) = std::sync::mpsc::channel();
    s.jobs = Some(jobs);
    let mut rt = Runtime::new(s, library, (1100., 800.), Env::new(false, 1.));
    rt.frame(0.);
    rt.update(State::edit_metadata);
    for _ in 0..8 {
        rt.frame(0.05);
    }
    let opacity = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("cover-pencil"))
            .map_or(0., |e| e.opacity)
    };
    let [x, y, w, h] = rt.presented("change-cover").unwrap().0;
    assert!(opacity(&rt) < 0.01);
    rt.pointer_move(x + w / 2., y + h / 2.);
    for _ in 0..8 {
        rt.frame(0.05);
    }
    assert!(opacity(&rt) > 0.99);
    let [x, y, w, h] = rt.presented("rating-4").unwrap().0;
    let (x, y) = (x + w / 2., y + h / 2.);
    rt.pointer_move(x, y);
    for _ in 0..8 {
        rt.frame(0.05);
    }
    assert!(opacity(&rt) < 0.01);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.05);
    assert_eq!(rt.state.desk.fields["rating"].text, "4");
    let [x, y, w, h] = rt.presented("edit-favorite").unwrap().0;
    let (x, y) = (x + w / 2., y + h / 2.);
    rt.pointer_move(x, y);
    for expected in ["true", "false"] {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.05);
        assert_eq!(rt.state.desk.fields["favorite"].text, expected);
        assert!(!rt.state.current().unwrap().favorite);
    }
    let [x, y, w, h] = rt.presented("save-metadata").unwrap().0;
    let (x, y) = (x + w / 2., y + h / 2.);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.05);
    let work = rx.try_iter().find_map(|job| match job {
        Job::Organize(work) => Some(work),
        _ => None,
    });
    let Some(Work::SaveEdition(id, patch, None)) = work else {
        panic!("expected a direct save")
    };
    assert_eq!(id, rt.state.current().unwrap().id);
    assert_eq!(patch["rating"], "4");
}

#[test]
fn metadata_shortcut_saves_from_the_author_field_and_keeps_batch_review() {
    use hanni_desktop::catalog::Catalog;
    use rune::{Env, Key, KeyEvent, KeyPlatform, Mods, Runtime};
    let dir = tempfile::tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    for title in ["Alpha", "Beta"] {
        let path = dir.path().join(format!("{title}.txt"));
        std::fs::write(&path, title).unwrap();
        let plan = db.plan_import(&path).unwrap();
        db.commit_import(plan).unwrap();
    }
    let (jobs, rx) = std::sync::mpsc::channel();
    let mut s = State {
        ready: true,
        jobs: Some(jobs),
        ..Default::default()
    };
    s.replace_books(db.library_books().unwrap());
    s.refresh();
    let mut rt = Runtime::new(s, library, (1100., 800.), Env::new(false, 1.));
    rt.set_key_platform(KeyPlatform::Mac);
    rt.set_full_keyboard_access(false);
    rt.set_tab_visits_controls(false);
    rt.on_key = Some(State::desk_key);
    let save = KeyEvent {
        key: Key::Command('s'),
        mods: Mods {
            logo: true,
            cmd: true,
            ..Mods::NONE
        },
    };
    let work = || {
        rx.try_iter().find_map(|job| match job {
            Job::Organize(work) => Some(work),
            _ => None,
        })
    };
    rt.frame(0.);
    rt.update(State::edit_metadata);
    for _ in 0..3 {
        rt.frame(0.1);
    }
    let tree = rt.accessibility_tree();
    let (_, button) = tree
        .nodes
        .iter()
        .find(|(_, node)| node.author_id() == Some("save-metadata"))
        .unwrap();
    assert!(button.children().is_empty());
    assert_eq!(
        button.label(),
        Some(if cfg!(target_os = "macos") {
            "Save changes, Command S"
        } else {
            "Save changes, Ctrl+S"
        })
    );
    assert_eq!(
        button.keyboard_shortcut(),
        Some(crate::keys("Ctrl+S").as_str())
    );
    rt.key(KeyEvent::from(Key::Tab));
    rt.frame(0.);
    rt.key(KeyEvent::from(Key::Text("Rosa".into())));
    rt.frame(0.);
    assert_eq!(rt.state.desk.fields["author"].text, "Rosa");
    let mut modified = save.clone();
    modified.mods.shift = true;
    rt.key(modified);
    rt.frame(0.);
    assert!(work().is_none());
    rt.key(save.clone());
    rt.frame(0.);
    let Some(Work::SaveEdition(id, patch, None)) = work() else {
        panic!("expected a save")
    };
    assert_eq!(patch["author"], "Rosa");
    let plan = db.plan_edits(&[(id, patch)]).unwrap();
    db.commit_edits(plan).unwrap();
    assert_eq!(db.library_books().unwrap()[0].primary_author, "Rosa");
    rt.key(save.clone());
    rt.frame(0.);
    assert!(work().is_none());

    rt.update(|s, tx| {
        s.desk = Default::default();
        s.replace_books(db.library_books().unwrap());
        s.refresh();
        tx.focus("search", true);
    });
    rt.frame(0.1);
    rt.update(|s, tx| {
        s.edit_several(s.books.iter().map(|b| b.id.clone()).collect(), tx);
    });
    for _ in 0..3 {
        rt.frame(0.1);
    }
    rt.key(KeyEvent::from(Key::Text("History".into())));
    rt.frame(0.);
    rt.key(save.clone());
    rt.frame(0.);
    let Some(Work::Plan(items)) = work() else {
        panic!("expected a preview")
    };
    let plan = db.plan_edits(&items).unwrap();
    rt.update(|s, tx| {
        s.desk.busy = false;
        s.desk.plan = Some(plan);
        s.go(Page::Review, tx);
    });
    rt.frame(0.);
    rt.repeat_key(save.clone());
    rt.frame(0.);
    assert!(work().is_none());
    assert!(rt.state.desk.plan.is_some());
    rt.key(save);
    rt.frame(0.);
    let Some(Work::Apply(plan)) = work() else {
        panic!("expected reviewed edits")
    };
    assert_eq!(db.commit_edits(plan).unwrap(), 2);
}

#[test]
fn keyboard_metadata_entry_and_escape_do_not_require_tabbing_to_buttons() {
    use rune::{Env, Key, KeyEvent, KeyPlatform, Mods, Runtime};
    let mut s = State {
        ready: true,
        ..Default::default()
    };
    s.replace_books(sample_books());
    s.refresh();
    let mut rt = Runtime::new(s, library_view::<true>, (1100., 800.), Env::new(false, 1.));
    rt.set_key_platform(KeyPlatform::Mac);
    rt.set_tab_visits_controls(false);
    rt.set_full_keyboard_access(false);
    rt.on_key = Some(|s, e, tx| s.desk.open && s.desk_key(e, tx));
    rt.frame(0.);
    let edit = KeyEvent {
        key: Key::Command('i'),
        mods: Mods {
            cmd: true,
            logo: true,
            ..Mods::NONE
        },
    };
    for (bulk, field) in [
        (false, "edit-author"),
        (false, "edit-description"),
        (true, "edit-tags"),
    ] {
        rt.update(|s, tx| {
            if bulk {
                s.mark_all(tx);
            }
            s.navigate(1, tx);
        });
        rt.frame(0.1);
        rt.key(edit.clone());
        rt.frame(0.1);
        assert!(rt.state.desk.open);
        assert_eq!(rt.state.desk.bulk, bulk);
        assert_eq!(rt.state.desk.selected.len(), if bulk { 2 } else { 1 });
        assert!(rt.state.desk.selected.contains(&rt.state.books[1].id));
        rt.update(|_, tx| tx.focus(field, true));
        rt.frame(0.1);
        rt.key(KeyEvent::from(Key::Text("Discard this".into())));
        rt.frame(0.1);
        let name = field.strip_prefix("edit-").unwrap();
        assert!(rt.state.desk.fields[name].text.contains("Discard this"));
        rt.key(KeyEvent::from(Key::Escape));
        rt.frame(0.1);
        assert!(!rt.state.desk.open);
        assert!(rt.state.desk.fields.is_empty());
        assert_eq!(rt.state.marked.len(), if bulk { 2 } else { 0 });
    }
}
