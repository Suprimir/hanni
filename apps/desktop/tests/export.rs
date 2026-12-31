use hanni_desktop::catalog::{Catalog, Error, ImportOutcome, conversion::Settings};
use std::{fs, io::Write, path::Path, sync::atomic::AtomicBool};
use tempfile::{TempDir, tempdir};

fn setup() -> (TempDir, Catalog, String) {
    let d = tempdir().unwrap();
    let root = d.path();
    let mut db = Catalog::open(&root.join("library")).unwrap();
    let source = root.join("chapter.txt");
    fs::write(&source, "Chapter 1\n\nA long way home.\n".repeat(5000)).unwrap();
    let plan = db.plan_import(&source).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        unreachable!()
    };
    (d, db, id)
}

fn parts(dir: &Path) -> Vec<std::path::PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|v| v == "part"))
        .collect()
}

#[test]
fn export_both_formats_without_changing_the_edition() {
    let (d, mut db, id) = setup();
    let generated = db
        .convert(&id, Settings::default(), &AtomicBool::new(false))
        .unwrap();
    for asset in [None, Some(generated.as_str())] {
        let managed = db.verified_file(&id, asset).unwrap();
        let receipt = db
            .export_file(&id, asset, d.path(), "L'été", |_| true)
            .unwrap();
        assert_eq!(receipt.path.extension(), managed.extension());
        assert_eq!(fs::read(&receipt.path).unwrap(), fs::read(managed).unwrap());
        assert_eq!(receipt.size, receipt.path.metadata().unwrap().len());
        assert_eq!(receipt.sha256.len(), 64);
        println!("{} bytes SHA-256 {}", receipt.size, receipt.sha256);
    }
    assert_eq!(db.library_books().unwrap().len(), 1);
    assert_eq!(
        fs::read(db.original_path(&id).unwrap()).unwrap(),
        fs::read(db.verified_path(&id).unwrap()).unwrap()
    );
    assert!(parts(d.path()).is_empty());
}

#[test]
fn invalid_and_equivalent_names_and_late_collisions_never_overwrite() {
    let (d, db, id) = setup();
    for stem in [
        "",
        "../escape",
        "invalid\\name",
        "CON",
        "file.",
        "book.txt",
        ".hidden",
        "a:b",
        "a/b",
    ] {
        assert!(matches!(
            db.export_file(&id, None, d.path(), stem, |_| true),
            Err(Error::ExportName)
        ));
    }
    assert!(matches!(
        db.export_file(&id, None, &d.path().join("library"), "Copy", |_| true),
        Err(Error::ExportFolder)
    ));
    fs::write(d.path().join("CAFÉ.TXT"), "existing").unwrap();
    assert!(matches!(
        db.export_file(&id, None, d.path(), "café", |_| true),
        Err(Error::Occupied)
    ));
    let target = d.path().join("Race.txt");
    let result = db.export_file(&id, None, d.path(), "Race", |percent| {
        if percent == 100 {
            fs::write(&target, "other writer").unwrap()
        }
        true
    });
    assert!(matches!(result, Err(Error::Occupied)));
    assert_eq!(fs::read_to_string(target).unwrap(), "other writer");
    assert!(parts(d.path()).is_empty());
}

#[test]
fn cancellation_and_corrupt_staging_do_not_publish() {
    let (d, db, id) = setup();
    for stop in [0, 10, 60, 100] {
        let result = db.export_file(&id, None, d.path(), "Copy", |p| p < stop);
        assert!(matches!(result, Err(Error::ExportCancelled)));
        assert!(!d.path().join("Copy.txt").exists());
        assert!(parts(d.path()).is_empty());
    }
    let result = db.export_file(&id, None, d.path(), "Copy", |p| {
        if p == 50 {
            fs::OpenOptions::new()
                .write(true)
                .open(&parts(d.path())[0])
                .unwrap()
                .write_all(b"X")
                .unwrap()
        }
        true
    });
    assert!(matches!(result, Err(Error::Damaged)));
    assert!(!d.path().join("Copy.txt").exists());
    assert!(parts(d.path()).is_empty());
    db.export_file(&id, None, d.path(), "Copy", |_| true)
        .unwrap();
}

#[test]
fn reconnect_after_interrupted_write_cleans_only_owned_stage() {
    let (d, db, id) = setup();
    let folder = d.path().join("dest");
    let detached = d.path().join("detached");
    fs::create_dir(&folder).unwrap();
    let result = db.export_file(&id, None, &folder, "Copy", |p| {
        // Windows prevents renaming the parent of an open file. Simulate
        // detachment just after the read-back handle closes, before publication.
        if p >= if cfg!(windows) { 100 } else { 1 } {
            fs::rename(&folder, &detached).unwrap();
            return false;
        }
        true
    });
    assert!(result.is_err());
    drop(db);
    assert_eq!(parts(&detached).len(), 1);
    fs::rename(detached, &folder).unwrap();
    let other = folder.join(".hanni-unrelated.part");
    fs::write(&other, "untouched").unwrap();
    let db = Catalog::open(&d.path().join("library")).unwrap();
    db.export_file(&id, None, &folder, "Copy", |_| true)
        .unwrap();
    assert_eq!(parts(&folder), vec![other.clone()]);
    assert_eq!(fs::read_to_string(other).unwrap(), "untouched");
}

#[cfg(unix)]
#[test]
fn denied_folder_can_be_retried() {
    use std::os::unix::fs::PermissionsExt;
    let (d, db, id) = setup();
    let folder = d.path().join("locked");
    fs::create_dir(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::File::create_new(folder.join("probe")).is_err() {
        assert!(matches!(
            db.export_file(&id, None, &folder, "Copy", |_| true),
            Err(Error::Io(_))
        ));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0)
    }
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    db.export_file(&id, None, &folder, "Copy", |_| true)
        .unwrap();
}

#[test]
fn protected_epub_is_not_published_or_modified() {
    let (d, mut db, id) = setup();
    let generated = db
        .convert(&id, Settings::default(), &AtomicBool::new(false))
        .unwrap();
    let source = d.path().join("protected.epub");
    fs::copy(db.verified_file(&id, Some(&generated)).unwrap(), &source).unwrap();
    let mut zip = zip::ZipWriter::new_append(
        fs::OpenOptions::new()
            .write(true)
            .read(true)
            .open(&source)
            .unwrap(),
    )
    .unwrap();
    zip.start_file(
        "META-INF/rights.xml",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(b"<rights/>").unwrap();
    zip.finish().unwrap();
    let before = fs::read(&source).unwrap();
    let ImportOutcome::Imported(book) = db.import_epub(&source).unwrap() else {
        unreachable!()
    };
    assert!(matches!(
        db.export_file(&book, None, d.path(), "Copy", |_| true),
        Err(Error::UnsupportedExport)
    ));
    assert!(!d.path().join("Copy.epub").exists());
    assert_eq!(fs::read(source).unwrap(), before);
    assert_eq!(fs::read(db.verified_path(&book).unwrap()).unwrap(), before);
}

#[test]
fn replacing_a_stage_does_not_publish_or_delete_the_replacement() {
    let (d, db, id) = setup();
    let result = db.export_file(&id, None, d.path(), "Copy", |p| {
        if p == 100 {
            let file = parts(d.path()).pop().unwrap();
            fs::rename(&file, d.path().join("moved")).unwrap();
            fs::write(file, "unrelated").unwrap();
        }
        true
    });
    assert!(result.is_err());
    assert!(!d.path().join("Copy.txt").exists());
    let replacement = parts(d.path()).pop().unwrap();
    drop(db);
    let db = Catalog::open(&d.path().join("library")).unwrap();
    db.export_file(&id, None, d.path(), "Copy", |_| true)
        .unwrap();
    assert_eq!(parts(d.path()), vec![replacement.clone()]);
    assert_eq!(fs::read_to_string(replacement).unwrap(), "unrelated");
}

#[test]
#[ignore = "requires HANNI_TEST_VOLUME pointing to a writable test volume"]
fn export_on_mounted_volume() {
    let (_library, db, id) = setup();
    let dir = tempfile::tempdir_in(std::env::var_os("HANNI_TEST_VOLUME").unwrap()).unwrap();
    let folder = dir.path();
    let other = folder.join(".foreign.part");
    fs::write(&other, "untouched").unwrap();
    for limit in [1, 60, 100] {
        let result = db.export_file(&id, None, folder, "Copy", |p| p < limit);
        assert!(matches!(result, Err(Error::ExportCancelled)));
        assert!(!folder.join("Copy.txt").exists());
        assert_eq!(parts(folder), vec![other.clone()]);
    }
    let receipt = db.export_file(&id, None, folder, "Copy", |_| true).unwrap();
    assert!(matches!(
        db.export_file(&id, None, folder, "Copy", |_| true),
        Err(Error::Occupied)
    ));
    assert_eq!(
        fs::read(receipt.path).unwrap(),
        fs::read(db.verified_path(&id).unwrap()).unwrap()
    );
    assert_eq!(parts(folder), vec![other.clone()]);
    assert_eq!(fs::read_to_string(other).unwrap(), "untouched");
}

#[test]
fn reviewed_folder_cannot_be_replaced_before_or_during_export() {
    use hanni_desktop::catalog::Destination;
    let (d, db, id) = setup();
    for phase in [0, 1, 2] {
        let folder = d.path().join(format!("drive-{phase}"));
        let detached = d.path().join(format!("disconnected-{phase}"));
        fs::create_dir(&folder).unwrap();
        let reviewed = Destination::inspect(&folder).unwrap();
        let replace = || {
            fs::rename(&folder, &detached).unwrap();
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("marker"), "not the selected drive").unwrap();
        };
        if phase == 0 {
            replace()
        }
        let result = db.export_to(&id, None, &reviewed, "Test", |progress| {
            if (phase == 1 && progress == 0) || (phase == 2 && progress == 100) {
                replace()
            }
            true
        });
        assert!(matches!(result, Err(Error::DestinationChanged)));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        assert!(!detached.join("Test.txt").exists());
        fs::rename(&folder, d.path().join(format!("other-{phase}"))).unwrap();
        fs::rename(&detached, &folder).unwrap();
        db.export_file(&id, None, &folder, "Test", |_| true)
            .unwrap();
        assert!(parts(&folder).is_empty());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn plain_folder_with_a_kobo_marker_is_not_a_device() {
    use hanni_desktop::catalog::Destination;
    let d = tempdir().unwrap();
    fs::create_dir(d.path().join(".kobo")).unwrap();
    let dest = Destination::inspect(d.path()).unwrap();
    assert!(!dest.kobo && !dest.removable);
    assert!(!dest.unmount());
}
