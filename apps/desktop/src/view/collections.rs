mod icons;
use super::*;
use crate::organize::{CollectionAction, CollectionDialog};
use hanni_desktop::catalog::organizer::fold;
pub(super) use icons::badge;
use rune_kit::{Dialog, Menu, MenuEntry, MenuItem};

fn begin(s: &mut State, action: CollectionAction, tx: &mut Tx) {
    let name = match &action {
        CollectionAction::Edit(old, _) => TextEdit::new(old.clone()),
        _ => TextEdit::default(),
    };
    s.pending_details = None;
    s.collection_dialog = Some(CollectionDialog {
        action,
        picking: false,
        name,
        error: String::new(),
        saving: false,
    });
    tx.focus("collection-name", true);
    tx.instant();
}

fn submit(s: &mut State, tx: &mut Tx) {
    let Some(d) = &mut s.collection_dialog else {
        return;
    };
    if d.saving {
        return;
    }
    let name = d.name.text.trim().to_owned();
    if name.is_empty() {
        d.error = "Enter a collection name.".into();
        tx.focus("collection-name", true);
        return;
    }
    let action = d.action.clone();
    if let CollectionAction::Edit(old, style) = &action
        && old == &name
        && *style == icons::style(s, old)
    {
        s.collection_dialog = None;
        return;
    }
    s.collection_dialog.as_mut().unwrap().saving = true;
    s.send(Job::Collection(action, name));
}

/// Take books out of the collection being shown.
pub(super) fn leave(s: &State, ids: Vec<String>) -> Option<MenuItem> {
    let Filter::Collection(name) = &s.filter else {
        return None;
    };
    let name = name.clone();
    Some(
        MenuItem::new("Remove from collection")
            .key("remove-from-collection")
            .icon(&rune_kit::glyphs::MINUS)
            .help(format!("Remove from “{name}” and keep in All books"))
            .on_select(move |s: &mut State| {
                s.send(Job::Collection(
                    CollectionAction::Remove(ids.clone()),
                    name.clone(),
                ))
            }),
    )
}

pub(super) fn submenu(s: &State, books: &[&LibraryBook], p: Theme) -> MenuItem {
    let all: Vec<_> = books.iter().map(|b| b.id.clone()).collect();
    let ids = all.clone();
    let mut entries = vec![MenuEntry::item(
        MenuItem::new("Create collection…")
            .key("collection-create")
            .on_select_tx(move |s, tx| {
                begin(
                    s,
                    CollectionAction::Create(ids.clone(), Default::default()),
                    tx,
                )
            }),
    )];
    if !s.collections.is_empty() {
        entries.push(MenuEntry::Separator);
    }
    for (i, (name, _)) in s.collections.iter().enumerate() {
        let ids = all.clone();
        let name = name.clone();
        let key = fold(&name);
        let member = books
            .iter()
            .all(|b| b.details.collections.iter().any(|n| fold(n) == key));
        entries.push(MenuEntry::item(
            MenuItem::new(&name)
                .key(format!("collection-add-{i}"))
                .lead(badge(s, &name, p, 16.))
                .help(&name)
                .checked(member)
                .disabled(member)
                .on_select(move |s: &mut State| {
                    s.send(Job::Collection(
                        CollectionAction::Add(ids.clone()),
                        name.clone(),
                    ))
                }),
        ));
    }
    MenuItem::new("Add to collection")
        .key("add-to-collection")
        .icon(&rune_kit::glyphs::FOLDER)
        .submenu_entries(entries)
        .submenu_min_width(208.)
}

pub(super) fn overlays(s: &State, p: Theme, layer: &mut Vec<El>) {
    let kit = kit(p);
    if s.collection_context.is_open() {
        let (x, y) = s.context_point;
        let (key, kind, name) = s.label_target.clone();
        let mut menu = Menu::new("collection-context")
            .at(x, y)
            .focus_return(key)
            .label(&name)
            .open_state(&s.collection_context, |s: &mut State| {
                &mut s.collection_context
            })
            .standard()
            .min_width(202.)
            .surface_fill(p.paper)
            .border_color(p.line);
        let old = name.clone();
        if kind == "collection" {
            menu = menu.item(
                MenuItem::new("Edit collection…")
                    .key("collection-edit")
                    .icon(&EDIT)
                    .on_select_tx(move |s, tx| {
                        begin(
                            s,
                            CollectionAction::Edit(old.clone(), icons::style(s, &old)),
                            tx,
                        )
                    }),
            );
        } else if kind == "shelf" {
            menu = menu.item(
                MenuItem::new("Edit smart shelf…")
                    .key("shelf-edit")
                    .icon(&EDIT)
                    .on_select_tx(move |s: &mut State, tx| {
                        let query = s.shelves.iter().find(|(n, _)| *n == old);
                        let query = query.map(|(_, q)| q.clone()).unwrap_or_default();
                        s.edit_shelf(old.clone(), query, tx)
                    }),
            );
        }
        menu = if kind == "shelf" {
            menu.item(
                MenuItem::new("Remove smart shelf")
                    .key("shelf-remove")
                    .icon(&rune_kit::glyphs::MINUS)
                    .on_select_tx(move |s: &mut State, tx| s.remove_shelf(name.clone(), tx)),
            )
        } else {
            menu.item(
                MenuItem::new(if kind == "collection" {
                    "Combine or remove…"
                } else {
                    "Rename, combine or remove…"
                })
                .key("label-manage")
                .icon(&rune_kit::glyphs::FOLDER)
                .on_select_tx(move |s: &mut State, tx| s.manage_label(kind, name.clone(), tx)),
            )
        };
        menu.build_overlay(&kit, layer);
    }
    let Some(d) = &s.collection_dialog else {
        return;
    };
    let (title, save, style, description) = match &d.action {
        CollectionAction::Create(ids, style) => (
            "Create collection",
            "Create and add",
            style,
            match s.books.iter().find(|b| ids.contains(&b.id)) {
                Some(b) if ids.len() == 1 => {
                    format!("Add “{}” to the new collection.", b.title)
                }
                _ => format!(
                    "Add {} to the new collection.",
                    organize::books_count(ids.len())
                ),
            },
        ),
        CollectionAction::Edit(_, style) => (
            "Edit collection",
            "Save",
            style,
            "Choose a name and icon for this collection.".to_owned(),
        ),
        CollectionAction::Add(_) | CollectionAction::Remove(_) => return,
    };
    let mut body = col()
        .w_full()
        .gap(12.)
        .child(text(description).color(p.soft).w_full().wrap_anywhere())
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(icons::toggle(style, p).disabled(d.saving))
                .child(
                    el().grow(1.).min_w(0.).child(
                        TextInput::new(&d.name)
                            .label("Collection name")
                            .placeholder("Collection name")
                            .height(36.)
                            .width(None)
                            .disabled(d.saving)
                            .on_edit(|s: &mut State| {
                                &mut s.collection_dialog.as_mut().unwrap().name
                            })
                            .on_submit(submit)
                            .build(&kit)
                            .key("collection-name"),
                    ),
                ),
        );
    if d.picking {
        body = body.child(icons::picker(style, p).disabled(d.saving));
    }
    if !d.error.is_empty() {
        body = body.child(
            text(d.error.clone())
                .color(p.rust)
                .w_full()
                .wrap_anywhere()
                .live_region(rune::LiveRegion::Assertive),
        );
    }
    Dialog::new("collection-dialog", title)
        .open(true)
        .width(420.)
        .fit()
        .body_padded(true)
        .close_disabled(d.saving)
        .click_outside(!d.saving)
        .on_close(|s: &mut State| s.collection_dialog = None)
        .child(body)
        .footer(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(el().grow(1.))
                .child(
                    action("collection-cancel", "Cancel", p, |s, _| {
                        s.collection_dialog = None
                    })
                    .disabled(d.saving),
                )
                .child(primary("collection-save", save, p, submit).disabled(d.saving)),
        )
        .build(&kit, layer);
}

impl State {
    pub(crate) fn follow_rename(&mut self, old: &str, new: &str) {
        if matches!(&self.filter, Filter::Collection(name) if fold(name)==fold(old)) {
            self.filter = Filter::Collection(new.to_owned());
        } else if self.filter == Filter::All
            && self.search.text == organize::tag_term("collection", old)
        {
            self.search = TextEdit::new(organize::tag_term("collection", new));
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

    #[test]
    fn clearing_search_stays_in_the_collection_until_back() {
        let mut books = sample_books();
        books[0].details.collections = vec!["Manga".into()];
        let mut s = State {
            ready: true,
            ..Default::default()
        };
        s.replace_books(books);
        s.search = TextEdit::new("Beta");
        s.refresh();
        let mut rt = Runtime::new(s, library, (1200., 800.), Env::new(false, 1.));
        for _ in 0..4 {
            rt.frame(0.08);
        }
        click(&mut rt, "Collections-0", false);
        assert!(rt.state.search.text.is_empty());
        assert_eq!(rt.state.visible, [0]);
        rt.update(|s, tx| {
            s.search = TextEdit::new("Beta");
            s.reset(tx);
        });
        assert!(rt.state.visible.is_empty());
        rt.update(|s, tx| {
            s.search = TextEdit::default();
            s.reset(tx);
        });
        assert_eq!(rt.state.visible, [0]);
        assert!(rt.state.filter == Filter::Collection("Manga".into()));
        click(&mut rt, "Covers", false);
        assert_eq!(rt.state.visible, [0]);
        click(&mut rt, "collection-back", false);
        assert!(rt.state.filter == Filter::All);
        assert_eq!(rt.state.visible.len(), 2);
        assert!(rt.state.grid);
    }
    #[test]
    fn create_add_and_rename_from_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Catalog::open(&dir.path().join("library")).unwrap();
        for name in ["Alpha", "Beta"] {
            let path = dir.path().join(format!("{name}.txt"));
            std::fs::write(&path, name).unwrap();
            let plan = db.plan_import(&path).unwrap();
            db.commit_import(plan).unwrap();
        }
        let (jobs, rx) = std::sync::mpsc::channel();
        let mut s = State {
            jobs: Some(jobs),
            ready: true,
            ..Default::default()
        };
        s.replace_books(db.library_books().unwrap());
        s.refresh();
        let a = s.books[0].id.clone();
        let b = s.books[1].id.clone();
        let mut rt = Runtime::new(s, library, (1200., 800.), Env::new(false, 1.));
        for _ in 0..4 {
            rt.frame(0.08);
        }
        let apply = |rt: &mut Runtime<State>, db: &mut Catalog| {
            let (action, name) = rx
                .try_iter()
                .find_map(|j| {
                    if let Job::Collection(a, n) = j {
                        Some((a, n))
                    } else {
                        None
                    }
                })
                .expect("collection job");
            let result = action.apply(db, &name);
            assert!(result.is_ok(), "{result:?}");
            let books = db.library_books();
            let profiles = db.collection_profiles().unwrap();
            let last = db.last_edit().unwrap();
            rt.update(move |s, tx| {
                s.profiles = profiles;
                action.finish(s, tx, name, result, books, last)
            });
            for _ in 0..6 {
                rt.frame(0.08);
            }
        };
        click(&mut rt, &b, true);
        click(&mut rt, "add-to-collection", false);
        click(&mut rt, "collection-create", false);
        let [_, _, input_width, _] = rt.presented("collection-name").unwrap().0;
        assert!(input_width > 150., "collection field width: {input_width}");
        click(&mut rt, "collection-save", false);
        assert!(
            !rt.state
                .collection_dialog
                .as_ref()
                .unwrap()
                .error
                .is_empty()
        );
        click(&mut rt, "collection-icon", false);
        click(&mut rt, "icon-Flower", false);
        click(&mut rt, "color-Pink", false);
        rt.update(|s, _| s.collection_dialog.as_mut().unwrap().name = TextEdit::new("Manga"));
        rt.frame(0.1);
        click(&mut rt, "collection-save", false);
        apply(&mut rt, &mut db);
        let original = rt.state.profiles["manga"].clone();
        assert_eq!(original.style.icon, "Flower");
        assert_eq!(original.style.color, "Pink");
        assert_eq!(db.details(&b).unwrap().collections, ["Manga"]);
        assert!(db.details(&a).unwrap().collections.is_empty());
        assert!(
            CollectionAction::Create(vec![a.clone()], Default::default())
                .apply(&mut db, "manga")
                .is_err()
        );
        rt.update(|s, _| s.grid = true);
        for _ in 0..6 {
            rt.frame(0.08);
        }
        click(&mut rt, &a, true);
        assert!(rt.presented("remove-from-collection").is_none());
        click(&mut rt, "add-to-collection", false);
        assert!(rt.presented("collection-create").is_some());
        click(&mut rt, "collection-add-0", false);
        apply(&mut rt, &mut db);
        assert_eq!(rt.state.collections, [("Manga".into(), 2)]);
        assert!(!rt.state.book_context.is_open());
        click(&mut rt, "Collections-0", false);
        click(&mut rt, "Collections-0", true);
        click(&mut rt, "collection-edit", false);
        assert_eq!(
            rt.state.collection_dialog.as_ref().unwrap().name.text,
            "Manga"
        );
        click(&mut rt, "collection-icon", false);
        click(&mut rt, "collection-reset", false);
        click(&mut rt, "collection-cancel", false);
        assert_eq!(rt.state.profiles["manga"], original);
        click(&mut rt, "Collections-0", true);
        click(&mut rt, "collection-edit", false);
        rt.update(|s, _| s.collection_dialog.as_mut().unwrap().name = TextEdit::new("My manga"));
        rt.frame(0.1);
        click(&mut rt, "collection-save", false);
        apply(&mut rt, &mut db);
        assert_eq!(rt.state.profiles["my manga"].id, original.id);
        assert_eq!(rt.state.profiles["my manga"].style, original.style);
        assert_eq!(rt.state.collections, [("My manga".into(), 2)]);
        assert_eq!(rt.state.visible.len(), 2);
        assert!(rt.state.filter == Filter::Collection("My manga".into()));
        assert!(rt.state.search.text.is_empty());
        CollectionAction::Create(vec![b.clone()], Default::default())
            .apply(&mut db, "Other")
            .unwrap();
        click(&mut rt, &b, true);
        click(&mut rt, "remove-from-collection", false);
        apply(&mut rt, &mut db);
        assert_eq!(
            rt.state.collections,
            [("My manga".into(), 1), ("Other".into(), 1)]
        );
        assert_eq!(rt.state.visible.len(), 1);
        assert_eq!(rt.state.current().unwrap().id, a);
        assert_eq!(db.details(&b).unwrap().collections, ["Other"]);
        assert!(db.verified_path(&b).unwrap().is_file());
        // The message about the change offers to take it back, and only that message.
        rt.update(|s, _| s.status = "Something else.".into());
        for _ in 0..3 {
            rt.frame(0.1);
        }
        assert!(rt.presented("undo").is_none());
        rt.update(|s, _| s.status = s.undo.as_ref().unwrap().0.clone());
        rt.frame(0.1);
        click(&mut rt, "undo", false);
        assert!(rt.state.undo.is_none());
        let plan = rx
            .try_iter()
            .find_map(|j| match j {
                Job::Organize(crate::organize::Work::Undo(plan)) => Some(plan),
                _ => None,
            })
            .expect("undo job");
        db.undo_edits(plan).unwrap();
        assert_eq!(db.details(&b).unwrap().collections, ["My manga", "Other"]);
        db.undo_edits(db.last_edit().unwrap().unwrap()).unwrap();
        db.undo_edits(db.last_edit().unwrap().unwrap()).unwrap();
        assert!(
            db.library_books()
                .unwrap()
                .iter()
                .all(|b| b.details.collections == ["Manga"])
        );
    }
}
