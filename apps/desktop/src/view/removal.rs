//! Confirm that a book leaves the library.
use super::*;
use hanni_desktop::catalog::{
    Error,
    removal::{RemovalPreview, Removed},
};
use rune_kit::Dialog;

pub struct Removal {
    id: String,
    /// Unknown while Hanni looks for the original file.
    preview: Option<RemovalPreview>,
    error: String,
    busy: bool,
}

impl State {
    pub fn start_removal(&mut self, tx: &mut Tx) {
        let Some(id) = self.current().map(|b| b.id.clone()) else {
            return;
        };
        self.pending_details = None;
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Job::PreviewRemoval(id.clone()));
        }
        self.removal = Some(Removal {
            id,
            preview: None,
            error: String::new(),
            busy: false,
        });
        tx.focus("removal-cancel", true);
        tx.instant()
    }
    pub fn removal_preview(&mut self, id: &str, result: Result<RemovalPreview, Error>) {
        if let Some(r) = self.removal.as_mut().filter(|r| r.id == id) {
            match result {
                Ok(preview) => r.preview = Some(preview),
                Err(e) => r.error = e.to_string(),
            }
        }
    }
    pub fn removal_done(
        &mut self,
        id: &str,
        result: Result<Removed, Error>,
        books: Result<Vec<LibraryBook>, Error>,
        tx: &mut Tx,
    ) {
        let removed = match result {
            Ok(removed) => removed,
            Err(e) => {
                if let Some(r) = &mut self.removal {
                    r.busy = false;
                    r.error = e.to_string();
                }
                return;
            }
        };
        let title = self.books.iter().find(|b| b.id == id);
        let title = title.map(|b| b.title.clone()).unwrap_or_default();
        // Stay at the same place of the list.
        let at = self.visible.iter().position(|&i| self.books[i].id == id);
        self.selected = at.and_then(|at| {
            let next = self.visible.get(at + 1);
            let next = next.or_else(|| at.checked_sub(1).and_then(|i| self.visible.get(i)));
            next.map(|&i| self.books[i].id.clone())
        });
        self.removal = None;
        self.inspect = false;
        // The last edit may be about this book.
        self.undo = None;
        self.covers.retain(|(k, ..)| k != id);
        self.years.remove(id);
        self.damaged.retain(|(k, ..)| k != id);
        self.status = format!("Removed “{title}” from the library.");
        if let Some(folder) = removed.kept {
            self.status.push_str(&format!(
                " Its folder has other files and stays: {}",
                folder.display()
            ));
        } else if removed.pending {
            self.status.push_str(
                " Some of its files are in use. Hanni will delete them next time it opens.",
            );
        }
        match books {
            Ok(books) => {
                self.replace_books(books);
                self.refresh()
            }
            Err(e) => self.status = e.to_string(),
        }
        self.studio_send(crate::studio::Work::Refresh);
        tx.announce(self.status.clone(), rune::LiveRegion::Polite);
        tx.focus(
            self.selected.clone().unwrap_or_else(|| "search".into()),
            true,
        );
        tx.instant()
    }
}

/// “A”, “A and B” or “A, B and C”.
fn list(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}
fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

pub(super) fn dialog(s: &State, p: Theme, layer: &mut Vec<El>) {
    let Some(r) = &s.removal else { return };
    let Some(b) = s.books.iter().find(|b| b.id == r.id) else {
        return;
    };
    let line = |value: String, color: Color| {
        text(value)
            .font(TextStyle::new(14., 450.).lh(20.))
            .color(color)
            .w_full()
            .wrap_anywhere()
    };
    let mut parts = vec!["its copy of the book".to_owned()];
    if let Some(v) = &r.preview {
        if v.converted > 0 {
            parts.push(plural(v.converted, "converted copy", "converted copies"));
        }
        if v.marks > 0 {
            parts.push(plural(v.marks, "bookmark or note", "bookmarks and notes"));
        }
    }
    if b.opened_at > 0 {
        parts.push("your reading position".into());
    }
    let mut info = col()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .gap(10.)
        .child(
            col()
                .w_full()
                .gap(3.)
                .child(
                    text(b.title.clone())
                        .font(TextStyle::new(16., 620.).lh(22.))
                        .color(p.ink)
                        .w_full()
                        .wrap_anywhere(),
                )
                .child(line(author(b).to_owned(), p.soft)),
        )
        .child(line(
            format!("Hanni will delete {}. This cannot be undone.", list(&parts)),
            p.ink,
        ));
    let mut only_copy = false;
    if !r.error.is_empty() {
        info = info.child(line(r.error.clone(), p.rust).live_region(rune::LiveRegion::Assertive));
    }
    match &r.preview {
        None if r.error.is_empty() => {
            info = info.child(line("Looking for your original file…".into(), p.soft))
        }
        Some(RemovalPreview {
            original: Some(path),
            ..
        }) => {
            info = info.child(line(
                format!("Your original file stays at {}", path.display()),
                p.soft,
            ))
        }
        Some(_) => {
            only_copy = true;
            info = info.child(
                line(
                    "Hanni cannot find the original file, so this may be your only copy. Export it first if you want to keep it."
                        .into(),
                    p.rust,
                )
                .key("removal-only-copy")
                .live_region(rune::LiveRegion::Polite),
            )
        }
        None => {}
    }
    let mut footer = row().w_full().center_y().gap(8.);
    if only_copy {
        footer = footer.child(
            action("removal-export", "Export…", p, |s, tx| {
                s.removal = None;
                s.start_export(tx)
            })
            .border(1., p.line)
            .disabled(r.busy),
        );
    }
    let wait = r.busy || r.preview.is_none();
    let mut remove = button(
        "removal-confirm",
        "Remove from library",
        p,
        |s: &mut State, _| {
            let Some(r) = s.removal.as_mut().filter(|r| !r.busy) else {
                return;
            };
            r.busy = true;
            r.error.clear();
            let id = r.id.clone();
            s.send(Job::Remove(id))
        },
    )
    .border(1., p.rust)
    .child(label("Remove", 15., p.rust));
    if wait {
        remove = remove.disabled(true).opacity(0.45);
    }
    footer = footer
        .child(el().grow(1.))
        .child(action("removal-cancel", "Cancel", p, |s, _| s.removal = None).disabled(r.busy))
        .child(remove);
    Dialog::new("removal-dialog", "Remove from library?")
        .open(true)
        .width(470.)
        .fit()
        .body_padded(true)
        .close_disabled(r.busy)
        .click_outside(!r.busy)
        .on_close(|s: &mut State| s.removal = None)
        .child(
            row()
                .w_full()
                .gap(16.)
                .child(cover(s, b, 76., p))
                .child(info),
        )
        .footer(footer)
        .build(&kit(p), layer);
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanni_desktop::catalog::Catalog;
    use rune::{Env, Runtime};

    fn click(rt: &mut Runtime<State>, key: &str) {
        let [x, y, w, h] = rt
            .presented(key)
            .unwrap_or_else(|| panic!("missing {key}"))
            .0;
        let (x, y) = (x + w / 2., y + h / 2.);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(rt)
    }
    fn settle(rt: &mut Runtime<State>) {
        for _ in 0..6 {
            rt.frame(0.08);
        }
    }

    #[test]
    fn a_book_goes_only_after_confirming() {
        for width in [330., 1200.] {
            let dir = tempfile::tempdir().unwrap();
            let mut db = Catalog::open(&dir.path().join("library")).unwrap();
            for name in ["Alpha", "Beta", "Gamma"] {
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
                ..Default::default()
            };
            s.replace_books(db.library_books().unwrap());
            s.refresh();
            let beta = s.books[1].id.clone();
            let gamma = s.books[2].id.clone();
            s.selected = Some(beta.clone());
            let mut rt = Runtime::new(s, library, (width, 800.), Env::new(false, 1.));
            settle(&mut rt);
            rt.update(State::start_removal);
            settle(&mut rt);
            // Nothing can be removed before knowing what it would delete.
            click(&mut rt, "removal-confirm");
            assert!(!rx.try_iter().any(|j| matches!(j, Job::Remove(_))));
            let preview = db.preview_removal(&beta);
            let id = beta.clone();
            rt.update(move |s, _| s.removal_preview(&id, preview));
            settle(&mut rt);
            assert!(rt.presented("removal-only-copy").is_some());
            for key in ["removal-export", "removal-cancel", "removal-confirm"] {
                let [x, _, w, _] = rt.presented(key).unwrap().0;
                assert!(x >= 0. && x + w <= width, "{key} at {width}");
            }
            click(&mut rt, "removal-cancel");
            assert!(rt.state.removal.is_none());
            assert_eq!(rt.state.books.len(), 3);

            rt.update(State::start_removal);
            let preview = db.preview_removal(&beta);
            let id = beta.clone();
            rt.update(move |s, _| s.removal_preview(&id, preview));
            settle(&mut rt);
            click(&mut rt, "removal-confirm");
            assert!(
                rx.try_iter()
                    .any(|j| matches!(j, Job::Remove(id) if id == beta))
            );
            let result = db.remove_book(&beta);
            let books = db.library_books();
            let id = beta.clone();
            rt.update(move |s, tx| s.removal_done(&id, result, books, tx));
            settle(&mut rt);
            assert!(rt.state.removal.is_none());
            assert_eq!(rt.state.books.len(), 2);
            assert_eq!(rt.state.selected.as_ref(), Some(&gamma));
            assert!(rt.state.status.contains("Beta"));
        }
    }
}
