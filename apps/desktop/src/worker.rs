//! The catalog and all file access stay on a single worker.
use crate::{State, thumbnail};
use hanni_desktop::catalog::{Catalog, ImportOutcome};
use rune::{AppHandle, Pixels};
use std::{path::PathBuf, sync::mpsc::Receiver};

pub enum Job {
    Import(Vec<PathBuf>),
    Favorite(String, bool),
    Rename(String, String),
    Open(String),
    Reveal(String),
    Cover(String),
}

fn apply(db: &mut Catalog, task: Job) -> Result<String, String> {
    match task {
        Job::Import(files) => {
            let (mut added, mut skipped, mut failed) = (0, 0, 0);
            let mut last = String::new();
            for file in files {
                match db.import_epub(&file) {
                    Ok(ImportOutcome::Imported(_)) => added += 1,
                    Ok(ImportOutcome::Duplicate(_)) => skipped += 1,
                    Err(e) => {
                        failed += 1;
                        last = e.to_string()
                    }
                }
            }
            Ok(format!(
                "Added {added} · Already present {skipped} · Failed {failed}  {last}"
            ))
        }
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
        Job::Cover(_) => unreachable!(),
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
                s.ready = true;
                tx.instant()
            }
            Err(e) => s.status = e.to_string(),
        });
        loop {
            match receiver.recv() {
                Err(_) => return,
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
