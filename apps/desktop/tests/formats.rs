use hanni_desktop::catalog::{Catalog, Error, ImportOutcome, conversion::Settings};
use std::{fs, path::Path, sync::atomic::AtomicBool};
use tempfile::tempdir;

fn import(db: &mut Catalog, src: &Path) -> String {
    let plan = db.plan_import(src).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!("unexpected duplicate")
    };
    id
}

fn convert(db: &mut Catalog, id: &str) -> String {
    db.convert(id, Settings::default(), &AtomicBool::new(false))
        .unwrap()
}

#[test]
fn derivative_removal_keeps_original_and_frees_the_name() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let src = dir.path().join("Viaje.txt");
    fs::write(&src, "Chapter 1 A\n\nHello there.").unwrap();
    let id = import(&mut db, &src);
    let other = {
        let s = dir.path().join("Otro.txt");
        fs::write(&s, "Other book text").unwrap();
        import(&mut db, &s)
    };
    let original = db.verified_path(&id).unwrap();
    let asset = convert(&mut db, &id);
    // Legacy duplicate conversion of the same extension still conflicts.
    assert!(matches!(
        db.convert(&id, Settings::default(), &AtomicBool::new(false)),
        Err(Error::Conflict)
    ));
    let list = db.formats(&id).unwrap();
    assert_eq!(list.len(), 2);
    assert!(list[0].original && list[0].format == "txt" && list[0].info.is_none());
    assert!(!list[1].original && list[1].id == asset && list[1].info.is_some());
    assert_eq!(
        list[1].size,
        fs::metadata(db.verified_file(&id, Some(&asset)).unwrap())
            .unwrap()
            .len()
    );
    let book = db
        .library_books()
        .unwrap()
        .into_iter()
        .find(|b| b.id == id)
        .unwrap();
    assert_eq!(book.generated.as_deref(), Some(asset.as_str()));

    // The original, unknown assets and other books' assets are refused.
    assert!(matches!(
        db.remove_format(&id, &list[0].id),
        Err(Error::Invalid)
    ));
    assert!(matches!(db.remove_format(&id, "nope"), Err(Error::Invalid)));
    assert!(matches!(
        db.remove_format(&other, &asset),
        Err(Error::Invalid)
    ));
    assert!(db.verified_file(&id, Some(&asset)).is_ok());

    let derived = db.verified_file(&id, Some(&asset)).unwrap();
    db.remove_format(&id, &asset).unwrap();
    assert!(!derived.exists());
    assert_eq!(
        fs::read_dir(original.parent().unwrap())
            .unwrap()
            .filter(|e| e
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".removed-"))
            .count(),
        0
    );
    assert_eq!(db.formats(&id).unwrap().len(), 1);
    assert!(db.verified_path(&id).is_ok());
    let sidecar: serde_json::Value = serde_json::from_slice(
        &fs::read(original.parent().unwrap().join("metadata.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(sidecar["files"].as_array().unwrap().len(), 1);
    assert!(
        db.library_books()
            .unwrap()
            .iter()
            .find(|b| b.id == id)
            .unwrap()
            .generated
            .is_none()
    );
    // The freed name can be converted again.
    let again = convert(&mut db, &id);
    assert_ne!(again, asset);
    assert!(db.verified_file(&id, Some(&again)).is_ok());
}

#[test]
fn failed_database_removal_restores_the_file() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let src = dir.path().join("Libro.txt");
    fs::write(&src, "Chapter 1 A\n\nHello there.").unwrap();
    let id = import(&mut db, &src);
    let asset = convert(&mut db, &id);
    let blocker = rusqlite::Connection::open(root.join("library.db")).unwrap();
    blocker
        .execute_batch("CREATE TRIGGER no_delete BEFORE DELETE ON asset BEGIN SELECT RAISE(ABORT,'blocked'); END;")
        .unwrap();
    assert!(db.remove_format(&id, &asset).is_err());
    assert!(db.verified_file(&id, Some(&asset)).is_ok());
    assert_eq!(db.formats(&id).unwrap().len(), 2);
    blocker.execute_batch("DROP TRIGGER no_delete").unwrap();
    db.remove_format(&id, &asset).unwrap();
    assert_eq!(db.formats(&id).unwrap().len(), 1);
}

#[test]
fn kindle_uses_azw3_and_every_format_exports_verified() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let src = dir.path().join("Viaje.txt");
    fs::write(&src, "Chapter 1 A\n\nHello there.").unwrap();
    let txt = import(&mut db, &src);
    assert!(db.kindle_asset(&txt).unwrap().is_none());
    let epub_asset = convert(&mut db, &txt);
    // Import the generated EPUB as its own book and derive AZW3 from it.
    let copy = dir.path().join("Copia.epub");
    fs::copy(db.verified_file(&txt, Some(&epub_asset)).unwrap(), &copy).unwrap();
    db.remove_format(&txt, &epub_asset).unwrap();
    let epub = import(&mut db, &copy);
    let epub_asset = convert(&mut db, &txt);
    let azw3 = convert(&mut db, &epub);
    let found = db.kindle_asset(&epub).unwrap().unwrap();
    assert_eq!(found.id, azw3);
    assert!(!found.original);
    let book = db
        .library_books()
        .unwrap()
        .into_iter()
        .find(|b| b.id == epub)
        .unwrap();
    assert_eq!(book.generated.as_deref(), Some(azw3.as_str()));
    assert_eq!(book.format, "epub");
    assert_eq!(book.kindle_format(), Some("azw3"));
    let out = dir.path().join("out");
    fs::create_dir(&out).unwrap();
    for (n, (book, asset)) in [
        (&epub, None),
        (&epub, Some(azw3.as_str())),
        (&txt, None),
        (&txt, Some(epub_asset.as_str())),
    ]
    .into_iter()
    .enumerate()
    {
        let receipt = db
            .export_file(book, asset, &out, &format!("copy{n}"), |_| true)
            .unwrap();
        let (size, hash) = db.expected(book, asset).unwrap();
        assert_eq!((receipt.size, &receipt.sha256), (size, &hash));
        assert_eq!(fs::metadata(&receipt.path).unwrap().len(), size);
    }
    let exts: Vec<_> = fs::read_dir(&out)
        .unwrap()
        .map(|e| {
            e.unwrap()
                .path()
                .extension()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(exts.iter().filter(|e| *e == "azw3").count(), 1);
    // Removing the AZW3 leaves the EPUB original untouched.
    db.remove_format(&epub, &azw3).unwrap();
    assert!(db.kindle_asset(&epub).unwrap().is_none());
    assert!(db.verified_path(&epub).is_ok());
}
