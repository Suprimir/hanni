//! The library tools. Each page shows the books it is about and asks one question.
use super::*;
use hanni_desktop::catalog::organizer::Group;
use rune_kit::glyphs;

const GAP: f32 = 12.;

/// Lay out equal cells in rows. The builder gets the width of a cell.
fn grid<T>(
    w: f32,
    least: f32,
    items: impl IntoIterator<Item = T>,
    build: impl Fn(T, f32) -> El,
) -> El {
    let cols = ((w + GAP) / (least + GAP)).floor().max(1.);
    let cell = ((w + GAP) / cols - GAP).floor();
    let mut rows = col().w(w).gap(GAP);
    let mut items = items.into_iter().peekable();
    while items.peek().is_some() {
        let mut bar = row().gap(GAP);
        for item in items.by_ref().take(cols as usize) {
            bar = bar.child(build(item, cell));
        }
        rows = rows.child(bar);
    }
    rows
}
/// Lay out choices of different lengths, starting a new row when one is full.
fn flow(w: f32, items: impl IntoIterator<Item = (usize, El)>) -> El {
    let mut rows = col().w(w).gap(8.);
    let mut bar = row().gap(8.);
    let mut used = 0.;
    for (chars, item) in items {
        let need = chars as f32 * 8.5 + 32.;
        if used > 0. && used + need > w {
            rows = rows.child(std::mem::replace(&mut bar, row().gap(8.)));
            used = 0.;
        }
        used += need;
        bar = bar.child(item);
    }
    rows.child(bar)
}
fn card(p: Theme) -> El {
    col()
        .padding(16.)
        .gap(10.)
        .radius(8.)
        .fill(p.pane)
        .border(1., p.line)
}
/// A main button that waits for something else to be filled in.
fn waiting(button: El, wait: bool) -> El {
    if wait {
        button.disabled(true).opacity(0.45)
    } else {
        button
    }
}
/// A card that is a button.
fn open_card(key: String, name: &str, p: Theme, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    card(p)
        .key(key)
        .role("button")
        .label(name.to_owned())
        .focusable(true)
        .press_on_return()
        .focus_ring(2., -2., p.focus)
        .hover(p.selected)
        .on_press(f)
}
fn strong(value: impl Into<String>, size: f32, p: Theme) -> El {
    label(value, size, p.ink).font(TextStyle::new(size, 620.))
}
fn intro(name: &str, about: &str, p: Theme) -> El {
    col()
        .w_full()
        .gap(6.)
        .pb(6.)
        .child(title(name, p))
        .child(hint(about, p))
}
/// Good news, or nothing to do.
pub(in crate::view) fn all_clear(name: &str, about: &str, p: Theme) -> El {
    card(p)
        .w_full()
        .py(34.)
        .center()
        .child(rune::icon(&glyphs::CIRCLE_CHECK, 40.).color(p.accent))
        .child(strong(name, 17., p))
        .child(label(about, 14., p.soft))
}
pub(in crate::view) fn books_count(n: usize) -> String {
    if n == 1 {
        "1 book".into()
    } else {
        format!("{n} books")
    }
}
/// The first covers of a group, and how many more there are.
fn covers(s: &State, books: &[&LibraryBook], most: usize, w: f32, p: Theme) -> El {
    let mut bar = row().gap(7.).center_y();
    for b in books.iter().take(most) {
        bar = bar.child(cover(s, b, w, p));
    }
    if books.len() > most {
        bar = bar.child(label(format!("+{}", books.len() - most), 14., p.soft));
    }
    bar
}
fn tile(s: &State, b: &LibraryBook, w: f32, p: Theme) -> El {
    col()
        .w(w)
        .gap(4.)
        .child(tile_cover(s, b, w, p))
        .child(el().h(2.))
        .child(strong(&b.title, 14., p).w(w))
        .child(label(author(b), 13., p.soft).w(w))
}
fn ids<'a>(s: &'a State, ids: &[String]) -> Vec<&'a LibraryBook> {
    ids.iter()
        .filter_map(|id| s.books.iter().find(|b| b.id == *id))
        .collect()
}
fn paging(s: &State, total: usize, p: Theme) -> Option<El> {
    (total > 25).then(|| page_controls(s, total, p))
}

// ---- Duplicates ----

/// Why the books may be the same, without the evidence itself.
fn reasons(g: &Group) -> String {
    g.reasons
        .iter()
        .map(|r| {
            if r.starts_with("Matching") {
                "Identical file"
            } else if r.starts_with("Same ISBN") {
                "Same ISBN"
            } else {
                "Same title and author"
            }
        })
        .collect::<Vec<_>>()
        .join("  ·  ")
}
pub(super) fn duplicates(s: &State, p: Theme, w: f32) -> El {
    let d = &s.desk;
    let pending = d.groups.iter().filter(|g| g.decision.is_empty()).count();
    let mut body = col().w(w).gap(GAP).child(intro(
        "Find duplicates",
        "These books look alike. Open a group to compare them and decide.",
        p,
    ));
    let mut tabs = row().gap(8.);
    for (reviewed, name, n) in [
        (false, "To review", pending),
        (true, "Reviewed", d.groups.len() - pending),
    ] {
        tabs = tabs.child(choice(
            &format!("{name}  {n}"),
            format!("groups-{reviewed}"),
            d.reviewed == reviewed,
            p,
            move |s, _| {
                s.desk.reviewed = reviewed;
                s.desk.offset = 0
            },
        ));
    }
    body = body.child(tabs);
    let list: Vec<_> = d
        .groups
        .iter()
        .enumerate()
        .filter(|(_, g)| g.decision.is_empty() != d.reviewed)
        .collect();
    if list.is_empty() {
        return body.child(if d.reviewed {
            all_clear(
                "Nothing reviewed yet",
                "The groups you decide on appear here.",
                p,
            )
        } else {
            all_clear("No duplicates to review", "Every book looks different.", p)
        });
    }
    body = body.children(paging(s, list.len(), p));
    let shown = list.into_iter().skip(d.offset).take(25);
    body.child(grid(w, 330., shown, |(i, g), cw| {
        let books = ids(s, &g.ids);
        let name = books.first().map_or("Books", |b| b.title.as_str());
        let answer = match g.decision.as_str() {
            "related" => "Same book  ·  ",
            "distinct" => "Different books  ·  ",
            _ => "",
        };
        open_card(format!("compare-{i}"), name, p, move |s, tx| {
            s.desk.group = i;
            s.go(Page::Compare, tx)
        })
        .w(cw)
        .child(covers(s, &books, 4, 58., p))
        .child(strong(name, 15., p))
        .child(label(
            format!("{answer}{}  ·  {}", books_count(g.ids.len()), reasons(g)),
            13.,
            p.soft,
        ))
    }))
}
pub(super) fn compare(s: &State, p: Theme, w: f32) -> El {
    let g = &s.desk.groups[s.desk.group];
    let books = ids(s, &g.ids);
    let facts = |b: &LibraryBook| {
        [
            ("Format", b.formats()),
            ("Size", studio::size(b.source_size)),
            ("Year", year(s, b)),
            ("Publisher", empty(&b.details.publisher).to_owned()),
            ("Language", language(&b.details.language)),
            ("ISBN", empty(&b.details.isbn).to_owned()),
        ]
    };
    let first = books.first().map(|b| facts(b));
    let differs: Vec<bool> = (0..6)
        .map(|i| {
            first
                .as_ref()
                .is_some_and(|f| books.iter().any(|b| facts(b)[i].1 != f[i].1))
        })
        .collect();
    let mut body = col()
        .w(w)
        .gap(GAP)
        .child(intro(
            "Are these the same book?",
            &format!("{}. What differs between them stands out.", reasons(g)),
            p,
        ))
        .children(paging(s, books.len(), p));
    let shown = books.iter().skip(s.desk.offset).take(25);
    body = body.child(grid(w, 240., shown, |b, cw| {
        let id = b.id.clone();
        let inner = cw - 32.;
        let mut card = card(p)
            .w(cw)
            .child(tile_cover(s, b, 110_f32.min(inner), p))
            .child(strong(&b.title, 16., p).w(inner))
            .child(label(author(b), 14., p.soft).w(inner));
        for ((name, value), differs) in facts(b).into_iter().zip(&differs) {
            let value = if *differs {
                strong(value, 13., p)
            } else {
                label(value, 13., p.soft)
            };
            card = card.child(
                row()
                    .w(inner)
                    .gap(8.)
                    .child(label(name, 13., p.soft).w(74.))
                    .child(value.grow(1.).shrink().min_w(0.)),
            );
        }
        card.child(
            action("inspect-book", "Edit details", p, move |s, tx| {
                s.open_edits(Some(id.clone()), tx)
            })
            .key(format!("inspect-{}", b.id))
            .description(format!("Edit {} · {}", b.title, b.formats()))
            .border(1., p.line),
        )
    }));
    let mut answers = Vec::new();
    for (decision, name) in [
        ("related", "Yes, the same book"),
        ("distinct", "No, different books"),
        ("", "Decide later"),
    ] {
        if decision == g.decision {
            continue;
        }
        let fingerprint = g.fingerprint.clone();
        let decide = move |s: &mut State, tx: &mut Tx| {
            s.organize_work(Work::Decide(fingerprint.clone(), decision.into()), tx)
        };
        let button = if decision.is_empty() {
            action("decision", name, p, decide).border(1., p.line)
        } else {
            primary("decision", name, p, decide)
        };
        answers.push((name.len(), button.key(format!("decision-{decision}"))));
    }
    let together = "Edit them together";
    answers.push((
        together.len(),
        action("edit-group", together, p, |s, tx| {
            s.desk.selected = s.desk.groups[s.desk.group].ids.iter().cloned().collect();
            s.open_edits(None, tx)
        })
        .border(1., p.line),
    ));
    body.child(flow(w, answers)).child(hint(
        "Your answer only marks the group. The books and their files stay in the library.",
        p,
    ))
}

// ---- Missing details ----

pub(super) fn quality(s: &State, p: Theme, w: f32) -> El {
    let mut lacking = vec![];
    let mut fields: BTreeMap<&str, Vec<&LibraryBook>> = BTreeMap::new();
    for b in &s.books {
        let missing = b.details.missing(&b.author);
        if !missing.is_empty() {
            lacking.push(b.id.clone())
        }
        for field in missing {
            fields.entry(field).or_default().push(b);
        }
    }
    let body = col().w(w).gap(GAP).child(intro(
        "Missing details",
        "See what your books lack, and let Hanni look for it.",
        p,
    ));
    if lacking.is_empty() {
        return body.child(all_clear(
            "Nothing is missing",
            "Every book has all its details.",
            p,
        ));
    }
    let total = s.books.len().max(1);
    let body = body.child(
        card(p)
            .w(w)
            .child(strong("Fill them in from the books", 16., p))
            .child(hint(
                "Many files carry these details inside. Hanni reads your own files, without going online, and shows you what it finds before saving.",
                p,
            ))
            .child(row().child(primary(
                "fill-all",
                &format!("Look in {}", books_count(lacking.len())),
                p,
                move |s, tx| s.enrich(lacking.clone(), tx),
            ))),
    );
    body.child(grid(w, 260., fields, |(field, books), cw| {
        let name = match field {
            "isbn" => "ISBN",
            "author" => "Author",
            "language" => "Language",
            "year" => "Year",
            "publisher" => "Publisher",
            _ => "Description",
        };
        let inner = cw - 32.;
        let have = (total - books.len()) as f32 / total as f32;
        let q = format!("missing:{field}");
        open_card(
            format!("missing-{field}"),
            &format!("{name}, missing in {}", books_count(books.len())),
            p,
            move |s, tx| s.use_query(q.clone(), Sort::Title, tx),
        )
        .w(cw)
        .child(
            row()
                .w(inner)
                .center_y()
                .child(strong(name, 15., p).grow(1.))
                .child(label(
                    format!("{} without it", books_count(books.len())),
                    13.,
                    p.soft,
                )),
        )
        .child(
            row()
                .w(inner)
                .h(6.)
                .radius(3.)
                .fill(p.line)
                .child(el().w(inner * have).h(6.).radius(3.).fill(p.accent)),
        )
        .child(covers(s, &books, 5, 34., p))
    }))
}

// ---- Changes to review ----

fn readable(field: &str, value: &str) -> String {
    match (field, value) {
        (_, "") => "Empty".into(),
        ("Favorite", "true") => "Yes".into(),
        ("Favorite", _) => "No".into(),
        ("Reading status", v) => status_name(v),
        ("Language code", v) => language(v),
        ("Rating", v) => "★".repeat(v.parse().unwrap_or(0)),
        (_, v) => v.into(),
    }
}
pub(super) fn review(s: &State, p: Theme, w: f32) -> El {
    let d = &s.desk;
    let body = col().w(w).gap(GAP);
    let Some(plan) = &d.plan else { return body };
    let changes = plan.changes();
    let n = books_count(changes.len());
    let about = format!("{n} will change in your library. The files stay as they are.");
    let apply = primary("apply-edits", "Save changes", p, |s, tx| {
        if let Some(plan) = s.desk.plan.take() {
            s.organize_work(Work::Apply(plan), tx)
        }
    });
    // Books with the same change share a card.
    let mut groups: Vec<(Vec<_>, Vec<_>)> = Vec::new();
    for c in changes.iter().skip(d.offset).take(25) {
        let diff = c.differences();
        match groups.iter_mut().find(|(other, _)| *other == diff) {
            Some((_, list)) => list.push(c),
            None => groups.push((diff, vec![c])),
        }
    }
    let mut body = body
        .child(intro("Save these changes?", &about, p))
        .child(row().child(apply))
        .children(paging(s, changes.len(), p));
    let inner = w - 32.;
    for (diff, list) in groups {
        let mut section = card(p).w(w);
        let mut lines = col().gap(8.);
        let one = list.len() == 1;
        let lw = if one { inner - 74. } else { inner };
        for (field, old, new) in diff {
            let chip = |value: String, fill: Color, ink: Color| {
                row().px(9.).py(4.).radius(5.).fill(fill).shrink().child(
                    text(value)
                        .font(TextStyle::new(13., 450.).lh(18.))
                        .color(ink)
                        .wrap_anywhere()
                        .shrink(),
                )
            };
            lines = lines.child(label(field, 13., p.soft)).child(
                row()
                    .w(lw)
                    .gap(9.)
                    .center_y()
                    .child(chip(readable(field, &old), p.rail, p.soft))
                    .child(rune::icon(&glyphs::ARROW_RIGHT, 15.).color(p.soft))
                    .child(chip(readable(field, &new), p.selected, p.ink)),
            );
        }
        let book = |id: &str| s.books.iter().find(|b| b.id == id);
        if one {
            let c = list[0];
            let mut bar = row().w(inner).gap(16.);
            if let Some(b) = book(&c.before().id) {
                bar = bar.child(cover(s, b, 58., p));
            }
            section = section.child(
                bar.child(
                    col()
                        .w(lw)
                        .gap(10.)
                        .child(strong(&c.before().title, 16., p).w(lw))
                        .child(lines),
                ),
            );
        } else {
            let books: Vec<_> = list.iter().filter_map(|c| book(&c.before().id)).collect();
            section = section
                .child(strong(books_count(list.len()), 16., p))
                .child(lines)
                .child(grid(inner, 84., books, |b, cw| tile(s, b, cw, p)));
        }
        body = body.child(section)
    }
    body
}

// ---- Several books ----

pub(super) fn pick(s: &State, p: Theme, w: f32) -> El {
    let d = &s.desk;
    let q = Query::new(&d.pick_search.text);
    let list: Vec<_> = s
        .visible
        .iter()
        .map(|&i| &s.books[i])
        .filter(|b| q.matches(b))
        .collect();
    let n = d.selected.len();
    let mut bar = vec![(
        10,
        action("all", "Select all", p, move |s, _| {
            let q = Query::new(&s.desk.pick_search.text);
            s.desk.selected.extend(
                s.visible
                    .iter()
                    .map(|&i| &s.books[i])
                    .filter(|b| q.matches(b))
                    .map(|b| b.id.clone()),
            )
        })
        .border(1., p.line),
    )];
    if n > 0 {
        bar.push((
            5,
            action("none", "Clear", p, |s, _| s.desk.selected.clear()).border(1., p.line),
        ));
        bar.push((
            24,
            action("batch-fill", "Fill in missing details", p, |s, tx| {
                s.enrich(s.desk.selected.iter().cloned().collect(), tx)
            })
            .border(1., p.line),
        ));
        bar.push((
            15,
            primary(
                "batch-edit",
                &format!("Edit {}", books_count(n)),
                p,
                |s, tx| s.open_edits(None, tx),
            ),
        ));
    }
    let body = col()
        .w(w)
        .gap(GAP)
        .child(intro(
            "Edit several books",
            &if n == 0 {
                "Select the books you want to change together.".to_owned()
            } else {
                format!(
                    "{} selected. Searching keeps your selection.",
                    books_count(n)
                )
            },
            p,
        ))
        .child(
            TextInput::new(&d.pick_search)
                .label("Search these books")
                .placeholder("Search these books")
                .width(Some(w))
                .on_edit(|s: &mut State| &mut s.desk.pick_search)
                .on_change(|s: &mut State, _| s.desk.offset = 0)
                .build(&kit(p))
                .key("pick-search"),
        )
        .child(flow(w, bar))
        .children(paging(s, list.len(), p));
    let shown = list.into_iter().skip(d.offset).take(25);
    body.child(grid(w, 118., shown, |b, cw| {
        let id = b.id.clone();
        let on = d.selected.contains(&id);
        let mark = el()
            .absolute(13., 13.)
            .size(24., 24.)
            .radius(12.)
            .center()
            .fill(if on { p.accent } else { p.paper })
            .border(1.5, if on { p.accent } else { p.soft });
        let mark = if on {
            mark.child(rune::icon(&glyphs::CHECK, 15.).color(p.on))
        } else {
            mark
        };
        let mut cell = col()
            .key(format!("pick-{id}"))
            .w(cw)
            .padding(8.)
            .radius(8.)
            .role("checkbox")
            .label(format!("{}, {}", b.title, author(b)))
            .description(if on { "Selected" } else { "Not selected" })
            .focusable(true)
            .press_on_return()
            .focus_ring(2., -2., p.focus)
            .hover(p.pane)
            .on_press(move |s: &mut State, _: &mut Tx| {
                if !s.desk.selected.remove(&id) {
                    s.desk.selected.insert(id.clone());
                }
            });
        if on {
            cell = cell.fill(p.selected).hover(p.selected);
        }
        cell.child(tile(s, b, cw - 16., p)).child(mark)
    }))
}

/// Names already in use, to add to the field or take out of it with one press.
fn suggestions(s: &State, p: Theme, w: f32, field: &'static str, label: &str) -> Option<El> {
    let written = s.desk.fields.get(field).map_or("", |e| &e.text);
    let parts = |text: &str| -> Vec<String> {
        text.split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(String::from)
            .collect()
    };
    let current = parts(written);
    let all = names(s, label);
    (!all.is_empty() && !s.desk.clear.contains(field)).then(|| {
        flow(
            w,
            all.into_iter().take(12).enumerate().map(|(i, (name, _))| {
                let on = current.iter().any(|v| fold(v) == fold(&name));
                let chars = name.chars().count();
                let shown = name.clone();
                let pill = choice(&shown, format!("{field}-{i}"), on, p, move |s, _| {
                    let edit = s.desk.fields.entry(field.into()).or_default();
                    let mut list = parts(&edit.text);
                    if on {
                        list.retain(|v| fold(v) != fold(&name));
                    } else {
                        list.push(name.clone());
                    }
                    *edit = TextEdit::new(list.join(", "));
                });
                (chars, pill)
            }),
        )
    })
}
pub(super) fn several(s: &State, p: Theme, w: f32) -> El {
    let d = &s.desk;
    let books: Vec<_> = s
        .books
        .iter()
        .filter(|b| d.selected.contains(&b.id))
        .collect();
    let inner = w - 32.;
    let group = |name: &str| card(p).w(w).gap(14.).child(strong(name, 16., p));
    let modes = [
        ("add", "Add"),
        ("remove", "Take out"),
        ("set", "Replace all"),
    ]
    .map(|(mode, name)| {
        let pill = choice(
            name,
            format!("mode-{mode}"),
            d.mode == mode,
            p,
            move |s, _| s.desk.mode = mode.into(),
        );
        (name.len(), pill)
    });
    let fields = |mut card: El, keys: &[&'static str]| {
        for &k in keys {
            card = card.child(edit_field(s, p, inner, k));
        }
        card
    };
    col()
        .w(w)
        .gap(GAP)
        .child(intro(
            &format!("Edit {}", books_count(books.len())),
            "Fill in only what you want to change. Everything else stays as it is.",
            p,
        ))
        .child(covers(s, &books, ((w - 40.) / 65.) as usize, 58., p))
        .child(
            group("Tags and collections")
                .child(flow(inner, modes))
                .child(edit_field(s, p, inner, "tags"))
                .children(suggestions(s, p, inner, "tags", "tag"))
                .child(edit_field(s, p, inner, "collections"))
                .children(suggestions(s, p, inner, "collections", "collection")),
        )
        .child(fields(
            group("Your reading"),
            &["status", "rating", "favorite"],
        ))
        .child(fields(
            group("About the books"),
            &[
                "author",
                "series",
                "volume",
                "publisher",
                "year",
                "language",
                "description",
            ],
        ))
}

// ---- Labels ----

fn status_name(value: &str) -> String {
    READING_STATUSES
        .iter()
        .find(|(k, _)| *k == value)
        .map_or(value, |(_, name)| name)
        .to_owned()
}
/// The name of a language, or its code when it is not a common one.
fn language(code: &str) -> String {
    let name = match code.split('-').next().unwrap_or_default() {
        "" => return "—".into(),
        "ar" => "Arabic",
        "ca" => "Catalan",
        "de" => "German",
        "en" => "English",
        "es" => "Spanish",
        "eu" => "Basque",
        "fr" => "French",
        "gl" => "Galician",
        "it" => "Italian",
        "ja" => "Japanese",
        "ko" => "Korean",
        "la" => "Latin",
        "nl" => "Dutch",
        "pl" => "Polish",
        "pt" => "Portuguese",
        "ru" => "Russian",
        "zh" => "Chinese",
        _ => return code.into(),
    };
    match code.split_once('-') {
        Some((_, region)) => format!("{name} ({})", region.to_uppercase()),
        None => name.into(),
    }
}
fn holders<'a>(s: &'a State, field: &str, name: &str) -> Vec<&'a LibraryBook> {
    let name = fold(name);
    s.books
        .iter()
        .filter(|b| labels(b, field).iter().any(|v| fold(v) == name))
        .collect()
}
fn names(s: &State, field: &str) -> Vec<(String, usize)> {
    super::home::count(s.books.iter().flat_map(|b| labels(b, field)))
}
pub(super) fn browse(s: &State, p: Theme, w: f32) -> El {
    let field = s.desk.category;
    let tabs = [
        ("collection", "Collections"),
        ("tag", "Tags"),
        ("series", "Series"),
        ("publisher", "Publishers"),
        ("language", "Languages"),
        ("format", "Formats"),
        ("status", "Reading status"),
    ]
    .map(|(key, name)| {
        (
            name.len(),
            choice(
                name,
                format!("browse-{key}"),
                field == key,
                p,
                move |s, _| {
                    s.desk.category = key;
                    s.desk.offset = 0
                },
            ),
        )
    });
    let body = col()
        .w(w)
        .gap(GAP)
        .child(intro(
            "Labels",
            "Everything your books are grouped by. Open one to see its books, or use the pencil to rename it.",
            p,
        ))
        .child(flow(w, tabs));
    let all = names(s, field);
    if all.is_empty() {
        return body.child(all_clear(
            "Nothing here yet",
            "Right-click a book to add it to a collection or edit its details.",
            p,
        ));
    }
    let total = all.len();
    let shown = all.into_iter().enumerate().skip(s.desk.offset).take(25);
    body.children(paging(s, total, p))
        .child(grid(w, 260., shown, |(i, (name, n)), cw| {
            let shown = match field {
                "status" => status_name(&name),
                "language" => language(&name),
                "format" => name.to_uppercase(),
                _ => name.clone(),
            };
            let target = name.clone();
            let mut head = row().w(cw - 32.).h(30.).center_y().gap(8.);
            if field == "collection" {
                head = head.child(collections::badge(s, &name, p, 18.));
            }
            head = head
                .child(strong(&shown, 15., p).shrink().min_w(0.))
                .child(label(n.to_string(), 13., p.soft))
                .child(el().grow(1.));
            let books = holders(s, field, &name);
            let mut cell = el().w(cw);
            let open = open_card(
                format!("label-{i}"),
                &format!("{shown}, {}", books_count(n)),
                p,
                move |s, tx| match field {
                    "collection" => s.open_label(Filter::Collection(target.clone()), tx),
                    "series" => s.open_label(Filter::Series(target.clone()), tx),
                    "tag" => s.open_label(Filter::Tag(target.clone()), tx),
                    _ => s.use_query(tag_term(field, &target), Sort::Title, tx),
                },
            )
            .w(cw)
            .child(head)
            .child(covers(s, &books, 4, 42., p));
            cell = cell.child(open);
            if matches!(field, "tag" | "collection" | "series") {
                cell = cell.child(
                    button("manage", &format!("Rename {name}"), p, move |s, tx| {
                        s.desk.label = name.clone();
                        s.desk.replacement = TextEdit::new(name.clone());
                        s.go(Page::Rename, tx)
                    })
                    .key(format!("manage-{i}"))
                    .help("Rename, combine or remove")
                    .absolute(cw - 46., 13.)
                    .size(34., 34.)
                    .px(0.)
                    .child(rune::icon(&EDIT, 17.).color(p.soft)),
                );
            }
            cell
        }))
}
fn relabel(s: &mut State, new: String, tx: &mut Tx) {
    let field = s.desk.category;
    let old = fold(&s.desk.label);
    let new = new.trim();
    if new.contains(',') && field != "series" {
        s.desk.notice = "Use a name without commas.".into();
        return;
    }
    let mut items = Vec::new();
    for b in &s.books {
        let names = labels(b, field);
        if !names.iter().any(|n| fold(n) == old) {
            continue;
        }
        let mut patch = Patch::new();
        if field == "series" {
            patch.insert("series".into(), new.into());
            if new.is_empty() {
                patch.insert("volume".into(), String::new());
            }
        } else {
            let updated = names
                .into_iter()
                .map(|n| if fold(n) == old { new } else { n })
                .collect::<Vec<_>>()
                .join(",");
            patch.insert(format!("{field}s"), updated);
        }
        items.push((b.id.clone(), patch));
    }
    let work = if field == "collection" {
        Work::RenameCollection(items, old, new.to_owned())
    } else {
        Work::Plan(items)
    };
    s.organize_work(work, tx)
}
pub(super) fn rename(s: &State, p: Theme, w: f32) -> El {
    let d = &s.desk;
    let field = d.category;
    let books = holders(s, field, &d.label);
    let new = fold(d.replacement.text.trim());
    let others: Vec<_> = names(s, field)
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| fold(name) != fold(&d.label))
        .collect();
    let target = others.iter().find(|name| fold(name) == new);
    let blank = new.is_empty();
    let mut body = col()
        .w(w)
        .gap(GAP)
        .child(intro(
            &d.label,
            &format!(
                "This {field} is on {}. You can review the change before it is saved.",
                books_count(books.len())
            ),
            p,
        ))
        .child(covers(s, &books, ((w - 40.) / 65.) as usize, 58., p))
        .child(strong("New name", 15., p).pt(8.))
        .child(
            TextInput::new(&d.replacement)
                .label("New name")
                .width(Some(w))
                .on_edit(|s: &mut State| &mut s.desk.replacement)
                .on_submit(|s: &mut State, tx| {
                    if !s.desk.replacement.text.trim().is_empty() {
                        relabel(s, s.desk.replacement.text.clone(), tx)
                    }
                })
                .build(&kit(p))
                .key("new-name"),
        );
    if !others.is_empty() {
        body = body
            .child(hint(
                format!("Or choose another {field} to put these books in it:"),
                p,
            ))
            .child(flow(
                w,
                others.iter().take(12).enumerate().map(|(i, name)| {
                    let to = name.clone();
                    let pill = choice(
                        name,
                        format!("combine-{i}"),
                        fold(name) == new,
                        p,
                        move |s, _| s.desk.replacement = TextEdit::new(to.clone()),
                    );
                    (name.chars().count(), pill)
                }),
            ));
    }
    let verb = match target {
        Some(name) => format!("Combine with {name}"),
        None => "Rename".into(),
    };
    body.child(row().pt(4.).child(waiting(
        primary("rename-label", &verb, p, |s, tx| {
            if !s.desk.replacement.text.trim().is_empty() {
                relabel(s, s.desk.replacement.text.clone(), tx)
            }
        }),
        blank,
    )))
    .child(rule(p))
    .child(hint(
        if field == "series" {
            "Not needed any more? The books stay in the library and lose their volume number."
        } else {
            "Not needed any more? The books stay in the library."
        },
        p,
    ))
    .child(
        row().child(
            button("remove-label", "Remove it", p, |s, tx| {
                relabel(s, String::new(), tx)
            })
            .border(1., p.rust)
            .child(label(
                format!("Remove from {}", books_count(books.len())),
                14.,
                p.rust,
            )),
        ),
    )
}

// ---- Smart shelves ----

/// Add a condition to a search or take it out. Only one of a group stays.
fn toggle(query: &str, term: &str, group: &[String]) -> String {
    let on = has(query, term);
    let mut padded = format!(" {} ", query.trim());
    for other in group {
        padded = padded.replace(&format!(" {other} "), " ");
    }
    let mut out = padded.trim().to_owned();
    if !on {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(term);
    }
    out
}
fn has(query: &str, term: &str) -> bool {
    format!(" {} ", query.trim()).contains(&format!(" {term} "))
}
pub(super) fn search(s: &State, p: Theme, w: f32) -> El {
    let d = &s.desk;
    let q = Query::new(&d.term.text);
    let blank = d.term.text.trim().is_empty();
    let found: Vec<_> = s.books.iter().filter(|b| !blank && q.matches(b)).collect();
    let mut groups: Vec<(&str, Vec<(String, String)>)> = vec![
        (
            "Reading status",
            READING_STATUSES
                .iter()
                .map(|(k, name)| (name.to_string(), format!("status:{k}")))
                .collect(),
        ),
        (
            "Rating",
            [3, 4, 5]
                .map(|n| {
                    let more = if n < 5 { " or more" } else { "" };
                    (format!("{}{more}", "★".repeat(n)), format!("rating:>={n}"))
                })
                .into(),
        ),
        (
            "Favorites",
            vec![("♥ Only favorites".into(), "favorite:true".into())],
        ),
    ];
    for (name, field) in [
        ("Tags", "tag"),
        ("Collections", "collection"),
        ("Format", "format"),
    ] {
        let values: Vec<_> = names(s, field)
            .into_iter()
            .take(10)
            .map(|(v, _)| {
                let term = tag_term(field, &v);
                (
                    if field == "format" {
                        v.to_uppercase()
                    } else {
                        v
                    },
                    term,
                )
            })
            .collect();
        if !values.is_empty() {
            groups.push((name, values));
        }
    }
    let mut body = col().w(w).gap(GAP).child(intro(
        "Smart shelves",
        "Choose what a shelf shows. It keeps itself up to date as you add and read books.",
        p,
    ));
    for (name, values) in groups {
        let terms: Vec<_> = values.iter().map(|(_, term)| term.clone()).collect();
        let pills = values.into_iter().map(|(shown, term)| {
            let on = has(&d.term.text, &term);
            let terms = terms.clone();
            let key = format!("when-{term}");
            let pill = choice(&shown, key, on, p, move |s, _| {
                s.desk.term = TextEdit::new(toggle(&s.desk.term.text, &term, &terms))
            });
            (shown.chars().count(), pill)
        });
        body = body
            .child(label(name, 13., p.soft))
            .child(flow(w, pills.collect::<Vec<_>>()));
    }
    let wide = ((w - 72.) / 57.) as usize;
    let preview = if blank {
        card(p).w(w).child(label(
            "Choose something above to see the books here.",
            14.,
            p.soft,
        ))
    } else {
        let mut preview = card(p).w(w).child(
            row()
                .center_y()
                .child(strong(books_count(found.len()), 15., p).grow(1.))
                .child(action("run-query", "Show in library", p, |s, tx| {
                    s.use_query(s.desk.term.text.clone(), s.order, tx)
                })),
        );
        if !found.is_empty() {
            preview = preview.child(covers(s, &found, wide, 50., p));
        }
        preview
    };
    body = body
        .child(preview)
        .child(
            TextInput::new(&d.name)
                .label("Shelf name")
                .placeholder("Shelf name")
                .width(Some(w))
                .on_edit(|s: &mut State| &mut s.desk.name)
                .on_submit(save_shelf)
                .build(&kit(p))
                .key("shelf-name"),
        )
        .child(row().child(waiting(
            primary("save-query", "Save shelf", p, save_shelf),
            blank || d.name.text.trim().is_empty(),
        )))
        .child(rule(p))
        .child(label("Or write the search yourself", 13., p.soft))
        .child(
            TextInput::new(&d.term)
                .label("Search the whole library")
                .placeholder("tag:history rating:>=4")
                .width(Some(w))
                .on_edit(|s: &mut State| &mut s.desk.term)
                .on_submit(|s: &mut State, tx| s.use_query(s.desk.term.text.clone(), s.order, tx))
                .build(&kit(p))
                .key("query"),
        )
        .child(hint(
            "For example: year:>=2000 -status:finished. The user guide lists every field.",
            p,
        ));
    if s.shelves.is_empty() {
        return body;
    }
    let shelves = s.shelves.iter().enumerate();
    body.child(strong("Your shelves", 16., p).pt(8.))
        .child(grid(w, 260., shelves, |(i, (name, query)), cw| {
            let q = Query::new(query);
            let books: Vec<_> = s.books.iter().filter(|b| q.matches(b)).collect();
            let (open, gone) = (query.clone(), name.clone());
            el().w(cw)
                .child(
                    open_card(
                        format!("shelf-{i}"),
                        &format!("{name}, {}", books_count(books.len())),
                        p,
                        move |s, tx| s.use_query(open.clone(), Sort::Title, tx),
                    )
                    .w(cw)
                    .child(
                        row()
                            .w(cw - 72.)
                            .h(30.)
                            .center_y()
                            .gap(8.)
                            .child(strong(name, 15., p).shrink().min_w(0.))
                            .child(label(books.len().to_string(), 13., p.soft)),
                    )
                    .child(covers(s, &books, 4, 42., p)),
                )
                .child(
                    button(
                        "forget",
                        &format!("Remove smart shelf {name}"),
                        p,
                        move |s, tx| s.organize_work(Work::Save(gone.clone(), None), tx),
                    )
                    .key(format!("forget-{i}"))
                    .help("Remove shelf")
                    .absolute(cw - 46., 13.)
                    .size(34., 34.)
                    .px(0.)
                    .child(rune::icon(&glyphs::CLOSE, 15.).color(p.soft)),
                )
        }))
}
fn save_shelf(s: &mut State, tx: &mut Tx) {
    if s.desk.name.text.trim().is_empty() || s.desk.term.text.trim().is_empty() {
        return;
    }
    s.organize_work(
        Work::Save(s.desk.name.text.clone(), Some(s.desk.term.text.clone())),
        tx,
    )
}

#[test]
fn conditions_of_a_shelf_turn_on_and_off() {
    let status = ["status:reading", "status:finished"].map(String::from);
    let q = toggle("", "status:reading", &status);
    assert_eq!(q, "status:reading");
    // A book has one status, so a second one takes its place.
    let q = toggle(&q, "status:finished", &status);
    assert_eq!(q, "status:finished");
    let tag = tag_term("tag", "Science fiction");
    let q = toggle(&q, &tag, std::slice::from_ref(&tag));
    assert_eq!(q, r#"status:finished tag:"Science fiction""#);
    assert!(has(&q, &tag) && !has(&q, "status:reading"));
    assert_eq!(toggle(&q, "status:finished", &status), tag);
}

#[test]
fn every_tool_fits_the_window() {
    use hanni_desktop::catalog::Catalog;
    use rune::{Env, Runtime};
    let dir = tempfile::tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let long = "A rather long title that does not fit in a narrow window";
    for (i, name) in ["Alpha", "Beta", long].iter().enumerate() {
        let path = dir.path().join(format!("{name}.txt"));
        std::fs::write(&path, format!("{name} {i}")).unwrap();
        let plan = db.plan_import(&path).unwrap();
        db.commit_import(plan).unwrap();
    }
    let ids: Vec<_> = db
        .library_books()
        .unwrap()
        .into_iter()
        .map(|b| b.id)
        .collect();
    let patch = |tags: &str| -> Patch {
        [("tags", tags), ("isbn", "9780306406157"), ("series", long)]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into()
    };
    let same: Vec<_> = ids
        .iter()
        .map(|id| (id.clone(), patch("One, Two")))
        .collect();
    let plan = db.plan_edits(&same).unwrap();
    db.commit_edits(plan).unwrap();
    let books = db.library_books().unwrap();
    let groups = db.duplicate_groups(&books).unwrap();
    assert_eq!(groups.len(), 1);
    for width in [330., 700., 1280.] {
        for page in [
            Page::Home,
            Page::Duplicates,
            Page::Compare,
            Page::Quality,
            Page::Review,
            Page::Pick,
            Page::Browse,
            Page::Rename,
            Page::Search,
            Page::Edit,
        ] {
            let mut s = State {
                ready: true,
                shelves: vec![(long.into(), "tag:one".into())],
                ..Default::default()
            };
            s.replace_books(books.clone());
            s.refresh();
            s.desk.open = true;
            s.desk.page = page;
            s.desk.groups = groups.clone();
            s.desk.category = "tag";
            s.desk.label = "One".into();
            s.desk.term = TextEdit::new("tag:one");
            s.desk.selected.insert(ids[0].clone());
            s.desk.plan = db.last_edit().unwrap();
            s.desk.bulk = page == Page::Edit;
            let mut rt = Runtime::new(s, library, (width, 800.), Env::new(false, 1.));
            for _ in 0..4 {
                rt.frame(0.1);
            }
            for e in rt.elements() {
                let [x, _, w, _] = e.target;
                assert!(
                    x >= -0.5 && x + w <= width + 0.5,
                    "{page:?} at {width}: {:?} from {x} to {}",
                    e.key,
                    x + w
                );
            }
        }
    }
}
