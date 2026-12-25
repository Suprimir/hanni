//! Native library organization and review views.
use super::*;
use crate::organize::{Page, Work};
use hanni_desktop::catalog::organizer::{FIELDS, Patch, Query, fold};
use std::collections::HashSet;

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
fn link(id: &'static str, name: &str, page: Page, p: Theme) -> El {
    action(id, name, p, move |s, tx| s.go(page, tx)).border(1., p.line)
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
fn home(s: &State, p: Theme, w: f32) -> El {
    let mut body = col().w(w).gap(11.).child(title("Organize library", p));
    if let Some(b) = s.current() {
        body = body.child(
            col()
                .w_full()
                .padding(16.)
                .gap(9.)
                .fill(p.pane)
                .radius(6.)
                .child(label("Selected edition", 13., p.soft))
                .child(heading(&b.title, 21., p).wrap_anywhere().w_full())
                .child(hint(format!("{}  ·  {}", author(b), b.formats()), p))
                .child(primary("edit-edition", "Edit metadata", p, |s, tx| {
                    s.open_edits(s.selected.clone(), tx)
                })),
        );
    }
    body = body
        .child(link("pick", "Edit multiple books", Page::Pick, p))
        .child(link(
            "browse",
            "Collections, tags & series",
            Page::Browse,
            p,
        ))
        .child(link(
            "find",
            "Search, sort & smart shelves",
            Page::Search,
            p,
        ))
        .child(
            action("duplicates", "Review duplicates", p, |s, tx| {
                s.go(Page::Duplicates, tx);
                s.organize_work(Work::Groups, tx)
            })
            .border(1., p.line),
        )
        .child(link("quality", "Missing metadata", Page::Quality, p))
        .child(action("undo", "Review last edit for undo", p, |s, tx| {
            s.organize_work(Work::Last, tx)
        }));
    if !s.shelves.is_empty() {
        body = body
            .child(rule(p))
            .child(heading("Smart shelves", 20., p))
            .child(shelves(s, p, false))
    }
    body
}
fn shelves(s: &State, p: Theme, manage: bool) -> El {
    let mut list = col().w_full().gap(6.);
    for (i, (name, q)) in s.shelves.iter().enumerate() {
        let q = q.clone();
        let n = name.clone();
        let mut bar = row().gap(6.).child(
            action("shelf", name, p, move |s, tx| {
                s.use_query(q.clone(), Sort::Title, tx)
            })
            .key(format!("shelf-{i}"))
            .grow(1.)
            .shrink()
            .min_w(0.)
            .fill(p.pane),
        );
        if manage {
            bar = bar.child(
                action("forget", "Remove", p, move |s, tx| {
                    s.organize_work(Work::Save(n.clone(), None), tx)
                })
                .key(format!("forget-{i}"))
                .description(format!("Remove smart shelf {name}")),
            )
        }
        list = list.child(bar);
        if manage {
            list = list.child(hint(&s.shelves[i].1, p))
        }
    }
    list
}
fn pick(s: &State, p: Theme, w: f32) -> El {
    let d = &s.desk;
    let q = Query::new(&d.pick_search.text);
    let list: Vec<_> = s
        .visible
        .iter()
        .map(|&i| &s.books[i])
        .filter(|b| q.matches(b))
        .collect();

    let mut body = col()
        .w(w)
        .gap(10.)
        .child(title(&format!("{} selected", d.selected.len()), p))
        .child(hint(
            "Choose books from the current library view. Filtering keeps your selection.",
            p,
        ))
        .child(
            TextInput::new(&d.pick_search)
                .label("Filter shown books")
                .placeholder("Filter shown books")
                .width(Some(w))
                .on_edit(|s: &mut State| &mut s.desk.pick_search)
                .on_change(|s: &mut State, _| s.desk.offset = 0)
                .build(&Kit::neutral(p.dark))
                .key("pick-search"),
        )
        .child(
            row()
                .gap(8.)
                .child(action("all", "Select shown", p, move |s, _| {
                    let q = Query::new(&s.desk.pick_search.text);
                    s.desk.selected.extend(
                        s.visible
                            .iter()
                            .map(|&i| &s.books[i])
                            .filter(|b| q.matches(b))
                            .map(|b| b.id.clone()),
                    )
                }))
                .child(action("none", "Clear", p, |s, _| s.desk.selected.clear())),
        );
    if !d.selected.is_empty() {
        body = body
            .child(primary("batch-edit", "Edit selection", p, |s, tx| {
                s.open_edits(None, tx)
            }))
            .child(action(
                "batch-fill",
                "Look for missing fields in files",
                p,
                |s, tx| s.enrich(s.desk.selected.iter().cloned().collect(), tx),
            ));
    }
    body = body.child(page_controls(s, list.len(), p));
    for b in list.into_iter().skip(d.offset).take(25) {
        let id = b.id.clone();
        let selected = d.selected.contains(&id);
        body = body.child(
            choice(
                &format!(
                    "{}  {}  ·  {}  ·  {}",
                    if selected { "✓" } else { "○" },
                    b.title,
                    author(b),
                    b.formats()
                ),
                format!("pick-{id}"),
                selected,
                p,
                move |s, _| {
                    if !s.desk.selected.remove(&id) {
                        s.desk.selected.insert(id.clone());
                    }
                },
            )
            .w_full(),
        );
    }
    body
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
fn edit(s: &State, p: Theme, w: f32) -> El {
    let d = &s.desk;
    if !d.bulk {
        return metadata(s, p, w);
    }
    let mut body = col()
        .w(w)
        .gap(10.)
        .child(title("Edit selection", p))
        .child(hint(
            format!(
                "{} editions. Blank fields stay unchanged. Choose Clear to remove a value.",
                d.selected.len()
            ),
            p,
        ));
    body = body.child(label("Tags and collections", 15., p.ink));
    let mut bar = row().gap(5.);
    for (mode, name) in [("add", "Add"), ("remove", "Remove"), ("set", "Replace")] {
        bar = bar.child(choice(
            name,
            format!("mode-{mode}"),
            d.mode == mode,
            p,
            move |s, _| s.desk.mode = mode.into(),
        ));
    }
    body = body.child(bar);

    body = body.child(primary(
        "review-top",
        "Review changes",
        p,
        State::submit_edits,
    ));
    for k in [
        "tags",
        "collections",
        "status",
        "rating",
        "favorite",
        "author",
        "series",
        "volume",
        "publisher",
        "year",
        "language",
        "description",
    ] {
        body = body.child(edit_field(s, p, w, k));
    }
    body.child(primary(
        "review-bottom",
        "Review changes",
        p,
        State::submit_edits,
    ))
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
                .build(&Kit::neutral(p.dark))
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
        body = body.child(
            TextInput::new(value)
                .label(name)
                .placeholder(placeholder)
                .width(Some(w))
                .on_edit(move |s: &mut State| s.desk.fields.entry(k.into()).or_default())
                .build(&Kit::neutral(p.dark))
                .key(format!("edit-{k}")),
        );
    }
    body
}

fn review(s: &State, p: Theme, w: f32) -> El {
    let d = &s.desk;
    let mut body = col().w(w).gap(12.);
    let Some(plan) = &d.plan else { return body };
    let changes = plan.changes();
    let verb = if d.undo { "Undo" } else { "Save" };
    body = body
        .child(title(
            &format!(
                "{verb} changes to {} {}?",
                changes.len(),
                if changes.len() == 1 {
                    "edition"
                } else {
                    "editions"
                }
            ),
            p,
        ))
        .child(hint(
            "Only library metadata changes. Files and reading positions stay in place.",
            p,
        ))
        .child(primary(
            "apply-edits",
            &format!("{verb} changes"),
            p,
            |s, tx| {
                if let Some(plan) = s.desk.plan.take() {
                    s.organize_work(
                        if s.desk.undo {
                            Work::Undo(plan)
                        } else {
                            Work::Apply(plan)
                        },
                        tx,
                    )
                }
            },
        ))
        .child(page_controls(s, changes.len(), p));
    for c in changes.iter().skip(d.offset).take(25) {
        let mut section = col()
            .w_full()
            .padding(14.)
            .radius(6.)
            .fill(p.pane)
            .gap(7.)
            .child(
                heading(
                    if d.undo {
                        &c.after().title
                    } else {
                        &c.before().title
                    },
                    19.,
                    p,
                )
                .w_full()
                .wrap_anywhere(),
            );
        if let Some(b) = s.books.iter().find(|b| b.id == c.before().id) {
            section = section.child(hint(
                format!("{}  ·  {}  ·  {}", author(b), b.formats(), &b.id[..8]),
                p,
            ));
        }
        for (field, a, b) in c.differences() {
            let (old, new) = if d.undo { (b, a) } else { (a, b) };
            section = section.child(line(
                format!("{field}: {}  →  {}", empty(&old), empty(&new)),
                p,
            ));
        }
        body = body.child(section)
    }
    body
}
fn empty(v: &str) -> &str {
    if v.is_empty() { "—" } else { v }
}
fn search(s: &State, p: Theme, w: f32) -> El {
    let d = &s.desk;
    let q = Query::new(&d.term.text);
    let n = s.books.iter().filter(|b| q.matches(b)).count();
    let mut body=col().w(w).gap(10.).child(title("Search & smart shelves",p))
        .child(TextInput::new(&d.term).label("Search the whole library").placeholder("tag:history rating:>=4").width(Some(w))
            .on_edit(|s:&mut State|&mut s.desk.term).on_submit(|s:&mut State,tx|s.use_query(s.desk.term.text.clone(),s.order,tx))
            .build(&Kit::neutral(p.dark)).key("query"))
        .child(hint("Combine fields with spaces, quote phrases, exclude with a leading hyphen or separate alternatives with |.",p))
        .child(hint("title, author, format, tag, collection, status, favorite, series, volume, language, publisher, year, rating, isbn, description, missing",p))
        .child(hint("Example: format:epub series:\"The coast\" -status:finished year:>=2000",p))
        .child(label("Sort results by",15.,p.ink));
    for chunk in [
        ("Title", Sort::Title),
        ("Author", Sort::Author),
        ("Added", Sort::Added),
        ("Last read", Sort::Opened),
        ("Series", Sort::Series),
        ("Year", Sort::Year),
        ("Rating", Sort::Rating),
        ("Size", Sort::Size),
    ]
    .chunks(if w < 520. { 3 } else { 7 })
    {
        let mut bar = row().gap(4.);
        for &(name, sort) in chunk {
            bar = bar.child(choice(
                name,
                format!("sort-{name}"),
                s.order == sort,
                p,
                move |s, _| {
                    s.order = sort;
                    s.reverse = false;
                    s.refresh()
                },
            ))
        }
        body = body.child(bar);
    }
    body.child(primary(
        "run-query",
        &format!("Show {n} results"),
        p,
        |s, tx| s.use_query(s.desk.term.text.clone(), s.order, tx),
    ))
    .child(rule(p))
    .child(heading("Save this search", 20., p))
    .child(hint(
        "Smart shelves update as your library changes. Reusing a name replaces that search.",
        p,
    ))
    .child(
        TextInput::new(&d.name)
            .label("Smart shelf name")
            .placeholder("Shelf name")
            .width(Some(w))
            .on_edit(|s: &mut State| &mut s.desk.name)
            .build(&Kit::neutral(p.dark))
            .key("shelf-name"),
    )
    .child(
        action("save-query", "Save smart shelf", p, |s, tx| {
            s.organize_work(
                Work::Save(s.desk.name.text.clone(), Some(s.desk.term.text.clone())),
                tx,
            )
        })
        .border(1., p.line),
    )
    .child(shelves(s, p, true))
}
fn labels<'a>(b: &'a LibraryBook, category: &str) -> Vec<&'a str> {
    let d = &b.details;
    match category {
        "tag" => d.tags.iter().map(String::as_str).collect(),
        "collection" => d.collections.iter().map(String::as_str).collect(),
        "series" => vec![&d.series],
        "publisher" => vec![&d.publisher],
        "language" => vec![&d.language],
        "status" => vec![&d.status],
        "format" => b.stored.iter().map(String::as_str).collect(),
        _ => vec![],
    }
}
fn browse(s: &State, p: Theme, w: f32) -> El {
    let field = s.desk.category;
    let mut body = col()
        .w(w)
        .gap(9.)
        .child(title("Browse library", p))
        .child(hint(
            "Right-click a book to add it to a collection. Edit tags in Edit metadata.",
            p,
        ));
    for chunk in [
        ("collection", "Collections"),
        ("tag", "Tags"),
        ("series", "Series"),
        ("publisher", "Publishers"),
        ("language", "Languages"),
        ("format", "Formats"),
        ("status", "Reading status"),
    ]
    .chunks(if w < 510. { 2 } else { 4 })
    {
        let mut bar = row().gap(4.);
        for &(key, name) in chunk {
            bar = bar.child(choice(
                name,
                format!("browse-{key}"),
                field == key,
                p,
                move |s, _| {
                    s.desk.category = key;
                    s.desk.offset = 0
                },
            ))
        }
        body = body.child(bar)
    }
    let mut counts = BTreeMap::new();
    for b in &s.books {
        let mut seen = HashSet::new();
        for name in labels(b, field).into_iter().filter(|v| !v.is_empty()) {
            let k = fold(name);
            if seen.insert(k.clone()) {
                counts.entry(k).or_insert((name, 0)).1 += 1
            }
        }
    }
    if counts.is_empty() {
        return body.child(hint("No values assigned yet.", p));
    }
    body = body.child(page_controls(s, counts.len(), p));
    for (i, (name, n)) in counts
        .into_values()
        .enumerate()
        .skip(s.desk.offset)
        .take(25)
    {
        let target = name.to_owned();
        let mut bar = row().w_full().gap(6.).child(
            action(
                "open-label",
                &format!("{name}  ·  {n}"),
                p,
                move |s, tx| {
                    if field == "collection" {
                        s.open_library_view(
                            Filter::Collection(target.clone()),
                            String::new(),
                            Sort::Title,
                            tx,
                        );
                        return;
                    }
                    s.use_query(
                        tag_term(field, &target),
                        if field == "series" {
                            Sort::Series
                        } else {
                            Sort::Title
                        },
                        tx,
                    )
                },
            )
            .key(format!("label-{i}"))
            .fill(p.pane)
            .grow(1.)
            .shrink()
            .min_w(0.),
        );
        if matches!(field, "tag" | "collection" | "series") {
            let name = name.to_owned();
            bar = bar.child(
                action("manage", "Manage", p, move |s, tx| {
                    s.desk.label = name.clone();
                    s.desk.replacement = TextEdit::new(name.clone());
                    s.go(Page::Rename, tx)
                })
                .key(format!("manage-{i}")),
            )
        }
        body = body.child(bar)
    }
    body
}
fn rename(s: &State, p: Theme, w: f32) -> El {
    let d = &s.desk;
    col().w(w).gap(12.).child(title(&format!("Manage {} · {}",d.category,d.label),p))
        .child(hint("Choose a new name, an existing name to combine groups, or leave it blank to remove this label everywhere. Removing a series also clears volume numbers.",p))
        .child(TextInput::new(&d.replacement).label("New name").width(Some(w)).on_edit(|s:&mut State|&mut s.desk.replacement).build(&Kit::neutral(p.dark)).key("new-name"))
        .child(primary("rename-label","Review changes",p,|s,tx|{
            let field=s.desk.category;
            let old=fold(&s.desk.label);
            let new=s.desk.replacement.text.trim();
            if new.contains(',')&&field!="series"{s.desk.notice="Enter one name.".into();return}
            let mut items=Vec::new();
            for b in &s.books{
                let names=labels(b,field);
                if !names.iter().any(|n|fold(n)==old){continue}
                let mut patch=Patch::new();
                if field=="series"{
                    patch.insert("series".into(),new.into());
                    if new.is_empty(){patch.insert("volume".into(),String::new());}
                }else{
                    let updated=names.into_iter().map(|n|if fold(n)==old{new}else{n}).collect::<Vec<_>>().join(",");
                    patch.insert(format!("{field}s"),updated);
                }
                items.push((b.id.clone(),patch));
            }
            let work=if field=="collection"{Work::RenameCollection(items,old,new.to_owned())}else{Work::Plan(items)};
            s.organize_work(work,tx)
        }))
}
fn quality(s: &State, p: Theme, w: f32) -> El {
    let mut body = col()
        .w(w)
        .gap(10.)
        .child(title("Missing metadata", p))
        .child(hint(
            "Select a field to see matching editions. Some books have no ISBN or publication date.",
            p,
        ));
    let mut ids = vec![];
    let mut count = BTreeMap::new();
    for b in &s.books {
        let missing = b.details.missing(&b.author);
        if !missing.is_empty() {
            ids.push(b.id.clone())
        }
        for field in missing {
            *count.entry(field).or_insert(0) += 1;
        }
    }
    if ids.is_empty() {
        return body.child(line("All checked fields are filled.", p));
    }
    for (k, n) in count {
        let q = format!("missing:{k}");
        body = body.child(
            action(
                "missing",
                &format!("Missing {k}  ·  {n}"),
                p,
                move |s, tx| s.use_query(q.clone(), Sort::Title, tx),
            )
            .key(format!("missing-{k}"))
            .fill(p.pane),
        )
    }
    body.child(rule(p)).child(hint("Check local EPUB, KEPUB, FB2, DOCX and CBZ originals. Only blank fields are proposed. Review before saving.",p))
        .child(primary("fill-all","Check local files",p,move|s,tx|s.enrich(ids.clone(),tx)))
}
fn duplicates(s: &State, p: Theme, w: f32) -> El {
    let d = &s.desk;
    let pending = d.groups.iter().filter(|g| g.decision.is_empty()).count();
    let list: Vec<_> = d
        .groups
        .iter()
        .enumerate()
        .filter(|(_, g)| g.decision.is_empty() != d.reviewed)
        .collect();
    let mut body=col().w(w).gap(10.).child(title("Review duplicates",p))
        .child(hint("Shared file hashes, ISBNs, or similar titles with the same primary author are clues. Review each group before deciding.",p))
        .child(action("toggle-reviewed",&format!("{} pending  ·  {}",pending,if d.reviewed{"Show pending"}else{"Show reviewed groups"}),p,|s,_|{s.desk.reviewed = !s.desk.reviewed;s.desk.offset=0}).border(1.,p.line));
    if list.is_empty() {
        return body.child(line("No groups in this view.", p));
    }
    body = body.child(page_controls(s, list.len(), p));
    for (i, g) in list.into_iter().skip(d.offset).take(25) {
        let name = s
            .books
            .iter()
            .find(|b| b.id == g.ids[0])
            .map_or("Edition", |b| b.title.as_str());
        body = body
            .child(rule(p))
            .child(line(
                format!("{name}  ·  {} editions  {}", g.ids.len(), g.decision),
                p,
            ))
            .child(hint(g.reasons.join("  ·  "), p))
            .child(
                action("compare", "Compare editions", p, move |s, tx| {
                    s.desk.group = i;
                    s.go(Page::Compare, tx)
                })
                .key(format!("compare-{i}"))
                .fill(p.selected),
            )
    }
    body
}
fn compare(s: &State, p: Theme, w: f32) -> El {
    let g = &s.desk.groups[s.desk.group];
    let mut body=col().w(w).gap(10.).child(title("Compare editions",p)).child(line(g.reasons.join("  ·  "),p))
        .child(hint("These decisions only mark this group. All original files, copies and notes stay separate.",p));
    if g.ids.len() > 25 {
        body = body.child(page_controls(s, g.ids.len(), p))
    }
    for id in g.ids.iter().skip(s.desk.offset).take(25) {
        if let Some(b) = s.books.iter().find(|b| &b.id == id) {
            let id = id.clone();
            let mut card = col()
                .w_full()
                .gap(6.)
                .padding(14.)
                .fill(p.pane)
                .radius(6.)
                .child(heading(&b.title, 20., p).wrap_anywhere().w_full())
                .child(line(
                    format!(
                        "{}  ·  {}  ·  {} bytes  ·  {}",
                        author(b),
                        b.formats(),
                        b.source_size,
                        &id[..8]
                    ),
                    p,
                ));
            card = summary(card, b, p);
            body = body.child(
                card.child(hint(
                    format!(
                        "ISBN {}  {}",
                        empty(&b.details.isbn),
                        b.details.description.chars().take(240).collect::<String>()
                    ),
                    p,
                ))
                .child(
                    action("inspect-book", "Edit this edition", p, move |s, tx| {
                        s.open_edits(Some(id.clone()), tx)
                    })
                    .key(format!("inspect-{}", b.id))
                    .description(format!(
                        "Edit {} · {}",
                        b.title,
                        b.formats()
                    )),
                ),
            )
        }
    }
    body = body.child(
        action(
            "edit-group",
            "Organize these editions together",
            p,
            |s, tx| {
                s.desk.selected = s.desk.groups[s.desk.group].ids.iter().cloned().collect();
                s.open_edits(None, tx)
            },
        )
        .border(1., p.line),
    );
    for (decision, name) in [
        ("related", "Mark as related editions"),
        ("distinct", "Keep as distinct books"),
        ("", "Reopen review"),
    ] {
        if decision == g.decision {
            continue;
        }
        let fingerprint = g.fingerprint.clone();
        body = body.child(
            action("decision", name, p, move |s, tx| {
                s.organize_work(Work::Decide(fingerprint.clone(), decision.into()), tx)
            })
            .key(format!("decision-{decision}"))
            .border(1., p.line),
        )
    }
    body
}
pub(super) fn workspace(s: &State, p: Theme, width: f32) -> El {
    let d = &s.desk;
    let single = d.page == Page::Edit && !d.bulk;
    let w = (width - 36.).clamp(276., if single { 1120. } else { 690. });
    let mut header = row()
        .w_full()
        .h(56.)
        .px(12.)
        .gap(14.)
        .center_y()
        .fill(p.pane);
    if !d.busy || d.cancel.is_some() {
        header = header.child(action(
            "desk-back",
            if d.cancel.is_some() {
                "Cancel"
            } else if d.back.is_empty() {
                "‹ Library"
            } else {
                "‹ Back"
            },
            p,
            State::desk_back,
        ))
    }
    if single {
        if width >= 490. {
            header = header.child(heading("Edit metadata", 21., p));
        }
        header = header.child(el().grow(1.));
        if !d.busy {
            header = header.child(primary(
                "save-metadata",
                "Save changes",
                p,
                State::submit_edits,
            ));
        }
    } else {
        header = header
            .child(heading("Organizer", 21., p))
            .child(el().grow(1.))
            .child(label(s.count_label(), 14., p.soft));
    }
    let mut body = col().w(w).gap(14.).py(18.);
    if !d.notice.is_empty() {
        body = body.child(line(&d.notice, p).key("desk-notice"))
    }
    if !d.busy {
        body = body.child(
            match d.page {
                Page::Home => home(s, p, w),
                Page::Edit => edit(s, p, w),
                Page::Pick => pick(s, p, w),
                Page::Review => review(s, p, w),
                Page::Browse => browse(s, p, w),
                Page::Rename => rename(s, p, w),
                Page::Search => search(s, p, w),
                Page::Quality => quality(s, p, w),
                Page::Duplicates => duplicates(s, p, w),
                Page::Compare => compare(s, p, w),
            }
            .key(format!("desk-{:?}", d.page)),
        )
    }
    col().w_full().h_full().fill(p.paper).child(header).child(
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
