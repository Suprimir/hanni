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
/// The width of a column, and whether the window has room for two of them.
pub(super) fn half(w: f32) -> (f32, bool) {
    let wide = w >= 760.;
    (if wide { (w - 24.) / 2. } else { w }, wide)
}
/// Two parts side by side in a wide window, or one after the other.
pub(super) fn beside(wide: bool, left: El, right: El) -> El {
    let layout = if wide { row().gap(24.) } else { col().gap(GAP) };
    layout.child(left).child(right)
}
/// The least width of a cell that lets a few of them fill the row.
fn share(w: f32, n: usize, least: f32) -> f32 {
    ((w + GAP) / n.max(1) as f32 - GAP).floor().max(least)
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
    let least = share(w, books.len(), 240.);
    body = body.child(grid(w, least, shown, |b, cw| {
        let id = b.id.clone();
        // The cover goes beside the facts when there is room for both.
        let wide = cw >= 420.;
        let art = if wide { 170. } else { 110_f32.min(cw - 32.) };
        let inner = if wide { cw - 48. - art } else { cw - 32. };
        let mut facts_col = col()
            .w(inner)
            .gap(10.)
            .child(strong(&b.title, 16., p).w(inner))
            .child(label(author(b), 14., p.soft).w(inner));
        for ((name, value), differs) in facts(b).into_iter().zip(&differs) {
            let value = if *differs {
                strong(value, 13., p)
            } else {
                label(value, 13., p.soft)
            };
            facts_col = facts_col.child(
                row()
                    .w(inner)
                    .gap(8.)
                    .child(label(name, 13., p.soft).w(74.))
                    .child(value.grow(1.).shrink().min_w(0.)),
            );
        }
        let facts_col = facts_col.child(
            action("inspect-book", "Edit details", p, move |s, tx| {
                s.open_edits(Some(id.clone()), tx)
            })
            .key(format!("inspect-{}", b.id))
            .description(format!("Edit {} · {}", b.title, b.formats()))
            .border(1., p.line),
        );
        let layout = if wide { row().gap(16.) } else { col().gap(10.) };
        card(p)
            .w(cw)
            .child(layout.child(tile_cover(s, b, art, p)).child(facts_col))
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

fn detail(field: &str) -> &'static str {
    match field {
        "isbn" => "ISBN",
        "author" => "Author",
        "language" => "Language",
        "year" => "Year",
        "publisher" => "Publisher",
        _ => "Description",
    }
}
pub(super) fn quality(s: &State, p: Theme, w: f32) -> El {
    let lacking: Vec<_> = s
        .books
        .iter()
        .map(|b| (b, b.details.missing(&b.author)))
        .filter(|(_, missing)| !missing.is_empty())
        .collect();
    let body = col().w(w).gap(GAP).child(intro(
        "Missing details",
        "Books without an author, year, publisher, language, ISBN or description.",
        p,
    ));
    if lacking.is_empty() {
        return body.child(all_clear(
            "Nothing is missing",
            "Every book has all its details.",
            p,
        ));
    }
    let (read, closed): (Vec<_>, Vec<_>) = lacking.iter().partition(|(b, _)| b.carries_details());
    let mut inside = card(p).w(w).child(strong("Look inside the files", 16., p));
    if read.is_empty() {
        inside = inside.child(hint(
            "None of these books is in a format that carries its details in a way Hanni can read. Fill them in by hand below.",
            p,
        ));
    } else {
        inside = inside.child(hint(
            "Many EPUB, KEPUB, FB2, DOCX and CBZ files carry their own details. Hanni reads your copies, never goes online, and shows what it finds before saving.",
            p,
        ));
        if !closed.is_empty() {
            let mut formats: Vec<_> = closed
                .iter()
                .map(|(b, _)| b.format.to_uppercase())
                .collect();
            formats.sort();
            formats.dedup();
            formats.retain(|f| !f.is_empty());
            inside = inside.child(hint(
                format!(
                    "{} cannot be read this way ({}), or the file is too large.",
                    books_count(closed.len()),
                    formats.join(", ")
                ),
                p,
            ));
        }
        let ids: Vec<_> = read.iter().map(|(b, _)| b.id.clone()).collect();
        inside = inside.child(row().child(primary(
            "fill-all",
            &format!("Look in {}", books_count(ids.len())),
            p,
            move |s, tx| s.enrich(ids.clone(), tx),
        )));
    }
    // One choice for each detail, with how many books lack it.
    let mut counts: Vec<(&'static str, usize)> = Vec::new();
    for field in lacking.iter().flat_map(|(_, missing)| missing) {
        match counts.iter_mut().find(|(name, _)| name == field) {
            Some((_, n)) => *n += 1,
            None => counts.push((field, 1)),
        }
    }
    counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    // The last book without that detail may have just got it.
    let now = counts
        .iter()
        .find(|(field, _)| *field == s.desk.lacking)
        .map_or("", |(field, _)| field);
    let choices = std::iter::once(("", lacking.len()))
        .chain(counts)
        .map(|(field, n)| {
            let name = if field.is_empty() {
                format!("Any  {n}")
            } else {
                format!("{}  {n}", detail(field))
            };
            let pill = choice(&name, format!("lacking-{field}"), field == now, p, {
                move |s, _| {
                    s.desk.lacking = field;
                    s.desk.offset = 0;
                }
            });
            (name.len(), pill)
        });
    let list: Vec<_> = lacking
        .iter()
        .filter(|(_, missing)| now.is_empty() || missing.contains(&now))
        .collect();
    let hand = col()
        .w(w)
        .gap(GAP)
        .pt(10.)
        .child(strong("Fill them in by hand", 16., p))
        .child(flow(w, choices))
        .children(paging(s, list.len(), p));
    let shown = list.into_iter().skip(s.desk.offset).take(25);
    body.child(inside)
        .child(hand)
        .child(grid(w, 330., shown, |(b, missing), cw| {
            let id = b.id.clone();
            let inner = cw - 32. - 58. - 14.;
            let chips = missing.iter().map(|field| {
                let name = detail(field);
                let chip = row()
                    .px(9.)
                    .py(3.)
                    .radius(5.)
                    .border(1., p.line)
                    .child(label(name, 13., p.soft));
                (name.len(), chip)
            });
            let names: Vec<_> = missing.iter().map(|field| detail(field)).collect();
            open_card(
                format!("lacks-{id}"),
                &format!("Edit {}, without {}", b.title, names.join(", ")),
                p,
                move |s, tx| s.open_edits(Some(id.clone()), tx),
            )
            .w(cw)
            .child(
                row().gap(14.).child(cover(s, b, 58., p)).child(
                    col()
                        .w(inner)
                        .gap(5.)
                        .child(strong(&b.title, 15., p).w(inner))
                        .child(label(author(b), 13., p.soft).w(inner))
                        .child(label("Missing", 12., p.soft).pt(4.))
                        .child(flow(inner, chips)),
                ),
            )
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
    let least = share(w, groups.len(), 480.).min(w);
    body = body.child(grid(w, least, groups, |(diff, list), cw| {
        let inner = cw - 32.;
        let mut section = card(p).w(cw);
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
        section
    }));
    body
}

// ---- Several books ----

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
    let (cw, wide) = half(w);
    let inner = cw - 32.;
    let group = |name: &str| card(p).w(cw).gap(14.).child(strong(name, 16., p));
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
        .child(beside(
            wide,
            col()
                .w(cw)
                .gap(GAP)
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
                )),
            fields(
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
            ),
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
    let (cw, wide) = half(w);
    let head = intro(
        &d.label,
        &format!(
            "This {field} is on {}. You can review the change before it is saved.",
            books_count(books.len())
        ),
        p,
    );
    let mut body = col()
        .w(cw)
        .gap(GAP)
        .child(strong("New name", 15., p))
        .child(
            TextInput::new(&d.replacement)
                .label("New name")
                .width(Some(cw))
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
                cw,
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
    let form = body
        .child(row().pt(4.).child(waiting(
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
        );
    let inner = cw - 32.;
    let mut on = card(p)
        .w(cw)
        .child(strong(books_count(books.len()), 15., p))
        .child(grid(inner, 96., books.iter().take(20), |b, cw| {
            tile(s, b, cw, p)
        }));
    if books.len() > 20 {
        on = on.child(label(format!("And {} more", books.len() - 20), 13., p.soft));
    }
    col()
        .w(w)
        .gap(GAP)
        .child(head)
        .child(beside(wide, form, on))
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
    // Room for the shelf is worth more than room for the conditions.
    let (_, wide) = half(w);
    let left = if wide { (w * 0.4).floor() } else { w };
    let right = if wide { w - left - 24. } else { w };
    let mut chosen = Vec::new();
    let mut conditions = col().w(left).gap(GAP);
    for (name, values) in groups {
        let terms: Vec<_> = values.iter().map(|(_, term)| term.clone()).collect();
        let mut pills = Vec::new();
        for (shown, term) in values {
            let on = has(&d.term.text, &term);
            if on {
                chosen.push(shown.clone());
            }
            let terms = terms.clone();
            let key = format!("when-{term}");
            let pill = choice(&shown, key, on, p, move |s, _| {
                s.desk.term = TextEdit::new(toggle(&s.desk.term.text, &term, &terms))
            });
            pills.push((shown.chars().count(), pill));
        }
        conditions = conditions
            .child(label(name, 13., p.soft))
            .child(flow(left, pills));
    }
    let conditions = conditions
        .child(rule(p))
        .child(label("Or write the search yourself", 13., p.soft))
        .child(
            TextInput::new(&d.term)
                .label("Search the whole library")
                .placeholder("tag:history rating:>=4")
                .width(Some(left))
                .on_edit(|s: &mut State| &mut s.desk.term)
                .on_submit(|s: &mut State, tx| s.use_query(s.desk.term.text.clone(), s.order, tx))
                .build(&kit(p))
                .key("query"),
        )
        .child(hint(
            "For example: year:>=2000 -status:finished. The user guide lists every field.",
            p,
        ));
    let inner = right - 40.;
    let name = d.name.text.trim();
    let about = if blank {
        "Choose what it shows, and its books appear here.".to_owned()
    } else if chosen.is_empty() {
        format!("{}  ·  {}", books_count(found.len()), d.term.text.trim())
    } else {
        format!("{}  ·  {}", books_count(found.len()), chosen.join("  ·  "))
    };
    const MOST: usize = 18;
    let mut shelf = card(p)
        .w(right)
        .padding(20.)
        .gap(14.)
        .child(
            heading(if name.is_empty() { "New shelf" } else { name }, 22., p)
                .w(inner)
                .truncate(),
        )
        .child(hint(about, p))
        .child(
            TextInput::new(&d.name)
                .label("Shelf name")
                .placeholder("Give it a name")
                .width(Some(inner))
                .on_edit(|s: &mut State| &mut s.desk.name)
                .on_submit(save_shelf)
                .build(&kit(p))
                .key("shelf-name"),
        );
    let mut actions = row().gap(8.).child(waiting(
        primary("save-query", "Save shelf", p, save_shelf),
        blank || name.is_empty(),
    ));
    if !blank {
        actions = actions.child(
            action("run-query", "Show in library", p, |s, tx| {
                s.use_query(s.desk.term.text.clone(), s.order, tx)
            })
            .border(1., p.line),
        );
    }
    shelf = shelf.child(actions).child(rule(p));
    shelf = if found.is_empty() {
        shelf.child(
            col()
                .w(inner)
                .py(56.)
                .gap(10.)
                .center()
                .child(rune::icon(&glyphs::SEARCH, 34.).color(p.soft))
                .child(label(
                    if blank {
                        "No books yet"
                    } else {
                        "No book matches all of this"
                    },
                    14.,
                    p.soft,
                )),
        )
    } else {
        shelf.child(grid(inner, 96., found.iter().take(MOST), |b, cw| {
            tile(s, b, cw, p)
        }))
    };
    if found.len() > MOST {
        shelf = shelf.child(label(
            format!("And {} more", found.len() - MOST),
            13.,
            p.soft,
        ));
    }
    let body = col()
        .w(w)
        .gap(GAP)
        .child(intro(
            "Smart shelves",
            "Choose what a shelf shows. It keeps itself up to date as you add and read books.",
            p,
        ))
        .child(beside(wide, conditions, shelf));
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
    for width in [330., 700., 800., 1280., 1900.] {
        for page in [
            Page::Home,
            Page::Duplicates,
            Page::Compare,
            Page::Quality,
            Page::Review,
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

#[test]
fn missing_details_reads_what_it_can_and_leaves_the_rest_to_edit() {
    use rune::{Env, Runtime};
    let mut books = sample_books();
    books[0].format = "epub".into();
    books[1].details.year = "1999".into();
    let id = books[1].id.clone();
    let (jobs, rx) = std::sync::mpsc::channel();
    let mut s = State {
        jobs: Some(jobs),
        ready: true,
        ..Default::default()
    };
    s.replace_books(books);
    s.refresh();
    s.desk.open = true;
    s.desk.back = vec![Page::Home];
    s.desk.page = Page::Quality;
    let mut rt = Runtime::new(s, library, (1200., 900.), Env::new(false, 1.));
    let click = |rt: &mut Runtime<State>, key: &str| {
        for _ in 0..4 {
            rt.frame(0.1);
        }
        let [x, y, w, h] = rt.presented(key).unwrap_or_else(|| panic!("{key}")).0;
        let (x, y) = (x + w / 2., y + h / 2.);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..4 {
            rt.frame(0.1);
        }
    };
    click(&mut rt, "lacking-year");
    assert!(rt.presented(&format!("lacks-{id}")).is_none());
    click(&mut rt, "lacking-");
    click(&mut rt, &format!("lacks-{id}"));
    assert!(rt.state.desk.page == Page::Edit && rt.state.desk.selected.contains(&id));
    rt.update(State::desk_back);
    assert!(rt.state.desk.page == Page::Quality);
    // The text file has no details to read.
    click(&mut rt, "fill-all");
    let asked = rx.try_iter().find_map(|j| match j {
        Job::Organize(Work::Enrich(ids, _)) => Some(ids),
        _ => None,
    });
    assert_eq!(asked, Some(vec![rt.state.books[0].id.clone()]));
}
