//! The catalog and all file access stay on a single worker.
use crate::{Review, State, thumbnail};
use hanni_desktop::catalog::ImportPlan;
use hanni_desktop::catalog::{Catalog, ImportOutcome};
use rune::{AppHandle, Pixels};
use std::{path::PathBuf, sync::mpsc::Receiver};

pub enum Job {
    Preview(PathBuf),
    Commit(Box<ImportPlan>),
    Favorite(String, bool),
    Rename(String, String),
    Open(String),
    Reveal(String),
    Cover(String),
}

fn apply(db: &mut Catalog, task: Job) -> Result<String, String> {
    match task {
        Job::Favorite(id, value) => db
            .set_favorite(&id, value)
            .map(|_| "Favorite updated".into())
            .map_err(|e| e.to_string()),
        Job::Rename(id, title) => db
            .rename(&id, &title)
            .map(|_| "Title saved".into())
            .map_err(|e| e.to_string()),
        Job::Reveal(id) => {
            let path = db.asset_path(&id).map_err(|e| e.to_string())?;
            rune::reveal_path(path).map_err(|_| "Could not show the library copy.".to_string())?;
            Ok("Requested library copy in file manager".into())
        }
        Job::Open(id) => {
            let path = db.asset_path(&id).map_err(|e| e.to_string())?;
            rune::open_path(path)
                .map_err(|_| "Could not open the book in an external reader.".to_string())?;
            Ok("Sent to external reader".into())
        }
        Job::Cover(_) | Job::Preview(_) | Job::Commit(_) => unreachable!(),
    }
}

pub fn run(root: PathBuf, receiver: Receiver<Job>, ui: AppHandle<State>) {
    let mut db = match Catalog::open(&root) {
        Ok(db) => db,
        Err(e) => {
            ui.update(move |s, _| s.status = e.to_string());
            return;
        }
    };
    let mut note = String::new();
    loop {
        let books = db.library_books();
        ui.update(move |s, tx| match books {
            Ok(books) => {
                s.books = books;
                s.status = note;
                s.refresh();
                if !s.ready {
                    s.ready = true;
                    s.begin(std::env::args_os().skip(2).map(PathBuf::from).collect(), tx);
                }
                tx.instant()
            }
            Err(e) => s.status = e.to_string(),
        });
        loop {
            match receiver.recv() {
                Err(_) => return,
                Ok(Job::Preview(path)) => {
                    let review = match db.plan_epub(&path) {
                        Ok(plan) => Review::Ready(Box::new(plan)),
                        Err(e) => Review::Failed(e.to_string()),
                    };
                    ui.update(move |s, tx| {
                        s.batch.review = Some(review);
                        tx.instant();
                        tx.focus("cancel-batch", true);
                    });
                }
                Ok(Job::Commit(plan)) => {
                    let result = db
                        .commit_epub(*plan)
                        .and_then(|outcome| Ok((outcome, db.library_books()?)));
                    ui.update(move |s, tx| match result {
                        Ok((outcome, books)) => {
                            s.books = books;
                            match outcome {
                                ImportOutcome::Imported(id) => {
                                    s.batch.added += 1;
                                    s.filter = Default::default();
                                    s.search = Default::default();
                                    s.order = crate::Sort::Added;
                                    s.reverse = false;
                                    s.selected = Some(id);
                                }
                                ImportOutcome::Duplicate(_) => s.batch.skipped += 1,
                            }
                            s.refresh();
                            s.batch.files.pop_front();
                            s.next_file(tx);
                        }
                        Err(e) => {
                            s.batch.review = Some(Review::Failed(e.to_string()));
                            tx.instant();
                            tx.focus("cancel-batch", true);
                        }
                    });
                }
                Ok(Job::Cover(id)) => {
                    let path = db.asset_path(&id).ok();
                    let year = path.as_deref().and_then(thumbnail::year);
                    let image = path
                        .as_deref()
                        .and_then(thumbnail::read)
                        .map(|im| Pixels::from_rgba(im.width(), im.height(), im.into_raw()));
                    ui.update(move |s, tx| {
                        s.loaded(id, year, image);
                        tx.instant()
                    });
                }
                Ok(job) => {
                    note = apply(&mut db, job).unwrap_or_else(|e| e);
                    break;
                }
            }
        }
    }
}
