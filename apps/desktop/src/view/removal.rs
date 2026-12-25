//! Confirm that a book leaves the library.
use super::*;
use hanni_desktop::catalog::{
    Error,
    removal::{RemovalPreview, Removed},
};
use rune_kit::Dialog;
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub struct Removal {
    ids: Vec<String>,
    /// Unknown while Hanni looks for the original files.
    previews: Option<HashMap<String, RemovalPreview>>,
    error: String,
    busy: bool,
    stop: Arc<AtomicBool>,
}
impl Drop for Removal {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Removal {
    /// Books whose original file was not found, so Hanni may have the only copy.
    fn only_copies(&self) -> Vec<&String> {
        let Some(previews) = &self.previews else {
            return Vec::new();
        };
        let lost = |id: &&String| previews.get(*id).is_some_and(|v| v.original.is_none());
        self.ids.iter().filter(lost).collect()
    }
}

impl State {
    pub fn start_removal(&mut self, tx: &mut Tx) {
        if let Some(id) = self.current().map(|b| b.id.clone()) {
            self.ask_removal(vec![id], tx)
        }
    }
    pub fn ask_removal(&mut self, ids: Vec<String>, tx: &mut Tx) {
        if ids.is_empty() {
            return;
        }
        self.pending_details = None;
        let stop = Arc::new(AtomicBool::new(false));
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Job::PreviewRemoval(ids.clone(), stop.clone()));
        }
        self.removal = Some(Removal {
            ids,
            previews: None,
            error: String::new(),
            busy: false,
            stop,
        });
        tx.focus("removal-cancel", true);
        tx.instant()
    }
    pub fn removal_preview(
        &mut self,
        ids: &[String],
        result: Result<HashMap<String, RemovalPreview>, Error>,
    ) {
        if let Some(r) = self.removal.as_mut().filter(|r| r.ids == ids) {
            match result {
                // An earlier request for the same books that was stopped knows only some.
                Ok(previews) if previews.len() < ids.len() => {}
                Ok(previews) => r.previews = Some(previews),
                Err(e) => r.error = e.to_string(),
            }
        }
    }
    pub fn removal_done(
        &mut self,
        results: Vec<(String, Result<Removed, Error>)>,
        books: Result<Vec<LibraryBook>, Error>,
        tx: &mut Tx,
    ) {
        let mut gone = HashSet::new();
        let mut kept = Vec::new();
        let mut pending = false;
        let mut failed = Vec::new();
        for (id, result) in results {
            match result {
                Ok(removed) => {
                    kept.extend(removed.kept);
                    pending |= removed.pending;
                    gone.insert(id);
                }
                Err(e) => failed.push(e.to_string()),
            }
        }
        if gone.is_empty() {
            if let Some(r) = &mut self.removal {
                r.busy = false;
                r.error = failed.into_iter().next().unwrap_or_default();
            }
            return;
        }
        let what = match self.books.iter().find(|b| gone.contains(&b.id)) {
            Some(b) if gone.len() == 1 => format!("“{}”", b.title),
            _ => organize::books_count(gone.len()),
        };
        // Stay at the same place of the list.
        let id = |i: &usize| &self.books[*i].id;
        if self.selected.as_ref().is_none_or(|s| gone.contains(s)) {
            let at = self.visible.iter().position(|i| gone.contains(id(i)));
            self.selected = at.and_then(|at| {
                let stays = |i: &&usize| !gone.contains(id(i));
                let next = self.visible[at..].iter().find(stays);
                let next = next.or_else(|| self.visible[..at].iter().rfind(stays));
                next.map(|i| id(i).clone())
            });
        }
        self.removal = None;
        self.inspect = false;
        // The last edit may be about these books.
        self.undo = None;
        self.covers.retain(|(k, ..)| !gone.contains(k));
        self.years.retain(|k, _| !gone.contains(k));
        self.damaged.retain(|(k, ..)| !gone.contains(k));
        self.status = format!("Removed {what} from the library.");
        if let Some(e) = failed.first() {
            self.status.push_str(&format!(
                " {} could not be removed: {e}",
                organize::books_count(failed.len())
            ));
        }
        if let [folder] = &kept[..] {
            self.status.push_str(&format!(
                " Its folder has other files and stays: {}",
                folder.display()
            ));
        } else if !kept.is_empty() {
            self.status.push_str(&format!(
                " {} of their folders have other files and stay in {}",
                kept.len(),
                self.root.join("books").display()
            ));
        } else if pending {
            self.status
                .push_str(" Some files are in use. Hanni will delete them next time it opens.");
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
    let books: Vec<_> = s.books.iter().filter(|b| r.ids.contains(&b.id)).collect();
    let Some(&first) = books.first() else { return };
    let one = books.len() == 1;
    let line = |value: String, color: Color| {
        text(value)
            .font(TextStyle::new(14., 450.).lh(20.))
            .color(color)
            .w_full()
            .wrap_anywhere()
    };
    let mut parts = vec![if one {
        "its copy of the book".to_owned()
    } else {
        "its copies of the books".to_owned()
    }];
    if let Some(all) = &r.previews {
        let shown = || r.ids.iter().filter_map(|id| all.get(id));
        let converted = shown().map(|v| v.converted).sum();
        let marks = shown().map(|v| v.marks).sum();
        if converted > 0 {
            parts.push(plural(converted, "converted copy", "converted copies"));
        }
        if marks > 0 {
            parts.push(plural(marks, "bookmark or note", "bookmarks and notes"));
        }
    }
    if books.iter().any(|b| b.opened_at > 0) {
        parts.push(if one {
            "your reading position".into()
        } else {
            "your reading positions".into()
        });
    }
    let name = if one {
        first.title.clone()
    } else {
        organize::books_count(books.len())
    };
    let by = if one {
        author(first).to_owned()
    } else {
        // The covers say the rest, and these names say which ones they are.
        let mut names: Vec<_> = books.iter().take(3).map(|b| b.title.clone()).collect();
        if books.len() > 3 {
            names.push(format!("{} more", books.len() - 3));
        }
        list(&names)
    };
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
                    text(name)
                        .font(TextStyle::new(16., 620.).lh(22.))
                        .color(p.ink)
                        .w_full()
                        .wrap_anywhere(),
                )
                .child(line(by, p.soft)),
        )
        .child(line(
            format!("Hanni will delete {}. This cannot be undone.", list(&parts)),
            p.ink,
        ));
    if !r.error.is_empty() {
        info = info.child(line(r.error.clone(), p.rust).live_region(rune::LiveRegion::Assertive));
    }
    let lost = r.only_copies();
    if r.previews.is_none() {
        if r.error.is_empty() {
            info = info.child(line(
                if one {
                    "Looking for your original file…".into()
                } else {
                    "Looking for your original files…".into()
                },
                p.soft,
            ));
        }
    } else if !lost.is_empty() {
        let warning = if one {
            "Hanni cannot find the original file, so this may be your only copy. Export it first if you want to keep it.".into()
        } else if lost.len() == books.len() {
            "Hanni cannot find the original files, so these may be your only copies.".into()
        } else {
            let mut names: Vec<_> = books
                .iter()
                .filter(|b| lost.contains(&&b.id))
                .map(|b| format!("“{}”", b.title))
                .collect();
            if names.len() > 4 {
                let more = names.len() - 3;
                names.truncate(3);
                names.push(format!("{more} more"));
            }
            format!(
                "Hanni cannot find the original of {}, so {}.",
                list(&names),
                if lost.len() == 1 {
                    "this may be your only copy"
                } else {
                    "these may be your only copies"
                }
            )
        };
        info = info.child(
            line(warning, p.rust)
                .key("removal-only-copy")
                .live_region(rune::LiveRegion::Polite),
        );
    } else {
        let path = r.previews.as_ref().and_then(|all| all.get(&first.id));
        let path = path.and_then(|v| v.original.as_ref()).filter(|_| one);
        info = info.child(line(
            path.map_or_else(
                || "Your original files stay where they are.".into(),
                |path| format!("Your original file stays at {}", path.display()),
            ),
            p.soft,
        ));
    }
    let mut footer = row().w_full().center_y().gap(8.);
    if one && !lost.is_empty() {
        footer = footer.child(
            action("removal-export", "Export…", p, |s, tx| {
                // The export is about the book of the dialog.
                s.selected = s.removal.take().and_then(|r| r.ids.first().cloned());
                s.start_export(tx)
            })
            .border(1., p.line)
            .disabled(r.busy),
        );
    } else if !lost.is_empty() && lost.len() < books.len() {
        footer = footer.child(
            action(
                "removal-keep",
                &if lost.len() == 1 {
                    "Keep that one".to_owned()
                } else {
                    format!("Keep those {}", lost.len())
                },
                p,
                |s, _| {
                    if let Some(r) = &mut s.removal {
                        let lost: HashSet<_> = r.only_copies().into_iter().cloned().collect();
                        r.ids.retain(|id| !lost.contains(id));
                    }
                },
            )
            .border(1., p.line)
            .disabled(r.busy),
        );
    }
    let wait = r.busy || r.previews.is_none();
    let verb = if one {
        "Remove".to_owned()
    } else {
        format!("Remove {}", books.len())
    };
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
            let ids = r.ids.clone();
            s.send(Job::Remove(ids))
        },
    )
    .border(1., p.rust)
    .child(label(verb, 15., p.rust));
    if wait {
        remove = remove.disabled(true).opacity(0.45);
    }
    footer = footer
        .child(el().grow(1.))
        .child(action("removal-cancel", "Cancel", p, |s, _| s.removal = None).disabled(r.busy))
        .child(remove);
    // Several covers, one behind the other.
    let shown = books.len().min(3);
    let step = 14.;
    let mut fan = el().size(
        76. + step * (shown - 1) as f32,
        114. + step * (shown - 1) as f32,
    );
    for (i, b) in books.iter().take(shown).enumerate().rev() {
        let at = step * i as f32;
        fan = fan.child(el().absolute(at, at).child(cover(s, b, 76., p)));
    }
    Dialog::new("removal-dialog", "Remove from library?")
        .open(true)
        .width(470.)
        .fit()
        .body_padded(true)
        .close_disabled(r.busy)
        .click_outside(!r.busy)
        .on_close(|s: &mut State| s.removal = None)
        .child(row().w_full().gap(16.).child(fan).child(info))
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
            let ids = [beta.clone()];
            let preview = db
                .preview_removal(&beta)
                .map(|v| [(beta.clone(), v)].into());
            rt.update(move |s, _| s.removal_preview(&ids, preview));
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
            let ids = [beta.clone()];
            let preview = db
                .preview_removal(&beta)
                .map(|v| [(beta.clone(), v)].into());
            rt.update(move |s, _| s.removal_preview(&ids, preview));
            settle(&mut rt);
            click(&mut rt, "removal-confirm");
            assert!(
                rx.try_iter()
                    .any(|j| matches!(j, Job::Remove(ids) if ids == [beta.clone()]))
            );
            let results = vec![(beta.clone(), db.remove_book(&beta))];
            let books = db.library_books();
            rt.update(move |s, tx| s.removal_done(results, books, tx));
            settle(&mut rt);
            assert!(rt.state.removal.is_none());
            assert_eq!(rt.state.books.len(), 2);
            assert_eq!(rt.state.selected.as_ref(), Some(&gamma));
            assert!(rt.state.status.contains("Beta"));
        }
    }
}
