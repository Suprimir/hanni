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
    pub(super) fn book_key(&mut self, i: usize, e: &rune::KeyEvent, tx: &mut Tx) -> bool {
        use rune::Key;
        let Some(&index) = self.visible.get(i) else {
            return false;
        };
        if tx.focused() != Some(self.books[index].id.as_str()) {
            return false;
        }
        if e.is_command('i') && !e.mods.alt && !e.mods.shift {
            if !tx.key_repeat() {
                if self.marked.is_empty() {
                    self.selected = Some(self.books[index].id.clone());
                    self.edit_metadata(tx);
                } else {
                    self.edit_marked(tx);
                }
            }
            return true;
        }
        if e.mods.ctrl || e.mods.cmd || e.mods.logo || e.mods.alt {
            return false;
        }
        let step = self.columns.get().max(1) as isize;
        let delta = match &e.key {
            Key::Text(t) if t == " " => {
                if !tx.key_repeat() {
                    let id = self.books[index].id.clone();
                    if e.mods.shift {
                        self.mark_through(id, tx);
                    } else {
                        self.mark(id, tx);
                    }
                }
                return true;
            }
            Key::Left if self.grid => -1,
            Key::Right if self.grid => 1,
            Key::Up => -step,
            Key::Down => step,
            _ => return false,
        };
        self.navigate_from(i, delta, tx);
        true
    }
    fn shown_marks(&self) -> usize {
        self.visible
            .iter()
            .filter(|&&i| self.marked.contains(&self.books[i].id))
            .count()
    }
    fn marked_changed(&mut self, tx: &mut Tx) {
        self.pending_details = None;
        let said = match self.marked.len() {
            0 => "Selection cleared".into(),
            n => {
                let hidden = n - self.shown_marks();
                if hidden > 0 {
                    format!("{n} selected, {hidden} not shown here")
                } else {
                    format!("{n} selected")
                }
            }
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

/// The mark beside the title of a selected book, so its cover stays clear.
pub(super) fn tick(s: &State, b: &LibraryBook, p: Theme) -> Option<El> {
    s.marked.contains(&b.id).then(|| {
        el().key(format!("tick-{}", b.id))
            .size(18., 18.)
            .radius(9.)
            .center()
            .fill(p.accent)
            .child(rune::icon(&glyphs::CHECK, 12.).color(p.on))
    })
}

/// Takes the place of the title and the sort order while there is a selection.
pub(super) fn bar(s: &State, p: Theme, w: f32, layer: &mut Vec<El>) -> El {
    let n = s.marked.len();
    let shown = s.shown_marks();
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
            action("selection-all", "Select all", p, State::mark_all)
                .help(crate::keys("Select all · Ctrl A")),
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
    bar.child(
        primary("selection-edit", "Edit…", p, State::edit_marked)
            .help(crate::keys("Edit metadata · Ctrl+I")),
    )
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
                .help(crate::keys("Edit metadata · Ctrl+I"))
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

    fn library_with_books(
        count: usize,
        grid: bool,
        view: fn(&State, &mut Cx<State>) -> El,
    ) -> Runtime<State> {
        let mut s = State {
            ready: true,
            grid,
            ..Default::default()
        };
        let sample = sample_books().remove(0);
        s.replace_books(
            (0..count)
                .map(|i| {
                    let mut b = sample.clone();
                    b.id = format!("book-{i}");
                    b.title = format!("Book {i:02}");
                    b.favorite = i == 3;
                    b
                })
                .collect(),
        );
        s.refresh();
        let mut rt = Runtime::new(s, view, (1200., 800.), Env::new(false, 1.));
        for _ in 0..3 {
            rt.frame(0.1);
        }
        rt
    }

    fn check_book_position(label: &str, index: usize, total: usize) {
        assert!(
            label.ends_with(&format!(", {} of {total}", index + 1)),
            "{label}"
        );
        assert_eq!(label.matches(" of ").count(), 1, "{label}");
    }

    #[test]
    fn macos_library_indexes_follow_focus_and_sorting_with_a_thousand_books() {
        use rune::{Key, KeyEvent, accesskit::Action};
        for grid in [false, true] {
            let mut rt = library_with_books(1000, grid, library_view::<true>);
            let tree = rt.accessibility_tree();
            let (_, outline) = tree
                .nodes
                .iter()
                .find(|(_, n)| n.role() == rune::accesskit::Role::Tree)
                .unwrap();
            assert_eq!(outline.children().len(), 1000);
            assert!(outline.is_multiselectable());
            let check = |rt: &Runtime<State>, id: &str, index| {
                let tree = rt.accessibility_tree();
                let (_, book) = tree
                    .nodes
                    .iter()
                    .find(|(key, _)| *key == tree.focus)
                    .unwrap();
                assert_eq!(book.author_id(), Some(id));
                assert_eq!(book.row_index(), Some(index));
                assert_eq!(book.position_in_set(), Some(index));
                assert_eq!(book.is_selected(), Some(true));
                assert_eq!(rt.state.selected.as_deref(), Some(id));
                check_book_position(book.label().unwrap(), index, 1000);
            };
            rt.update(|s, tx| s.navigate(0, tx));
            rt.frame(0.);
            check(&rt, "book-0", 0);
            let step = if grid { Key::Right } else { Key::Down };
            for pos in 1..=4 {
                rt.key(KeyEvent::from(step.clone()));
                rt.frame(0.);
                check(&rt, &format!("book-{pos}"), pos);
            }
            assert!(rt.accessibility_action("book-939", Action::Focus, None));
            for _ in 0..3 {
                rt.frame(0.1);
            }
            check(&rt, "book-939", 939);
            rt.update(|s, tx| {
                s.reverse = true;
                s.refresh();
                s.navigate(0, tx);
            });
            rt.frame(0.);
            check(&rt, "book-939", 60);
            rt.update(|s, tx| s.navigate(939, tx));
            rt.frame(0.);
            check(&rt, "book-0", 999);
        }
    }

    #[test]
    fn macos_exposes_every_selected_book_but_only_draws_nearby_content() {
        use rune::accesskit::{Action, Role};
        for grid in [false, true] {
            let mut rt = library_with_books(100, grid, library_view::<true>);
            rt.update(|s, tx| s.mark_all(tx));
            rt.frame(0.);
            let tree = rt.accessibility_tree();
            let (_, list) = tree
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Tree)
                .unwrap();
            assert_eq!(list.children().len(), 100);
            for (i, id) in list.children().iter().enumerate() {
                let (_, option) = tree.nodes.iter().find(|(key, _)| key == id).unwrap();
                assert_eq!(option.role(), Role::TreeItem);
                assert_eq!(option.is_selected(), Some(true));
                assert_eq!(option.position_in_set(), Some(i));
                assert_eq!(option.row_index(), Some(i));
                assert_eq!(option.author_id(), Some(format!("book-{i}").as_str()));
                check_book_position(option.label().unwrap(), i, 100);
            }
            assert!(rt.presented("tick-book-0").is_some());
            assert!(rt.presented("tick-book-99").is_none());
            assert!(rt.accessibility_action("book-99", Action::Focus, None));
            for _ in 0..10 {
                rt.frame(0.1);
            }
            assert_eq!(rt.presented_focus_key(), Some("book-99"));
            let [x, y, w, h] = rt.presented("book-99").unwrap().0;
            let [tx, ty, _, _] = rt.presented("tick-book-99").unwrap().0;
            assert!((x..x + w).contains(&tx) && (y..y + h).contains(&ty));
            assert!(rt.presented("tick-book-0").is_none());
            click(&mut rt, "book-99", Mods::NONE, false);
            assert_eq!(rt.state.marked.len(), 99);
            assert!(!rt.state.marked.contains("book-99"));
            assert!(rt.accessibility_action("book-99", Action::Click, None));
            rt.frame(0.);
            assert!(rt.state.marked.contains("book-99"));
            rt.update(|s, _| {
                s.filter = Filter::Favorites;
                s.refresh();
            });
            rt.frame(0.);
            let tree = rt.accessibility_tree();
            let (_, list) = tree
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Tree)
                .unwrap();
            assert_eq!(list.children().len(), 1);
            let (_, only) = tree
                .nodes
                .iter()
                .find(|(id, _)| id == &list.children()[0])
                .unwrap();
            assert_eq!(only.author_id(), Some("book-3"));
            assert_eq!(only.is_selected(), Some(true));
            assert_eq!(only.row_index(), Some(0));
            check_book_position(only.label().unwrap(), 0, 1);
        }
    }

    #[test]
    fn library_options_follow_focus_marks_and_filtered_positions() {
        use rune::{Key, KeyEvent, accesskit::Role};
        let (container, item) = if cfg!(target_os = "macos") {
            (Role::Tree, Role::TreeItem)
        } else {
            (Role::ListBox, Role::ListBoxOption)
        };
        for grid in [false, true] {
            let mut rt = library_with_books(100, grid, library);
            rt.update(|s, tx| s.navigate(0, tx));
            rt.frame(0.);
            let check = |rt: &mut Runtime<State>, size, id: &str, pos, selected| {
                let tree = rt.accessibility_tree();
                let list = tree
                    .nodes
                    .iter()
                    .find(|(_, n)| n.role() == container)
                    .unwrap();
                assert!(list.1.is_multiselectable());
                assert_eq!(list.1.size_of_set(), Some(size));
                let (_, book) = tree
                    .nodes
                    .iter()
                    .find(|(_, n)| n.author_id() == Some(id) && n.role() == item)
                    .unwrap();
                assert_eq!(book.position_in_set(), Some(pos));
                assert_eq!(book.is_selected(), Some(selected));
                assert!(!book.label().unwrap().contains("selected"));
                if item == Role::TreeItem {
                    check_book_position(book.label().unwrap(), pos, size);
                } else {
                    assert!(!book.label().unwrap().contains(" of "));
                }
            };
            check(&mut rt, 100, "book-0", 0, true);
            let step = || if grid { Key::Right } else { Key::Down };
            let space = || Key::Text(" ".into());
            for key in [space(), step(), step()] {
                rt.key(KeyEvent::from(key));
                rt.frame(0.);
            }
            rt.update(|_, tx| assert_eq!(tx.focused(), Some("book-2")));
            check(&mut rt, 100, "book-2", 2, false);
            rt.key(KeyEvent::from(space()));
            rt.frame(0.);
            check(&mut rt, 100, "book-2", 2, true);
            assert_eq!(rt.state.marked.len(), 2);
            rt.key(KeyEvent::from(space()));
            rt.frame(0.);
            check(&mut rt, 100, "book-2", 2, false);
            rt.key(KeyEvent::from(step()));
            rt.frame(0.);
            rt.key(KeyEvent {
                key: space(),
                mods: Mods {
                    shift: true,
                    ..Mods::NONE
                },
            });
            rt.frame(0.);
            assert_eq!(rt.state.marked.len(), 3);
            rt.update(|s, tx| s.navigate(96, tx));
            for _ in 0..10 {
                rt.frame(0.1);
            }
            check(&mut rt, 100, "book-99", 99, false);
            rt.update(|s, _| {
                s.filter = Filter::Favorites;
                s.refresh();
            });
            rt.frame(0.);
            check(&mut rt, 1, "book-3", 0, true);
            assert_eq!(rt.state.shown_marks(), 1);
        }
    }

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
            assert!(rt.presented(&format!("tick-{}", ids[1])).is_some());
            assert!(rt.presented(&format!("tick-{}", ids[2])).is_none());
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
}
