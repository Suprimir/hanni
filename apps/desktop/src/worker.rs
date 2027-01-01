//! The catalog and all file access stay on a single worker.
use crate::{Review, State, thumbnail};
use hanni_desktop::catalog::{Catalog, Destination, ImportOutcome, ImportPlan};
use rune::{AppHandle, Pixels};
use std::{path::PathBuf, sync::mpsc::Receiver};

pub enum Job {
    Addons(crate::view::addons::Work),
    Organize(crate::organize::Work),
    Collection(crate::organize::CollectionAction, String),
    Studio(crate::studio::Work),
    Formats(String),
    Images(PathBuf, PathBuf),
    Read(crate::reader::Request),
    #[cfg(any(target_os = "linux", windows))]
    Kindle(crate::kindle::Request),
    #[cfg(any(target_os = "linux", windows))]
    Device(crate::kindle::device::Work),
    Retry(PathBuf),
    Check,
    Repair(String, Option<String>, PathBuf),
    Original(String),
    Preview(PathBuf),
    Commit(Box<ImportPlan>),
    Favorite(String, bool),
    /// Set one field of several books, with the message for when it is saved.
    Edit(Vec<String>, &'static str, String, &'static str),
    Analyze(String),
    InspectDestination(PathBuf),
    #[cfg(target_os = "linux")]
    Drives,
    #[cfg(target_os = "linux")]
    Unmount(Destination),
    Export(
        String,
        Option<String>,
        Destination,
        String,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
    ),
    Convert(
        String,
        crate::Settings,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
    ),
    Reveal(String),
    /// The flag stops it, since looking for many originals takes time.
    PreviewRemoval(Vec<String>, std::sync::Arc<std::sync::atomic::AtomicBool>),
    Remove(Vec<String>),
    Cover(String),
}

fn apply(db: &mut Catalog, task: Job) -> Result<String, String> {
    match task {
        Job::Favorite(id, value) => db
            .set_favorite(&id, value)
            .map(|_| "Favorite updated".into())
            .map_err(|e| e.to_string()),
        Job::Reveal(id) => {
            let path = db.asset_path(&id).map_err(|e| e.to_string())?;
            rune::reveal_path(path).map_err(|_| "Could not show the library copy.".to_string())?;
            Ok("Requested library copy in file manager".into())
        }
        Job::Original(id) => {
            let path = db.original_path(&id).map_err(|e| e.to_string())?;
            rune::reveal_path(path).map_err(|_| "Could not show the original.".to_string())?;
            Ok("Requested original in file manager".into())
        }
        #[cfg(any(target_os = "linux", windows))]
        Job::Device(_) | Job::Kindle(_) => unreachable!(),
        #[cfg(target_os = "linux")]
        Job::Drives | Job::Unmount(_) => unreachable!(),
        Job::Addons(_)
        | Job::Organize(_)
        | Job::Collection(..)
        | Job::Edit(..)
        | Job::Studio(_)
        | Job::Images(..)
        | Job::Formats(_)
        | Job::PreviewRemoval(..)
        | Job::Remove(_)
        | Job::Read(_)
        | Job::InspectDestination(_)
        | Job::Export(..)
        | Job::Analyze(_)
        | Job::Convert(..)
        | Job::Check
        | Job::Repair(..)
        | Job::Retry(_)
        | Job::Cover(_)
        | Job::Preview(_)
        | Job::Commit(_) => unreachable!(),
    }
}

pub fn run(root: PathBuf, receiver: Receiver<Job>, ui: AppHandle<State>) {
    let mut root = root;
    let mut db = loop {
        let location = root.clone();
        ui.update(move |s, _| s.root = location);
        match Catalog::open(&root) {
            Ok(db) => break db,
            Err(e) => {
                ui.update(move |s, tx| {
                    s.startup_error = true;
                    s.status = e.to_string();
                    tx.announce(s.status.clone(), rune::LiveRegion::Assertive);
                    tx.focus("retry-open", true)
                });
                match receiver.recv() {
                    Ok(Job::Retry(path)) => root = path,
                    _ => return,
                }
            }
        }
    };
    let mut note = db
        .recover_jobs()
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    loop {
        let issues = db.recovery_issues.clone();
        let shelves = db.saved_searches().unwrap_or_default();
        let profiles = db.collection_profiles();
        let books = db.library_books();
        ui.update(move |s, tx| match books {
            Ok(books) => {
                s.startup_error = false;
                s.issues = issues;
                s.shelves = shelves;
                s.profiles = profiles.unwrap_or_default();
                s.replace_books(books);
                s.status = note;
                s.refresh();
                if !s.ready {
                    s.ready = true;
                    s.studio_send(crate::studio::Work::Pump);
                    s.begin(std::env::args_os().skip(2).map(PathBuf::from).collect(), tx);
                }
                tx.instant()
            }
            Err(e) => s.status = e.to_string(),
        });
        #[cfg(any(target_os = "linux", windows))]
        let mut session: Option<std::process::Child> = None;
        // Coalesce edits while keeping the catalog available for foreground jobs.
        let mut pending_preview = None;
        loop {
            let incoming = if pending_preview.is_some() {
                match receiver.recv_timeout(std::time::Duration::from_millis(380)) {
                    Ok(job) => Ok(job),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        crate::studio::execute(&mut db, pending_preview.take().unwrap(), &ui);
                        continue;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        Err(std::sync::mpsc::RecvError)
                    }
                }
            } else {
                receiver.recv()
            };
            match incoming {
                Err(_) => {
                    #[cfg(any(target_os = "linux", windows))]
                    if let Some(mut child) = session.take() {
                        let _ = child.wait();
                    }
                    return;
                }
                Ok(Job::Collection(action, name)) => {
                    let result = action.apply(&mut db, &name);
                    let shelves = db.saved_searches();
                    let books = db.library_books();
                    let profiles = db.collection_profiles();
                    let last = db.last_edit().ok().flatten();
                    ui.update(move |s, tx| {
                        if let Ok(profiles) = profiles {
                            s.profiles = profiles;
                        }
                        if let Ok(shelves) = shelves {
                            s.refresh_shelves(shelves);
                        }
                        action.finish(s, tx, name, result, books, last);
                    });
                }
                Ok(Job::Edit(ids, field, value, message)) => {
                    let result = crate::organize::set_field(&mut db, ids, field, &value);
                    let books = db.library_books();
                    let last = db.last_edit().ok().flatten();
                    ui.update(move |s, tx| {
                        let result = result.map(|_| message.to_owned());
                        s.edited(result, books, last, tx)
                    });
                }
                Ok(Job::PreviewRemoval(ids, stop)) => {
                    let previews = ids
                        .iter()
                        .take_while(|_| !stop.load(std::sync::atomic::Ordering::Relaxed))
                        .map(|id| Ok((id.clone(), db.preview_removal(id)?)))
                        .collect();
                    ui.update(move |s, _| s.removal_preview(&ids, previews));
                }
                Ok(Job::Remove(ids)) => {
                    let results = ids
                        .into_iter()
                        .map(|id| {
                            let result = db.remove_book(&id);
                            (id, result)
                        })
                        .collect();
                    let books = db.library_books();
                    let profiles = db.collection_profiles();
                    ui.update(move |s, tx| {
                        if let Ok(profiles) = profiles {
                            s.profiles = profiles;
                        }
                        s.removal_done(results, books, tx)
                    });
                }
                Ok(Job::Addons(work)) => {
                    let handle = ui.clone();
                    std::thread::spawn(move || work.execute(handle));
                }
                Ok(Job::Organize(work)) => crate::organize::execute(&mut db, work, &ui),
                Ok(Job::Studio(work @ crate::studio::Work::Live { defer: true, .. })) => {
                    pending_preview = Some(work)
                }
                Ok(Job::Studio(work)) => {
                    if matches!(work, crate::studio::Work::Live { .. }) {
                        pending_preview = None;
                    }
                    crate::studio::execute(&mut db, work, &ui)
                }
                Ok(Job::Images(dir, path)) => {
                    let result = (|| -> Result<(), hanni_desktop::catalog::Error> {
                        use std::io::Write;
                        if path.try_exists()? {
                            return Err(hanni_desktop::catalog::Error::Occupied);
                        }
                        let opts = serde_json::json!({"title":dir.file_name().unwrap_or_default().to_string_lossy()});
                        let bytes = hanni_desktop::catalog::plates::folder(
                            &dir,
                            &opts,
                            &std::sync::atomic::AtomicBool::new(false),
                        )?;
                        hanni_desktop::catalog::quality::inspect(&bytes, "cbz")?;
                        let mut tmp = tempfile::NamedTempFile::new_in(
                            path.parent()
                                .ok_or(hanni_desktop::catalog::Error::Invalid)?,
                        )?;
                        tmp.write_all(&bytes)?;
                        tmp.as_file().sync_all()?;
                        tmp.persist_noclobber(&path).map_err(|e| e.error)?;
                        Ok(())
                    })();
                    ui.update(move |s, tx| match result {
                        Ok(()) => s.begin(vec![path], tx),
                        Err(e) => {
                            s.status = e.to_string();
                            tx.announce(s.status.clone(), rune::LiveRegion::Assertive);
                        }
                    });
                }
                Ok(Job::Formats(id)) => {
                    let assets = db.formats(&id);
                    let history = db.conversion_history(&id).unwrap_or_default();
                    ui.update(move |s, tx| {
                        if s.studio.open && s.selected.as_ref() == Some(&id) {
                            match assets {
                                Ok(items) => {
                                    s.studio.assets = items;
                                    s.studio.history = history;
                                }
                                Err(e) => s.studio.note = e.to_string(),
                            }
                            s.status.clear();
                            tx.instant();
                        }
                    });
                }
                Ok(Job::Read(request)) => crate::reader::execute(&db, request, &ui),
                Ok(job @ (Job::Check | Job::Repair(..))) => {
                    let mut note = String::new();
                    if let Job::Repair(id, asset, source) = job {
                        note = match db.repair_file(&id, asset.as_deref(), &source) {
                            Ok(Some(path)) => {
                                format!("Restored. Changed file preserved at {}. ", path.display())
                            }
                            Ok(None) => "Verified and restored. ".into(),
                            Err(e) => format!("{e} "),
                        };
                    }
                    let result = db.resume().and_then(|_| db.library_books());
                    let mut damaged = Vec::new();
                    if let Ok(books) = &result {
                        for book in books {
                            if db.verified_path(&book.id).is_err() {
                                damaged.push((
                                    book.id.clone(),
                                    None,
                                    format!("{} ({})", book.title, book.format.to_uppercase()),
                                ));
                            }
                            if let Ok(assets) = db.formats(&book.id) {
                                for asset in assets.into_iter().filter(|a| !a.original) {
                                    if db.verified_file(&book.id, Some(&asset.id)).is_err() {
                                        damaged.push((
                                            book.id.clone(),
                                            Some(asset.id),
                                            format!(
                                                "{} ({})",
                                                book.title,
                                                asset.format.to_uppercase()
                                            ),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    let issues = db.recovery_issues.clone();
                    ui.update(move |s, tx| {
                        s.checking = false;
                        s.issues = issues;
                        s.damaged = damaged;
                        s.covers.clear();
                        s.years.clear();
                        s.status = match result {
                            Ok(books) => {
                                s.replace_books(books);
                                s.refresh();
                                note.trim().to_owned()
                            }
                            Err(e) => {
                                s.check_failed = true;
                                format!("{note}{e}")
                            }
                        };
                        let result = if s.check_failed {
                            s.status.clone()
                        } else {
                            format!("{} {}", s.status, s.check_result())
                        };
                        tx.announce(result, rune::LiveRegion::Polite);
                        tx.scroll_to("library-check", 0., 0.);
                        tx.instant();
                    });
                }
                #[cfg(any(target_os = "linux", windows))]
                Ok(Job::Device(work)) => crate::kindle::device::execute(&mut db, work, &ui),
                #[cfg(any(target_os = "linux", windows))]
                Ok(Job::Kindle(request)) => {
                    use crate::kindle::{Phase, Request};
                    if !matches!(request, Request::Send { .. })
                        && let Some(mut child) = session.take()
                    {
                        let _ = child.wait();
                    }
                    if matches!(request, Request::Close) {
                        continue;
                    }
                    let phase = crate::kindle::run(&db, request, &mut session)
                        .unwrap_or_else(Phase::Failed);
                    if matches!(phase, Phase::Failed(_))
                        && let Some(mut child) = session.take()
                    {
                        let _ = child.wait();
                    }
                    ui.update(move |s, tx| {
                        if let Some(k) = s.kindle.as_mut() {
                            let focus = match &phase {
                                Phase::Ready { .. } => "kindle-name",
                                Phase::Mounted(_) => {
                                    tx.announce(crate::kindle::MOUNTED, rune::LiveRegion::Polite);
                                    "kindle-retry"
                                }
                                Phase::Failed(_) => "kindle-retry",
                                _ => "kindle-close",
                            };
                            k.phase = phase;
                            tx.focus(focus, true);
                            tx.instant();
                        }
                    });
                }
                Ok(Job::InspectDestination(path)) => {
                    let result = Destination::inspect(&path);
                    ui.update(move |s, tx| {
                        if let Some(e) = s.export.as_mut()
                            && e.pending
                        {
                            e.pending = false;
                            match result {
                                Ok(dest) => e.select(dest, tx),
                                Err(err) => {
                                    e.error = err.to_string();
                                    tx.focus("folder", true);
                                    tx.announce(e.error.clone(), rune::LiveRegion::Assertive);
                                }
                            }
                            tx.instant()
                        }
                    });
                }
                #[cfg(target_os = "linux")]
                Ok(Job::Drives) => {
                    let drives = Destination::drives();
                    ui.update(move |s, tx| {
                        if let Some(e) = s.export.as_mut()
                            && e.pending
                        {
                            e.pending = false;
                            match drives {
                                Ok(found) if !found.is_empty() => {
                                    e.drives = found;
                                    tx.focus("drive-0", true);
                                }
                                other => {
                                    e.error = if other.is_ok() {
                                        concat!(
                                            "No mounted USB or removable drives found. ",
                                            "Connect a drive, mount it in Files and try again."
                                        )
                                        .into()
                                    } else {
                                        "Cannot list drives. Use Choose folder instead.".into()
                                    };
                                    tx.focus("folder", true);
                                    tx.announce(e.error.clone(), rune::LiveRegion::Polite);
                                }
                            }
                            tx.instant()
                        }
                    });
                }
                #[cfg(target_os = "linux")]
                Ok(Job::Unmount(dest)) => {
                    let ok = dest.unmount();
                    ui.update(move |s, tx| {
                        if let Some(e) = s.export.as_mut()
                            && e.pending
                        {
                            e.pending = false;
                            e.unmounted = ok;
                            if !ok {
                                e.error = concat!(
                                    "Could not confirm unmount. Close open files ",
                                    "and eject the drive in your file manager."
                                )
                                .into();
                            } else {
                                e.error.clear();
                            }
                            tx.focus("export-done", true);
                            tx.instant();
                        }
                    });
                }
                Ok(Job::Export(id, asset, folder, name, cancel)) => {
                    let mut last = 0;
                    let result = db.export_to(&id, asset.as_deref(), &folder, &name, |percent| {
                        if percent >= last + 5 && percent < 100 {
                            last = percent;
                            ui.update(move |s, _| {
                                if let Some(e) = s.export.as_mut() {
                                    e.percent = percent
                                }
                            });
                        }
                        !cancel.load(std::sync::atomic::Ordering::Relaxed)
                    });
                    ui.update(move |s, tx| {
                        let Some(e) = s.export.as_mut() else { return };
                        e.cancel = None;
                        match result {
                            Ok(receipt) => {
                                e.receipt = Some(receipt);
                                tx.focus("export-done", true);
                                tx.announce("Folder copy verified", rune::LiveRegion::Polite);
                            }
                            Err(error) => {
                                use hanni_desktop::catalog::Error;
                                e.error = match error {
                                    Error::Io(err)
                                        if err.kind() == std::io::ErrorKind::StorageFull =>
                                    {
                                        "The destination is full. Free space and retry.".into()
                                    }
                                    Error::Io(_) => concat!(
                                        "Cannot write or verify the copy. Check permissions ",
                                        "and reconnect the folder, then retry."
                                    )
                                    .into(),
                                    other => other.to_string(),
                                };
                                tx.focus("copy-export", true);
                                tx.announce(e.error.clone(), rune::LiveRegion::Assertive);
                            }
                        }
                        tx.instant()
                    });
                }
                Ok(Job::Analyze(id)) => {
                    let result = db.preview_conversion(&id);
                    ui.update(move |s, tx| {
                        if s.selected.as_ref() != Some(&id)
                            || s.show_check
                            || s.batch.review.is_some()
                            || s.desk.open
                            || s.conversion.is_some()
                            || s.export.as_ref().is_some_and(|e| e.cancel.is_some())
                        {
                            return;
                        }
                        match result {
                            Ok(preview) => {
                                let direct = preview.azw3 || preview.structured_source;
                                s.conversion = Some(crate::Conversion {
                                    id,
                                    preview,
                                    settings: Default::default(),
                                    cancel: None,
                                });
                                s.status.clear();
                                tx.focus(if direct { "create" } else { "language" }, true)
                            }
                            Err(e) => {
                                s.status = e.to_string();
                                if let Some(export) = s.export.as_mut() {
                                    export.error = s.status.clone()
                                }
                                tx.announce(s.status.clone(), rune::LiveRegion::Assertive)
                            }
                        }
                        tx.instant()
                    });
                }
                Ok(Job::Convert(id, options, cancel)) => {
                    let result = db.convert(&id, options, &cancel);
                    let books = db.library_books();
                    ui.update(move |s, tx| {
                        let azw3 = s.conversion.take().is_some_and(|c| c.preview.azw3);
                        if let Ok(books) = books {
                            s.replace_books(books);
                            s.refresh();
                        }
                        s.status = match &result {
                            Ok(_) if azw3 => "AZW3 created. Both formats are available.".into(),
                            Ok(_) => "EPUB created. Both formats are available.".into(),
                            Err(e) => e.to_string(),
                        };
                        if let Some(export) = s.export.as_mut() {
                            if let Some(updated) = s.books.iter().find(|b| b.id == id) {
                                export.book = updated.clone();
                                export.use_generated = updated.generated.is_some();
                            }
                            export.error = if export.use_generated {
                                String::new()
                            } else {
                                s.status.clone()
                            };
                            tx.focus("folder", true)
                        } else {
                            tx.focus(if result.is_ok() { "read" } else { "book-more" }, true);
                        }
                        tx.announce(s.status.clone(), rune::LiveRegion::Polite);
                        tx.instant()
                    })
                }
                Ok(Job::Preview(path)) => {
                    let review = match db.plan_import(&path) {
                        Ok(plan) => Review::Ready(Box::new(plan)),
                        Err(e) => Review::Failed(e.to_string()),
                    };
                    // After the native picker closes, let the review bypass
                    // one macOS display-link wait even if the user stays idle.
                    ui.update_urgent(move |s, tx| {
                        s.batch.review = Some(review);
                        tx.instant();
                        tx.focus("cancel-batch", true);
                    });
                }
                Ok(Job::Commit(mut plan)) => {
                    let cover = plan.take_cover();
                    let result = db
                        .commit_import(*plan)
                        .and_then(|outcome| Ok((outcome, db.library_books()?)));
                    let auto = match &result {
                        Ok((ImportOutcome::Imported(id), _)) => db.auto_enqueue(id),
                        _ => Ok(0),
                    };
                    ui.update_urgent(move |s, tx| match result {
                        Ok((outcome, books)) => {
                            s.replace_books(books);
                            match outcome {
                                ImportOutcome::Imported(id) => {
                                    if let Some(im) = cover {
                                        let pixels = Pixels::from_rgba(
                                            im.width(),
                                            im.height(),
                                            im.into_raw(),
                                        );
                                        s.loaded(id.clone(), None, Some(pixels), false);
                                    }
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
                            match auto {
                                Ok(0) => {}
                                Ok(_) => s.studio_send(crate::studio::Work::Pump),
                                Err(e) => s.status = e.to_string(),
                            }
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
                    let custom = db.library_cover(&id).ok().flatten();
                    let image = custom
                        .as_ref()
                        .and_then(|c| thumbnail::thumbnail(&c.png().ok()?))
                        .or_else(|| path.as_deref().and_then(thumbnail::read))
                        .map(|im| Pixels::from_rgba(im.width(), im.height(), im.into_raw()));
                    ui.update(move |s, tx| {
                        s.loaded(id, year, image, custom.is_some());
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
