use hanni_desktop::catalog::{Catalog, ImportOutcome, LibraryBook};
use rusqlite::Connection;
use serde_json::Value;
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};
use tempfile::tempdir;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const V1_SQL: &str = include_str!("../src/catalog/001.sql");
const BOOK: &str = "11111111-1111-4111-8111-111111111111";
const ASSET: &str = "22222222-2222-4222-8222-222222222222";
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn epub(title: &str, author: &str) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("mimetype", stored).unwrap();
    zip.write_all(b"application/epub+zip").unwrap();
    let deflated = stored.compression_method(CompressionMethod::Deflated);
    zip.start_file("META-INF/container.xml", deflated).unwrap();
    zip.write_all(
        br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
        <rootfiles><rootfile full-path="Books/content.opf"/></rootfiles></container>"#,
    )
    .unwrap();
    zip.start_file("Books/content.opf", deflated).unwrap();
    write!(
        zip,
        r#"<package xmlns="http://www.idpf.org/2007/opf">
        <metadata xmlns:d="http://purl.org/dc/elements/1.1/">
        <d:title>{title}</d:title><d:creator>{author}</d:creator></metadata></package>"#
    )
    .unwrap();
    zip.finish().unwrap().into_inner()
}

fn import(catalog: &mut Catalog, dir: &Path, name: &str, title: &str, author: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, epub(title, author)).unwrap();
    match catalog.import_epub(&path).unwrap() {
        ImportOutcome::Imported(id) => id,
        ImportOutcome::Duplicate(id) => panic!("unexpected duplicate of {id}"),
    }
}

fn sidecar(asset: &Path) -> Value {
    serde_json::from_slice(&fs::read(asset.parent().unwrap().join("metadata.json")).unwrap())
        .unwrap()
}

fn find<'a>(all: &'a [LibraryBook], id: &str) -> &'a LibraryBook {
    all.iter().find(|b| b.id == id).unwrap()
}

#[test]
fn version_one_catalog_migrates_and_keeps_its_books() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Library");
    let folder = root.join("books").join("old-book");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("old.epub"), b"legacy bytes").unwrap();
    {
        let db = Connection::open(root.join("library.db")).unwrap();
        db.execute_batch(V1_SQL).unwrap();
        db.execute("INSERT INTO catalog_meta VALUES('key_algorithm','1')", [])
            .unwrap();
        db.pragma_update(None, "application_id", 0x4841_4E49)
            .unwrap();
        db.pragma_update(None, "user_version", 1).unwrap();
        db.execute(
            "INSERT INTO book(id,title,sort_title,folder,folder_key) VALUES(?1,'Old Book','old book','old-book','old-book')",
            [BOOK],
        )
        .unwrap();
        db.execute(
            "INSERT INTO asset(id,book_id,filename,filename_key,format,size_bytes,sha256,added_at)
             VALUES(?1,?2,'old.epub','old.epub','epub',12,?3,1234)",
            [ASSET, BOOK, SHA],
        )
        .unwrap();
    }

    let mut catalog = Catalog::open(&root).unwrap();
    assert_eq!(catalog.search("old").unwrap().len(), 1);
    let books = catalog.library_books().unwrap();
    assert_eq!(books.len(), 1);
    let b = &books[0];
    assert_eq!(
        (
            b.title.as_str(),
            b.author.as_str(),
            b.favorite,
            b.added_at,
            b.format.as_str()
        ),
        ("Old Book", "", false, 1234, "epub")
    );
    assert_eq!(
        catalog.asset_path(BOOK).unwrap(),
        root.canonicalize().unwrap().join("books/old-book/old.epub")
    );
    catalog.set_favorite(BOOK, true).unwrap();
    drop(catalog);

    let db = Connection::open(root.join("library.db")).unwrap();
    let version: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 10);
    drop(db);
    let catalog = Catalog::open(&root).unwrap(); // already v2: reopening is a no-op
    assert!(catalog.library_books().unwrap()[0].favorite);
}

#[test]
fn favorite_persists_and_updates_the_sidecar() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Library");
    let mut catalog = Catalog::open(&root).unwrap();
    let zed = import(&mut catalog, dir.path(), "z.epub", "Zed", "Ana");
    let alpha = import(&mut catalog, dir.path(), "a.epub", "alpha", "Bo");
    catalog.add_contributor(&alpha, "Cy", "author").unwrap();
    catalog.add_contributor(&alpha, "Di", "editor").unwrap();

    let books = catalog.library_books().unwrap();
    assert_eq!(
        books.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(),
        ["alpha", "Zed"]
    );
    assert_eq!(find(&books, &alpha).author, "Bo, Cy");
    assert_eq!(find(&books, &zed).format, "epub");
    assert!(books.iter().all(|b| !b.favorite && b.added_at > 0));

    let path = catalog.asset_path(&zed).unwrap();
    assert_eq!(sidecar(&path)["favorite"], false);
    catalog.set_favorite(&zed, true).unwrap();
    assert_eq!(sidecar(&path)["favorite"], true);
    assert!(catalog.set_favorite("missing", true).is_err());
    drop(catalog);

    let mut catalog = Catalog::open(&root).unwrap();
    let books = catalog.library_books().unwrap();
    assert!(find(&books, &zed).favorite && !find(&books, &alpha).favorite);
    catalog.set_favorite(&zed, false).unwrap();
    assert!(!find(&catalog.library_books().unwrap(), &zed).favorite);
    assert_eq!(sidecar(&path)["favorite"], false);
}

#[test]
fn asset_path_returns_the_real_managed_file() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Library");
    let mut catalog = Catalog::open(&root).unwrap();
    let id = import(&mut catalog, dir.path(), "book.epub", "Real", "Ana");
    let path = catalog.asset_path(&id).unwrap();
    assert!(path.starts_with(root.canonicalize().unwrap().join("books")));
    assert_eq!(path.extension().unwrap(), "epub");
    assert_eq!(fs::read(&path).unwrap(), epub("Real", "Ana"));
    assert!(catalog.asset_path("missing").is_err());
}

#[cfg(unix)]
#[test]
fn asset_path_refuses_unsafe_files() {
    use std::os::unix::fs::symlink;
    let dir = tempdir().unwrap();
    let root = dir.path().join("Library");
    let mut catalog = Catalog::open(&root).unwrap();
    let id = import(&mut catalog, dir.path(), "book.epub", "Real", "Ana");
    let path = catalog.asset_path(&id).unwrap();
    let outside = dir.path().join("outside.epub");
    fs::write(&outside, b"secret").unwrap();

    // Symlinked file.
    let saved = dir.path().join("saved.epub");
    fs::rename(&path, &saved).unwrap();
    symlink(&outside, &path).unwrap();
    assert!(catalog.asset_path(&id).is_err());
    fs::remove_file(&path).unwrap();

    // Not a regular file.
    fs::create_dir(&path).unwrap();
    assert!(catalog.asset_path(&id).is_err());
    fs::remove_dir(&path).unwrap();

    // Symlinked parent folder.
    let folder = path.parent().unwrap().to_path_buf();
    let real = dir.path().join("real-folder");
    fs::rename(&folder, &real).unwrap();
    symlink(&real, &folder).unwrap();
    assert!(catalog.asset_path(&id).is_err());
    fs::remove_file(&folder).unwrap();
    fs::rename(&real, &folder).unwrap();
    fs::rename(&saved, &path).unwrap();
    assert!(catalog.asset_path(&id).is_ok());

    // Extension that disagrees with the stored format.
    let db = Connection::open(root.join("library.db")).unwrap();
    db.execute("UPDATE asset SET format='pdf' WHERE book_id=?1", [&id])
        .unwrap();
    assert!(catalog.asset_path(&id).is_err());
    db.execute("UPDATE asset SET format='epub' WHERE book_id=?1", [&id])
        .unwrap();
    assert!(catalog.asset_path(&id).is_ok());

    // Unsafe stored path components (dropping the CHECK-protected value via a rebuilt row).
    db.execute_batch("PRAGMA foreign_keys=OFF; PRAGMA ignore_check_constraints=ON;")
        .unwrap();
    db.execute("UPDATE asset SET filename='..' WHERE book_id=?1", [&id])
        .unwrap();
    assert!(catalog.asset_path(&id).is_err());
}

#[test]
fn review_is_read_only_and_commit_uses_the_displayed_path() {
    let d = tempdir().unwrap();
    let root = d.path().join("Library");
    let mut db = Catalog::open(&root).unwrap();
    let src = d.path().join("source.epub");
    let bytes = epub("The River", "Jane");
    fs::write(&src, &bytes).unwrap();
    let plan = db.plan_epub(&src).unwrap();
    assert_eq!(plan.metadata().title, "The River");
    assert_eq!(plan.size_bytes(), bytes.len() as u64);
    let destination = plan.destination().unwrap();
    let second = db.plan_epub(&src).unwrap();
    assert_eq!(fs::read_dir(root.join("books")).unwrap().count(), 0);
    assert!(db.library_books().unwrap().is_empty());
    let ImportOutcome::Imported(id) = db.commit_epub(plan).unwrap() else {
        panic!()
    };
    assert_eq!(db.asset_path(&id).unwrap(), destination);
    assert_eq!(fs::read(&src).unwrap(), bytes);
    assert_eq!(fs::read(destination).unwrap(), bytes);
    assert_eq!(
        db.commit_epub(second).unwrap(),
        ImportOutcome::Duplicate(id.clone())
    );
    let duplicate = db.plan_epub(&src).unwrap();
    assert_eq!(duplicate.duplicate_id(), Some(id.as_str()));
    assert!(duplicate.destination().is_none());
}

#[test]
fn changed_bytes_or_new_destination_require_another_review() {
    let d = tempdir().unwrap();
    let root = d.path().join("Library");
    let mut db = Catalog::open(&root).unwrap();
    let src = d.path().join("source.epub");
    let mut bytes = epub("A", "B");
    fs::write(&src, &bytes).unwrap();
    let plan = db.plan_epub(&src).unwrap();
    bytes[50] ^= 1;
    fs::write(&src, &bytes).unwrap();
    assert!(db.commit_epub(plan).is_err());
    assert_eq!(fs::read_dir(root.join("books")).unwrap().count(), 0);
    fs::write(&src, epub("B", "C")).unwrap();
    let plan = db.plan_epub(&src).unwrap();
    let destination = plan.destination().unwrap();
    fs::create_dir(destination.parent().unwrap()).unwrap();
    fs::write(&destination, b"existing").unwrap();
    assert!(db.commit_epub(plan).is_err());
    assert_eq!(fs::read(destination).unwrap(), b"existing");
    assert!(db.library_books().unwrap().is_empty());
}

#[test]
fn original_is_optional_and_verified_repairs_preserve_changed_bytes() {
    let d = tempdir().unwrap();
    let root = d.path().join("Library");
    let mut db = Catalog::open(&root).unwrap();
    let id = import(&mut db, d.path(), "first.epub", "One", "A");
    let other = import(&mut db, d.path(), "second.epub", "Two", "B");
    let original = db.original_path(&id).unwrap();
    let copy = db.verified_path(&id).unwrap();
    let other_copy = db.verified_path(&other).unwrap();
    let moved = d.path().join("moved.epub");
    fs::rename(original, &moved).unwrap();
    drop(db);
    let mut db = Catalog::open(&root).unwrap();
    assert!(db.original_path(&id).is_err());
    assert_eq!(db.verified_path(&id).unwrap(), copy);
    fs::write(&copy, b"changed").unwrap();
    assert!(db.verified_path(&id).is_err());
    assert!(db.repair(&id, &other_copy).is_err());
    assert_eq!(fs::read(&copy).unwrap(), b"changed");
    let backup = db.repair(&id, &moved).unwrap().unwrap();
    assert_eq!(fs::read(backup).unwrap(), b"changed");
    assert_eq!(db.verified_path(&id).unwrap(), copy);
    fs::remove_dir_all(copy.parent().unwrap()).unwrap();
    assert!(db.verified_path(&id).is_err());
    db.repair(&id, &moved).unwrap();
    assert_eq!(
        fs::read(db.verified_path(&id).unwrap()).unwrap(),
        fs::read(moved).unwrap()
    );
    assert_eq!(sidecar(&copy)["book_id"], id);
    assert_eq!(db.library_books().unwrap().len(), 2);
}

#[test]
fn conflicts_are_isolated_and_retryable() {
    let d = tempdir().unwrap();
    let root = d.path().join("Library");
    let mut db = Catalog::open(&root).unwrap();
    let id = import(&mut db, d.path(), "first.epub", "One", "A");
    let other = import(&mut db, d.path(), "second.epub", "Two", "B");
    let json = db.asset_path(&id).unwrap().with_file_name("metadata.json");
    fs::write(&json, b"foreign").unwrap();
    assert!(db.rename(&id, "Revised").is_err());
    drop(db);
    let mut db = Catalog::open(&root).unwrap();
    assert_eq!(db.recovery_issues.len(), 1);
    assert!(db.verified_path(&other).is_ok());
    assert_eq!(fs::read(&json).unwrap(), b"foreign");
    fs::rename(&json, json.with_extension("old")).unwrap();
    db.resume().unwrap();
    assert!(db.recovery_issues.is_empty());
    assert_eq!(sidecar(&db.asset_path(&id).unwrap())["title"], "Revised");
}

#[cfg(unix)]
#[test]
fn repair_never_follows_a_replaced_book_folder() {
    let d = tempdir().unwrap();
    let mut db = Catalog::open(&d.path().join("Library")).unwrap();
    let id = import(&mut db, d.path(), "source.epub", "Test", "A");
    let src = db.original_path(&id).unwrap();
    let path = db.asset_path(&id).unwrap();
    let dir = path.parent().unwrap();
    fs::remove_dir_all(dir).unwrap();
    std::os::unix::fs::symlink(d.path(), dir).unwrap();
    assert!(db.repair(&id, &src).is_err());
    assert!(!d.path().join(path.file_name().unwrap()).exists());
}

#[test]
fn editing_one_edition_preserves_other_credits_and_shared_identities() {
    let d = tempdir().unwrap();
    let mut db = Catalog::open(&d.path().join("Library")).unwrap();
    let first = import(&mut db, d.path(), "1.epub", "First", "A, B");
    let second = import(&mut db, d.path(), "2.epub", "Second", "C");
    let person = sidecar(&db.asset_path(&first).unwrap())["contributors"][0]["contributor_id"]
        .as_str()
        .unwrap()
        .to_owned();
    db.credit_existing(&second, &person, "author").unwrap();
    db.add_contributor(&first, "D", "author").unwrap();
    db.edit_details(&first, "New title", "New name").unwrap();
    let books = db.library_books().unwrap();
    assert_eq!(find(&books, &first).author, "New name, D");
    assert_eq!(find(&books, &second).author, "C, A, B");
    assert_eq!(find(&books, &second).primary_author, "C");
    assert!(db.edit_details(&first, " ", "Other").is_err());
    assert_eq!(
        find(&db.library_books().unwrap(), &first).title,
        "New title"
    );
    db.edit_details(&first, "New title", "").unwrap();
    assert_eq!(find(&db.library_books().unwrap(), &first).author, "D");
}

#[test]
fn version_two_keeps_favorites_without_inventing_original_paths() {
    let d = tempdir().unwrap();
    let root = d.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let id = import(&mut db, d.path(), "legacy.epub", "Legacy", "A");
    db.set_favorite(&id, true).unwrap();
    let file = db.verified_path(&id).unwrap();
    drop(db);

    let conn = Connection::open(root.join("library.db")).unwrap();
    conn.execute_batch(
        "DROP INDEX book_isbn;
        ALTER TABLE book DROP COLUMN details;
        DROP TABLE saved_search;
        DROP TABLE edition_review;
        DROP TABLE edit_history;
        ALTER TABLE asset DROP COLUMN conversion;
        ALTER TABLE asset DROP COLUMN source_path;
        ALTER TABLE import_job DROP COLUMN source_path;
        PRAGMA user_version=2;",
    )
    .unwrap();
    drop(conn);
    let db = Catalog::open(&root).unwrap();
    assert!(find(&db.library_books().unwrap(), &id).favorite);
    assert_eq!(db.verified_path(&id).unwrap(), file);
    assert!(db.original_path(&id).is_err());
}
