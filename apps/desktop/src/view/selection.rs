//! Select several books in the library and act on all of them.
use super::*;
use hanni_desktop::catalog::advanced::targets;
use rune_kit::{Menu, MenuItem, glyphs};

/// Books shown one by one beside the library.
const LISTED: usize = 40;

impl State {
    /// Every selected book, also those that a search or a filter hides now.
    pub fn marked_books(&self) -> impl Iterator<Item = &LibraryBook> {
        self.books.iter().filter(|b| self.marked.contains(&b.id))
    }
    fn marked_ids(&self) -> Vec<String> {
        self.marked_books().map(|b| b.id.clone()).collect()
    }
    fn marked_changed(&mut self, tx: &mut Tx) {
        self.pending_details = None;
        let said = match self.marked.len() {
            0 => "Selection cleared".into(),
            n => format!("{n} selected"),
        };
        tx.announce(said, rune::LiveRegion::Polite);
        tx.instant()
    }
    /// Add a book to the selection, or take it out.
    pub fn mark(&mut self, id: String, tx: &mut Tx) {
        if !self.marked.remove(&id) {
            self.marked.insert(id.clone());
        }
        self.selected = Some(id.clone());
        self.anchor = Some(id);
        self.marked_changed(tx)
    }
    /// Ctrl+click also keeps the book that was clicked before it.
    pub fn mark_another(&mut self, id: String, tx: &mut Tx) {
        if self.marked.is_empty()
            && self.anchor.as_ref().is_some_and(|a| *a != id)
            && self.anchor == self.selected
        {
            self.marked.extend(self.anchor.take())
        }
        self.mark(id, tx)
    }
    /// Select from the last clicked book to this one, in the order they are shown.
    pub fn mark_through(&mut self, id: String, tx: &mut Tx) {
        let place = |id: &String| self.visible.iter().position(|&i| self.books[i].id == *id);
        let from = self.anchor.as_ref().or(self.selected.as_ref());
        let Some(to) = place(&id) else { return };
        let from = from.and_then(place).unwrap_or(to);
        for &i in &self.visible[from.min(to)..=from.max(to)] {
            self.marked.insert(self.books[i].id.clone());
        }
        if self.anchor.is_none() {
            self.anchor = Some(self.books[self.visible[from]].id.clone());
        }
        self.selected = Some(id);
        self.marked_changed(tx)
    }
    pub fn mark_all(&mut self, tx: &mut Tx) {
        for &i in &self.visible {
            self.marked.insert(self.books[i].id.clone());
        }
        self.marked_changed(tx)
    }
    pub fn clear_marks(&mut self, tx: &mut Tx) {
        self.marked.clear();
        self.anchor = None;
        self.marked_changed(tx)
    }
    fn edit_marked(&mut self, tx: &mut Tx) {
        self.edit_several(self.marked.clone(), tx)
    }
    fn remove_marked(&mut self, tx: &mut Tx) {
        self.ask_removal(self.marked_ids(), tx)
    }
    pub fn convert_marked(&mut self, tx: &mut Tx) {
        // Start with the format that most of the books can become.
        let mut formats: Vec<(&str, usize)> = Vec::new();
        for b in self.marked_books() {
            for ext in targets(&b.format) {
                match formats.iter_mut().find(|(name, _)| *name == ext) {
                    Some((_, n)) => *n += 1,
                    None => formats.push((ext, 1)),
                }
            }
        }
        let most = formats.iter().map(|(_, n)| *n).max().unwrap_or_default();
        let target = formats.iter().find(|(_, n)| *n == most);
        let target = target.map_or("epub", |(name, _)| *name).to_owned();
        self.open_studio(target, tx);
        self.studio.multiple = true;
        self.studio.batch = self.marked.clone();
        self.studio.chosen = self.marked.clone();
    }
}

/// The circle on a book that selects it. It shows under the pointer, and on every book once
/// there is a selection.
pub(super) fn circle(s: &State, b: &LibraryBook, x: f32, y: f32, p: Theme) -> El {
    let on = s.marked.contains(&b.id);
    let id = b.id.clone();
    let mut mark = el()
        .key(format!("mark-{}", b.id))
        .absolute(x, y)
        .size(24., 24.)
        .radius(12.)
        .center()
        .role("checkbox")
        .label(format!("Select {}", b.title))
        .description(if on { "Selected" } else { "Not selected" })
        .fill(if on { p.accent } else { p.paper })
        .border(1.5, if on { p.accent } else { p.soft })
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if tx.mods().shift {
                s.mark_through(id.clone(), tx)
            } else {
                s.mark(id.clone(), tx)
            }
        })
        // Two quick presses never open the book.
        .on_double_press(|_: &mut State, _: &mut Tx| {});
    if on {
        mark = mark.child(rune::icon(&glyphs::CHECK, 15.).color(p.on));
    }
    if s.marked.is_empty() {
        mark = mark.group_opacity(0., 1.);
    }
    mark
}

/// Takes the place of the title and the sort order while there is a selection.
pub(super) fn bar(s: &State, p: Theme, w: f32, layer: &mut Vec<El>) -> El {
    let n = s.marked.len();
    let shown = s
        .visible
        .iter()
        .filter(|&&i| s.marked.contains(&s.books[i].id))
        .count();
    let mut count = format!("{n} selected");
    if shown < n && w >= 480. {
        count.push_str(&format!(" · {} not shown here", n - shown));
    }
    let mut bar = row()
        .key("selection-bar")
        .h(65.)
        .center_y()
        .px(14.)
        .gap(6.)
        .child(
            button("selection-clear", "Clear selection", p, State::clear_marks)
                .help("Clear selection · Esc")
                .child(rune::icon(&glyphs::CLOSE, 18.).color(p.ink)),
        )
        .child(
            label(count, 16., p.ink)
                .font(TextStyle::new(16., 620.))
                .shrink()
                .min_w(0.),
        );
    if shown < s.visible.len() && w >= 420. {
        bar = bar.child(
            action("selection-all", "Select all", p, State::mark_all).help("Select all · Ctrl A"),
        );
    }
    bar = bar.child(el().grow(1.));
    if w >= 760. {
        bar = bar.child(
            action("selection-remove", "Remove…", p, State::remove_marked).border(1., p.line),
        );
    }
    if w >= 640. {
        bar = bar.child(
            action("selection-convert", "Convert…", p, State::convert_marked).border(1., p.line),
        );
    }
    let menu = more_menu(s, p).label("Actions for the selected books");
    bar.child(primary("selection-edit", "Edit…", p, State::edit_marked))
        .child(actions(menu, s, p).build(&kit(p), layer))
}

pub(super) fn context(s: &State, p: Theme, layer: &mut Vec<El>) {
    let (x, y) = s.context_point;
    let menu = Menu::new("book-context")
        .label(organize::books_count(s.marked.len()))
        .at(x, y)
        .open_state(&s.book_context, |s: &mut State| &mut s.book_context);
    actions(menu, s, p).build_overlay(&kit(p), layer);
}

/// What can be done with the selected books, in the menu of the bar and on a right click.
fn actions(menu: Menu, s: &State, p: Theme) -> Menu {
    let books: Vec<_> = s.marked_books().collect();
    let ids = s.marked_ids();
    let count = organize::books_count(books.len());
    let all = books.iter().all(|b| b.favorite);
    let favorites = ids.clone();
    let mut menu = menu
        .standard()
        .min_width(246.)
        .surface_fill(p.paper)
        .border_color(p.line)
        .item(
            MenuItem::new(format!("Edit {count}…"))
                .key("several-edit")
                .icon(&EDIT)
                .on_select_tx(State::edit_marked),
        )
        .item(
            MenuItem::new(format!("Convert {count}…"))
                .key("several-convert")
                .icon(&CONVERT)
                .on_select_tx(State::convert_marked),
        );
    #[cfg(any(target_os = "linux", windows))]
    if books.iter().any(|b| can_send_to_kindle(s, b)) {
        let ids: Vec<_> = books
            .iter()
            .filter(|b| can_send_to_kindle(s, b))
            .map(|b| b.id.clone())
            .collect();
        menu = menu.item(
            MenuItem::new("Send to Kindle…")
                .key("several-kindle")
                .on_select_tx(move |s: &mut State, tx| {
                    s.device.selected = ids.iter().cloned().collect();
                    s.open_batch(tx)
                }),
        );
    }
    menu = menu
        .separator()
        .item(home::status_menu(&books))
        .item(
            MenuItem::new(if all {
                "Remove from favorites"
            } else {
                "Add to favorites"
            })
            .key("several-favorite")
            .on_select(move |s: &mut State| {
                s.send(Job::Edit(
                    favorites.clone(),
                    "favorite",
                    (!all).to_string(),
                    "Favorites updated",
                ))
            }),
        )
        .item(collections::submenu(s, &books, p));
    if let Some(item) = collections::leave(s, ids) {
        menu = menu.item(item)
    }
    menu.separator().item(
        MenuItem::new(format!("Remove {count} from library…"))
            .key("several-remove")
            .icon(&TRASH)
            .on_select_tx(State::remove_marked),
    )
}

/// The selected books, in the place of the details of one.
pub(super) fn pane(s: &State, p: Theme, width: f32) -> El {
    let mut list =
        col()
            .w_full()
            .px(21.)
            .pb(24.)
            .gap(4.)
            .child(
                row()
                    .center_y()
                    .h(56.)
                    .child(label("Selected books", 14., p.ink)),
            );
    for b in s.marked_books().take(LISTED) {
        let id = b.id.clone();
        let name = format!("Take “{}” out of the selection", b.title);
        list = list.child(
            row()
                .w_full()
                .h(64.)
                .center_y()
                .gap(12.)
                .child(cover(s, b, 38., p))
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .gap(3.)
                        .child(label(&b.title, 14., p.ink).font(TextStyle::new(14., 620.)))
                        .child(label(author(b), 13., p.soft)),
                )
                .child(
                    button("unmark", &name, p, move |s, tx| s.mark(id.clone(), tx))
                        .key(format!("unmark-{}", b.id))
                        .child(rune::icon(&glyphs::CLOSE, 15.).color(p.soft)),
                ),
        );
    }
    if s.marked.len() > LISTED {
        list = list.child(label(
            format!("and {} more", s.marked.len() - LISTED),
            14.,
            p.soft,
        ));
    }
    col()
        .key("selected-books")
        .w(width)
        .h_full()
        .fill(p.pane)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanni_desktop::catalog::Catalog;
    use rune::{Env, Mods, PhysicalInput, Runtime};

    fn click(rt: &mut Runtime<State>, key: &str, mods: Mods, secondary: bool) {
        let [x, y, w, h] = rt
            .presented(key)
            .unwrap_or_else(|| panic!("missing {key}"))
            .0;
        let (x, y) = (x + w / 2., y + h / 2.);
        rt.physical_input(PhysicalInput::Modifiers(mods));
        rt.pointer_move(x, y);
        if secondary {
            rt.secondary_down(x, y);
            rt.secondary_up(x, y);
        } else {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
        }
        rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
        // Long enough for the next press not to be a double click.
        for _ in 0..10 {
            rt.frame(0.1);
        }
    }

    #[test]
    fn several_books_are_selected_and_changed_together() {
        for (width, grid) in [(1200., true), (1200., false), (700., true), (340., false)] {
            let dir = tempfile::tempdir().unwrap();
            let mut db = Catalog::open(&dir.path().join("library")).unwrap();
            for name in ["Alpha", "Beta", "Delta", "Gamma"] {
                let path = dir.path().join(format!("{name}.txt"));
                std::fs::write(&path, name).unwrap();
                let plan = db.plan_import(&path).unwrap();
                db.commit_import(plan).unwrap();
            }
            std::fs::remove_file(dir.path().join("Beta.txt")).unwrap();
            let (jobs, rx) = std::sync::mpsc::channel();
            let mut s = State {
                jobs: Some(jobs),
                ready: true,
                grid,
                ..Default::default()
            };
            s.replace_books(db.library_books().unwrap());
            s.refresh();
            let ids: Vec<_> = s.books.iter().map(|b| b.id.clone()).collect();
            let mut rt = Runtime::new(s, library, (width, 800.), Env::new(false, 1.));
            rt.poll = Some(State::poll_details);
            for _ in 0..4 {
                rt.frame(0.1);
            }
            let marked = |rt: &Runtime<State>| -> Vec<usize> {
                (0..4)
                    .filter(|&i| rt.state.marked.contains(&ids[i]))
                    .collect()
            };
            // The first book only looks selected: nobody clicked it.
            click(&mut rt, &ids[1], Mods::CMD, false);
            assert_eq!(marked(&rt), [1]);
            click(&mut rt, &ids[3], Mods::SHIFT, false);
            assert_eq!(marked(&rt), [1, 2, 3]);
            click(&mut rt, &ids[2], Mods::NONE, false);
            assert_eq!(marked(&rt), [1, 3]);
            assert!(!rt.state.inspect && !rt.state.reading_busy);
            for e in rt.elements() {
                let [x, _, w, _] = e.target;
                assert!(x >= -0.5 && x + w <= width + 0.5, "{:?} at {width}", e.key);
            }
            // The menu is about the whole selection.
            click(&mut rt, &ids[3], Mods::NONE, true);
            click(&mut rt, "several-favorite", Mods::NONE, false);
            let edit = rx.try_iter().find_map(|j| match j {
                Job::Edit(ids, field, value, _) => Some((ids, field, value)),
                _ => None,
            });
            let (books, field, value) = edit.expect("an edit");
            assert_eq!(books, [ids[1].clone(), ids[3].clone()]);
            crate::organize::set_field(&mut db, books, field, &value).unwrap();
            let (list, last) = (db.library_books(), db.last_edit().unwrap());
            rt.update(move |s, tx| s.edited(Ok("Saved".into()), list, last, tx));
            let hearts: Vec<_> = rt.state.books.iter().map(|b| b.favorite).collect();
            assert_eq!(hearts, [false, true, false, true]);
            assert!(rt.state.can_undo("Saved"));
            assert_eq!(marked(&rt), [1, 3]);

            // The one without an original can stay out of the removal.
            rt.update(|s, tx| s.remove_marked(tx));
            let asked = rx.try_iter().find_map(|j| match j {
                Job::PreviewRemoval(ids, _) => Some(ids),
                _ => None,
            });
            let asked = asked.expect("a preview");
            let previews = asked
                .iter()
                .map(|id| Ok((id.clone(), db.preview_removal(id)?)))
                .collect();
            rt.update(move |s, _| s.removal_preview(&asked, previews));
            for _ in 0..6 {
                rt.frame(0.1);
            }
            click(&mut rt, "removal-keep", Mods::NONE, false);
            assert!(rt.presented("removal-only-copy").is_none());
            click(&mut rt, "removal-confirm", Mods::NONE, false);
            let removed = rx.try_iter().find_map(|j| match j {
                Job::Remove(ids) => Some(ids),
                _ => None,
            });
            assert_eq!(removed, Some(vec![ids[3].clone()]));
            let results = vec![(ids[3].clone(), db.remove_book(&ids[3]))];
            let list = db.library_books();
            rt.update(move |s, tx| s.removal_done(results, list, tx));
            assert_eq!(rt.state.books.len(), 3);
            assert_eq!(marked(&rt), [1]);

            rt.update(|s, tx| s.mark_all(tx));
            rt.update(State::convert_marked);
            assert!(rt.state.studio.multiple);
            assert_eq!(rt.state.studio.batch.len(), 3);
            rt.update(|s, tx| {
                s.studio.open = false;
                s.clear_marks(tx)
            });
            rt.frame(0.1);
            assert!(rt.presented("selection-bar").is_none());
        }
    }

    #[test]
    fn the_circle_selects_without_opening_the_book() {
        for grid in [true, false] {
            let mut s = State {
                ready: true,
                grid,
                ..Default::default()
            };
            s.replace_books(sample_books());
            s.refresh();
            let id = s.books[1].id.clone();
            let mut rt = Runtime::new(s, library, (1200., 800.), Env::new(false, 1.));
            rt.frame(0.1);
            rt.frame(0.1);
            let [x, y, w, h] = rt.presented(&format!("mark-{id}")).unwrap().0;
            let (x, y) = (x + w / 2., y + h / 2.);
            rt.pointer_move(x, y);
            for _ in 0..2 {
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(0.05);
            }
            assert!(!rt.state.reading_busy && rt.state.marked.is_empty());
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(1.);
            assert!(rt.state.marked.contains(&id) && rt.state.marked.len() == 1);
        }
    }
}
