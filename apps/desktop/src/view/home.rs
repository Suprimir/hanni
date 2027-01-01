//! Parts of the library's front page: the books in progress, their order and the sidebar.
use super::*;
use rune_kit::{Menu, MenuEntry, MenuItem, Placement};

static ORDER: rune::Icon = rune::Icon {
    name: "hanni-order",
    view: 24.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d="M7 4v16l-4-4m4 4 4-4M13 6h8M13 12h6M13 18h4"/>"#,
};

pub(super) fn sort_menu(s: &State, p: Theme, w: f32, layer: &mut Vec<El>) -> El {
    let now = format!("Sort by {}", s.order.name());
    let mut trigger = row()
        .key("sort")
        .role("button")
        .label(&now)
        .help(now.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(2., -2., p.focus)
        .h(36.)
        .px(8.)
        .gap(6.)
        .radius(5.)
        .center()
        .fill(if s.sort_menu.is_open() {
            p.selected
        } else {
            p.paper
        })
        .hover(p.selected)
        .child(rune::icon(&ORDER, 18.).color(p.ink));
    if w >= 640. {
        trigger = trigger.child(label(
            format!("{} {}", s.order.name(), s.order.arrow(s.reverse)),
            15.,
            p.ink,
        ));
    }
    let mut menu = Menu::new("sort-menu")
        .label("Sort by")
        .trigger(trigger)
        .open_state(&s.sort_menu, |s: &mut State| &mut s.sort_menu)
        .placement(Placement::BottomEnd)
        .standard()
        .min_width(180.);
    for (order, name) in Sort::ALL {
        menu = menu.item(
            MenuItem::new(name)
                .key(format!("sort-{name}"))
                .checked(s.order == order)
                .on_select_tx(move |s: &mut State, tx| s.sort_by(order, false, tx)),
        );
    }
    menu.separator()
        .item(
            MenuItem::new("Reverse order")
                .key("sort-reverse")
                .checked(s.reverse)
                .on_select_tx(|s: &mut State, tx| s.sort_by(s.order, !s.reverse, tx)),
        )
        .surface_fill(p.paper)
        .border_color(p.line)
        .build(&kit(p), layer)
}

pub(super) fn status_menu(books: &[&LibraryBook]) -> MenuItem {
    let ids: Vec<_> = books.iter().map(|b| b.id.clone()).collect();
    let entries = organize::READING_STATUSES
        .iter()
        .map(|&(value, name)| {
            let ids = ids.clone();
            let on = books.iter().all(|b| b.details.status == value);
            MenuEntry::item(
                MenuItem::new(name)
                    .key(format!("status-{value}"))
                    .checked(on)
                    .disabled(on)
                    .on_select(move |s: &mut State| s.set_status(ids.clone(), value)),
            )
        })
        .collect();
    MenuItem::new("Reading status")
        .key("reading-status")
        .submenu_entries(entries)
        .submenu_min_width(160.)
}

/// The books in progress, or nothing outside the plain list of all books.
pub(super) fn resume(s: &State, p: Theme, w: f32) -> Option<El> {
    if s.filter != Filter::All || !s.search.text.is_empty() {
        return None;
    }
    let ids = s.in_progress();
    if ids.is_empty() {
        return None;
    }
    let inner = w - 28.;
    let slots = (((inner + 10.) / 230.) as usize).clamp(1, 5);
    let cw = ((inner + 10.) / slots as f32 - 10.).min(300.).floor();
    let mut cards = row().gap(10.);
    for i in ids.into_iter().take(slots) {
        let b = &s.books[i];
        let id = b.id.clone();
        let target = id.clone();
        cards = cards.child(
            row()
                .key(format!("resume-{id}"))
                .size(cw, 84.)
                .padding(9.)
                .gap(11.)
                .center_y()
                .radius(6.)
                .fill(p.pane)
                .border(1., p.line)
                .hover(p.selected)
                .role("button")
                .label(format!("Continue reading {}, {}", b.title, author(b)))
                .focusable(true)
                .press_on_return()
                .focus_ring(2., -2., p.focus)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.pending_details = None;
                    s.selected = Some(id.clone());
                    s.start_reading(tx);
                })
                .on_secondary_press(move |s: &mut State, point, _| {
                    s.pending_details = None;
                    s.selected = Some(target.clone());
                    s.context_point = (point.x, point.y);
                    s.book_context.open();
                })
                .child(cover(s, b, 44., p))
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .gap(3.)
                        .child(label(&b.title, 15., p.ink).font(TextStyle::new(15., 620.)))
                        .child(label(author(b), 14., p.soft)),
                ),
        );
    }
    Some(
        col()
            .key("resume")
            .w_full()
            .px(14.)
            .pb(20.)
            .gap(10.)
            .child(label("Continue reading", 15., p.ink).font(TextStyle::new(15., 620.)))
            .child(cards),
    )
}

/// The name of a sidebar section. It shows or hides what is under it.
pub(super) fn section(s: &State, name: &'static str, n: usize, p: Theme) -> El {
    let folded = s.home.folded(name);
    row()
        .key(format!("section-{name}"))
        .h(34.)
        .mt(7.)
        .px(10.)
        .gap(6.)
        .center_y()
        .radius(5.)
        .role("button")
        .label(format!(
            "{name}, {n}, {}",
            if folded { "collapsed" } else { "expanded" }
        ))
        .focusable(true)
        .press_on_return()
        .focus_ring(2., -2., p.focus)
        .hover(p.line)
        .on_press(move |s: &mut State, _: &mut Tx| s.fold_section(name))
        .child(label(name, 13., p.soft).grow(1.).shrink().min_w(0.))
        .child(
            rune::icon(
                if folded {
                    &rune_kit::glyphs::CHEVRON_RIGHT
                } else {
                    &rune_kit::glyphs::CHEVRON_DOWN
                },
                14.,
            )
            .color(p.soft),
        )
}

/// Opens the menu of a sidebar entry where it was right-clicked.
pub(super) fn label_menu(
    key: String,
    kind: &'static str,
    name: String,
) -> impl Fn(&mut State, rune::PointerPress, &mut Tx) + 'static {
    move |s, point, _| {
        s.pending_details = None;
        s.label_target = (key.clone(), kind, name.clone());
        s.context_point = (point.x, point.y);
        s.collection_context.open();
    }
}

/// Each distinct value, by its folded name, with the number of books that have it.
pub(super) fn count<'a>(values: impl Iterator<Item = &'a str>) -> Vec<(String, usize)> {
    let mut counts = BTreeMap::new();
    for v in values.filter(|v| !v.is_empty()) {
        counts
            .entry(hanni_desktop::catalog::organizer::fold(v))
            .or_insert_with(|| (v.to_owned(), 0))
            .1 += 1;
    }
    counts.into_values().collect()
}

pub(super) fn empty(s: &State) -> &str {
    if !s.ready {
        &s.status
    } else if s.books.is_empty() {
        "Add a book, comic or document to start your library."
    } else if !s.search.text.is_empty() {
        "No matching books."
    } else {
        match s.filter {
            Filter::Reading => "Books you open appear here until you mark them as finished.",
            Filter::Favorites => "Select the heart in a book’s details to keep it here.",
            _ => "No matching books.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanni_desktop::catalog::Catalog;
    use rune::{Env, Runtime};

    fn click(rt: &mut Runtime<State>, key: &str, secondary: bool) {
        let [x, y, w, h] = rt
            .presented(key)
            .unwrap_or_else(|| panic!("missing {key}"))
            .0;
        let (x, y) = (x + w / 2., y + h / 2.);
        rt.pointer_move(x, y);
        if secondary {
            rt.secondary_down(x, y);
            rt.secondary_up(x, y);
        } else {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
        }
        for _ in 0..6 {
            rt.frame(0.08);
        }
    }
    fn start(books: Vec<LibraryBook>, size: (f32, f32)) -> (Runtime<State>, Jobs) {
        let (jobs, rx) = std::sync::mpsc::channel();
        let mut s = State {
            jobs: Some(jobs),
            ready: true,
            ..Default::default()
        };
        s.replace_books(books);
        s.refresh();
        let mut rt = Runtime::new(s, library, size, Env::new(false, 1.));
        for _ in 0..4 {
            rt.frame(0.08);
        }
        (rt, rx)
    }
    type Jobs = std::sync::mpsc::Receiver<Job>;

    #[test]
    fn an_opened_book_is_being_read_until_it_gets_a_status() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Catalog::open(&dir.path().join("library")).unwrap();
        let path = dir.path().join("Alpha.txt");
        std::fs::write(&path, "Alpha").unwrap();
        let plan = db.plan_import(&path).unwrap();
        db.commit_import(plan).unwrap();
        let book = |db: &Catalog| db.library_books().unwrap().remove(0);
        let id = book(&db).id;
        assert_eq!(
            (book(&db).opened_at, book(&db).details.status),
            (0, "".into())
        );

        let at = db.mark_opened(&id).unwrap();
        assert!(at > 0);
        assert_eq!(
            (book(&db).opened_at, book(&db).details.status),
            (at, "reading".into())
        );
        // The record itself stays as it was, so opening a book never blocks an undo.
        assert_eq!(db.details(&id).unwrap().status, "");

        let patch = [("status".to_owned(), "finished".to_owned())].into();
        let plan = db.plan_edits(&[(id.clone(), patch)]).unwrap();
        db.commit_edits(plan).unwrap();
        db.mark_opened(&id).unwrap();
        assert_eq!(book(&db).details.status, "finished");
        db.undo_edits(db.last_edit().unwrap().unwrap()).unwrap();
        assert_eq!(book(&db).details.status, "reading");
    }

    #[test]
    fn continue_reading_opens_the_last_book_and_offers_its_status() {
        for (width, grid) in [(1200., true), (1200., false), (600., true), (330., false)] {
            let mut books = sample_books();
            books[0].set_opened(10);
            books[1].set_opened(20);
            let id = books[1].id.clone();
            let card = format!("resume-{id}");
            let (mut rt, rx) = start(books, (width, 740.));
            rt.update(|s, _| s.grid = grid);
            for _ in 0..4 {
                rt.frame(0.08);
            }
            assert_eq!(rt.state.in_progress(), [1, 0]);
            let row = rt.presented(&rt.state.books[0].id).unwrap().0;
            let [x, y, w, h] = rt.presented(&card).unwrap().0;
            assert!(y + h <= row[1] && x + w <= width, "{width} {grid}");
            for key in ["sort-menu-trigger", "List", "Covers"] {
                let [x, _, w, _] = rt.presented(key).unwrap().0;
                assert!(x >= 0. && x + w <= width, "{key} {width}");
            }
            click(&mut rt, &card, true);
            click(&mut rt, "reading-status", false);
            click(&mut rt, "status-finished", false);
            assert!(
                rx.try_iter()
                    .any(|j| matches!(j, Job::Edit(ref ids, "status", ref to, _) if ids[..] == [id.clone()] && to == "finished"))
            );
            click(&mut rt, &card, false);
            assert!(rx.try_iter().any(|j| matches!(
                j,
                Job::Read(crate::reader::Request::Open(ref book, _, _)) if *book == id
            )));
            rt.update(|s, tx| {
                s.reading_busy = false;
                s.search = TextEdit::new("Alpha");
                s.reset(tx);
            });
            rt.frame(0.1);
            assert!(rt.presented(&card).is_none());
        }
    }

    #[test]
    fn the_chosen_order_and_open_sections_stay() {
        let mut books = sample_books();
        books[0].details.series = "Dune".into();
        books[0].author = "Dune".into();
        books[1].details.tags = vec!["Dune".into()];
        books[1].set_opened(5);
        let (mut rt, _rx) = start(books, (1200., 900.));
        click(&mut rt, "sort-menu-trigger", false);
        click(&mut rt, "sort-reverse", false);
        assert_eq!(rt.state.visible, [1, 0]);
        // A series, an author and a tag may share a name.
        click(&mut rt, "Series-0", false);
        assert_eq!(rt.state.visible, [0]);
        assert!(rt.state.order == Sort::Series && !rt.state.reverse);
        assert!(rt.presented("Tags-0").is_none());
        click(&mut rt, "section-Tags", false);
        click(&mut rt, "Tags-0", false);
        assert_eq!(rt.state.visible, [1]);
        click(&mut rt, "filter-Reading", false);
        assert_eq!(rt.state.visible, [1]);
        click(&mut rt, "filter-All books", false);
        assert_eq!(rt.state.visible, [1, 0]);
        assert!(rt.state.order == Sort::Title && rt.state.reverse);
        click(&mut rt, "section-Series", false);
        assert!(rt.presented("Series-0").is_none());

        let saved = serde_json::to_string(&rt.state.home).unwrap();
        let home: crate::home::Home = serde_json::from_str(&saved).unwrap();
        assert!(home.folded("Series") && home.folded("Authors") && !home.folded("Tags"));
        // Preferences from another version keep what they have in common.
        assert!(serde_json::from_str::<crate::home::Home>(r#"{"covers":false,"new":1}"#).is_ok());
    }

    #[test]
    fn active_shelf_follows_rename_and_undo_without_replacing_other_searches() {
        let mut state = State::default();
        let shelf = |term: &str| vec![("Pending".to_owned(), term.to_owned())];
        let before = r#"collection:"Club del Mar" tag:rio"#;
        let after = r#"collection:"Lecturas" tag:rio"#;
        state.shelves = shelf(before);
        state.search = TextEdit::new(before);
        state.refresh_shelves(shelf(after));
        assert_eq!(state.search.text, after);
        state.refresh_shelves(shelf(before));
        assert_eq!(state.search.text, before);
        state.search = TextEdit::new("title:club");
        state.refresh_shelves(shelf(after));
        assert_eq!(state.search.text, "title:club");
    }

    #[test]
    fn labels_and_searches_are_changed_from_the_library() {
        let mut books = sample_books();
        books[0].details.tags = vec!["Old".into(), "Kept".into()];
        let id = books[0].id.clone();
        let (mut rt, rx) = start(books, (1280., 900.));
        let work = || {
            rx.try_iter().find_map(|j| match j {
                Job::Organize(work) => Some(work),
                _ => None,
            })
        };
        click(&mut rt, "section-Tags", false);
        click(&mut rt, "Tags-1", true);
        click(&mut rt, "label-manage", false);
        assert_eq!(rt.state.desk.label, "Old");
        rt.update(|s, _| s.desk.replacement = TextEdit::new("New"));
        click(&mut rt, "rename-label", false);
        let Some(crate::organize::Work::Relabel(items, "tag", old, new)) = work() else {
            panic!("expected a plan")
        };
        assert_eq!((old.as_str(), new.as_str()), ("Old", "New"));
        assert_eq!(items.len(), 1);
        assert_eq!(
            (&items[0].0, items[0].1["tags"].as_str()),
            (&id, "New,Kept")
        );
        rt.update(|s, tx| {
            s.desk.busy = false;
            s.desk_back(tx);
            assert!(!s.desk.open);
            s.search = TextEdit::new("tag:kept");
            s.reset(tx);
        });
        rt.frame(0.1);
        click(&mut rt, "save-search", false);
        assert_eq!(rt.state.desk.term.text, "tag:kept");
        rt.update(|s, tx| {
            s.desk_back(tx);
            s.shelves = vec![("Mine".into(), "tag:kept".into())];
        });
        rt.frame(0.1);
        assert!(rt.presented("save-search").is_none());
        click(&mut rt, "Smart shelves-0", true);
        click(&mut rt, "shelf-remove", false);
        assert!(matches!(
            work(),
            Some(crate::organize::Work::Save(name, None)) if name == "Mine"
        ));
    }

    #[test]
    fn library_check_opens_from_the_footer() {
        for width in [330., 1200.] {
            let (mut rt, _rx) = start(sample_books(), (width, 900.));
            click(&mut rt, "health", false);
            assert!(rt.state.show_check);
            rt.update(State::close_check);
            rt.frame(0.1);
            assert!(!rt.state.show_check);
        }
    }
}
