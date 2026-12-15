use hanni_desktop::catalog::{Catalog, ImportOutcome};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
};
use tempfile::tempdir;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

// Synthetic EPUB; "note" makes otherwise identical metadata produce different bytes.
fn epub(title: &str, author: &str, note: &str) -> Vec<u8> {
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
        <d:title>{title}</d:title><d:creator>{author}</d:creator>
        <d:description>{note}</d:description></metadata></package>"#
    )
    .unwrap();
    zip.finish().unwrap().into_inner()
}

fn source(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn id(outcome: ImportOutcome) -> String {
    match outcome {
        ImportOutcome::Imported(id) => id,
        ImportOutcome::Duplicate(id) => panic!("unexpected duplicate of {id}"),
    }
}

// Every metadata.json under <root>/books/<folder>/.
fn records(root: &Path) -> Vec<(PathBuf, Value)> {
    let Ok(entries) = fs::read_dir(root.join("books")) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("metadata.json").is_file())
        .map(|p| {
            let json = serde_json::from_slice(&fs::read(p.join("metadata.json")).unwrap()).unwrap();
            (p, json)
        })
        .collect();
    found.sort_by_key(|(p, _)| p.clone());
    found
}

fn record_for<'a>(all: &'a [(PathBuf, Value)], id: &str) -> &'a (PathBuf, Value) {
    all.iter()
        .find(|(_, j)| j["book_id"] == id)
        .expect("metadata.json for book")
}

#[test]
fn open_creates_a_sqlite_library() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Library");
    let catalog = Catalog::open(&root).unwrap();
    drop(catalog);
    assert!(root.join("library.db").is_file());
    let db = rusqlite::Connection::open(root.join("library.db")).unwrap();
    let check: String = db
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

#[test]
fn import_records_hashes_and_survives_restart_and_move() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Library");
    let bytes = epub("Sea &amp; Sky", "Lucía", "first");
    let src = source(dir.path(), "download.epub", &bytes);

    let mut catalog = Catalog::open(&root).unwrap();
    let book_id = id(catalog.import_epub(&src).unwrap());
    catalog.rename(&book_id, "Mar y Cielo").unwrap();
    drop(catalog);
    fs::remove_file(&src).unwrap();

    // Restore: relocate the closed library and open it from the new place.
    let moved = dir.path().join("Restored").join("Mi Biblioteca");
    fs::create_dir_all(moved.parent().unwrap()).unwrap();
    fs::rename(&root, &moved).unwrap();
    let catalog = Catalog::open(&moved).unwrap();

    let all = catalog.search("").unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(
        (all[0].id.as_str(), all[0].title.as_str()),
        (book_id.as_str(), "Mar y Cielo")
    );

    let recs = records(&moved);
    assert_eq!(recs.len(), 1);
    let (folder, json) = record_for(&recs, &book_id);
    assert_eq!(json["title"], "Mar y Cielo");
    let contributors = json["contributors"].as_array().unwrap();
    assert_eq!(contributors.len(), 1);
    assert_eq!(contributors[0]["display_name"], "Lucía");
    assert!(
        !contributors[0]["contributor_id"]
            .as_str()
            .unwrap()
            .is_empty()
    );
    assert!(contributors[0].get("role").is_some() && contributors[0].get("position").is_some());

    let files = json["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    let f = &files[0];
    assert!(!f["asset_id"].as_str().unwrap().is_empty());
    assert_eq!(f["sha256"], hex(&bytes));
    assert_eq!(f["size_bytes"].as_u64().unwrap(), bytes.len() as u64);
    let stored = fs::read(folder.join(f["filename"].as_str().unwrap())).unwrap();
    assert_eq!(stored, bytes);
}

#[test]
fn duplicate_content_creates_no_new_records() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Library");
    let bytes = epub("Same", "Ana", "x");
    let a = source(dir.path(), "a.epub", &bytes);
    let b = source(dir.path(), "copy-of-a.epub", &bytes);

    let mut catalog = Catalog::open(&root).unwrap();
    let first = id(catalog.import_epub(&a).unwrap());
    let before = records(&root);
    match catalog.import_epub(&b).unwrap() {
        ImportOutcome::Duplicate(existing) => assert_eq!(existing, first),
        other => panic!("expected duplicate, got id {}", id(other)),
    }
    drop(catalog);

    let mut reopened = Catalog::open(&root).unwrap();
    assert!(matches!(reopened.import_epub(&b).unwrap(), ImportOutcome::Duplicate(d) if d == first));
    assert_eq!(reopened.search("").unwrap().len(), 1);
    assert_eq!(records(&root), before);
}

#[test]
fn same_title_different_files_stay_separate() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Library");
    let a = source(dir.path(), "a.epub", &epub("Untitled", "Ana", "one"));
    let b = source(dir.path(), "b.epub", &epub("Untitled", "Ana", "two"));

    let mut catalog = Catalog::open(&root).unwrap();
    let ia = id(catalog.import_epub(&a).unwrap());
    let ib = id(catalog.import_epub(&b).unwrap());
    assert_ne!(ia, ib);
    assert_eq!(catalog.search("untitled").unwrap().len(), 2);

    let recs = records(&root);
    assert_eq!(recs.len(), 2);
    assert_ne!(record_for(&recs, &ia).0, record_for(&recs, &ib).0);
    assert_ne!(
        record_for(&recs, &ia).1["files"][0]["sha256"],
        record_for(&recs, &ib).1["files"][0]["sha256"]
    );
}

#[test]
fn contributor_namesakes_are_not_merged() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Library");
    let a = source(dir.path(), "a.epub", &epub("Uno", "Ana García", "a"));
    let b = source(dir.path(), "b.epub", &epub("Dos", "Ana García", "b"));

    let mut catalog = Catalog::open(&root).unwrap();
    let ia = id(catalog.import_epub(&a).unwrap());
    let ib = id(catalog.import_epub(&b).unwrap());
    drop(catalog);

    let recs = records(&root);
    let ca = &record_for(&recs, &ia).1["contributors"][0];
    let cb = &record_for(&recs, &ib).1["contributors"][0];
    assert_eq!(ca["display_name"], cb["display_name"]);
    assert_ne!(ca["contributor_id"], cb["contributor_id"]);
}

#[test]
fn search_is_unicode_case_insensitive_and_empty_lists_all() {
    let dir = tempdir().unwrap();
    let mut catalog = Catalog::open(&dir.path().join("Library")).unwrap();
    for (i, title) in ["Árbol Nuevo", "Straße", "Other"].iter().enumerate() {
        let p = source(
            dir.path(),
            &format!("{i}.epub"),
            &epub(title, "Ana", &i.to_string()),
        );
        catalog.import_epub(&p).unwrap();
    }
    assert_eq!(catalog.search("").unwrap().len(), 3);
    let hits = catalog.search("ÁRBOL").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "Árbol Nuevo");
    assert_eq!(catalog.search("árbol").unwrap().len(), 1);
    assert_eq!(catalog.search("STRASSE").unwrap().len(), 1);
    assert!(catalog.search("missing").unwrap().is_empty());
}

#[test]
fn malformed_input_is_rejected_without_records() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Library");
    let mut catalog = Catalog::open(&root).unwrap();

    let garbage = source(dir.path(), "garbage.epub", b"not a zip");
    let empty = source(dir.path(), "empty.epub", b"");
    let mut other = ZipWriter::new(Cursor::new(Vec::new()));
    other
        .start_file("readme.txt", SimpleFileOptions::default())
        .unwrap();
    other.write_all(b"hi").unwrap();
    let plain_zip = source(
        dir.path(),
        "plain.epub",
        &other.finish().unwrap().into_inner(),
    );
    let missing = dir.path().join("missing.epub");

    for path in [&garbage, &empty, &plain_zip, &missing] {
        assert!(catalog.import_epub(path).is_err(), "{path:?} should fail");
    }
    assert!(catalog.search("").unwrap().is_empty());
    assert!(records(&root).is_empty());

    // The catalog stays usable afterwards.
    let ok = source(dir.path(), "ok.epub", &epub("Fine", "Ana", "ok"));
    catalog.import_epub(&ok).unwrap();
    assert_eq!(catalog.search("").unwrap().len(), 1);
}

#[test]
fn rename_of_unknown_book_fails() {
    let dir = tempdir().unwrap();
    let mut catalog = Catalog::open(&dir.path().join("Library")).unwrap();
    assert!(catalog.rename("no-such-book", "Title").is_err());
}

#[test]
fn shared_people_keep_edition_specific_roles_after_restore() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut catalog = Catalog::open(&root).unwrap();
    let a = source(dir.path(), "a.epub", &epub("Story", "", "original"));
    let b = source(dir.path(), "b.epub", &epub("Story", "", "illustrated"));
    let original = id(catalog.import_epub(&a).unwrap());
    let illustrated = id(catalog.import_epub(&b).unwrap());
    let author = catalog.add_contributor(&original, "Ana", "author").unwrap();
    catalog
        .credit_existing(&illustrated, &author, "author")
        .unwrap();
    catalog
        .add_contributor(&illustrated, "Alex", "illustrator")
        .unwrap();
    assert!(
        catalog
            .credit_existing(&illustrated, &author, "author")
            .is_err()
    );
    drop(catalog);

    // Restore an independent copy of a closed library, excluding machine-local locks.
    let restored = dir.path().join("restored");
    fs::create_dir_all(restored.join("books")).unwrap();
    fs::copy(root.join("library.db"), restored.join("library.db")).unwrap();
    for (folder, record) in records(&root) {
        let dest = restored.join("books").join(folder.file_name().unwrap());
        fs::create_dir(&dest).unwrap();
        let name = record["files"][0]["filename"].as_str().unwrap();
        for file in [name, "metadata.json"] {
            fs::copy(folder.join(file), dest.join(file)).unwrap();
        }
        assert_eq!(
            hex(&fs::read(dest.join(name)).unwrap()),
            record["files"][0]["sha256"]
        );
    }
    let catalog = Catalog::open(&restored).unwrap();
    assert_eq!(catalog.search("ana").unwrap().len(), 2);
    assert_eq!(catalog.search("alex").unwrap()[0].id, illustrated);
    let all = records(&restored);
    for (book, count) in [(&original, 1), (&illustrated, 2)] {
        let credits = record_for(&all, book).1["contributors"].as_array().unwrap();
        assert_eq!(credits.len(), count);
        assert_eq!(credits[0]["contributor_id"], author);
    }
}

#[test]
fn interrupted_publication_is_verified_before_recovery() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    drop(Catalog::open(root).unwrap());
    let db = rusqlite::Connection::open(root.join("library.db")).unwrap();
    let bytes = epub("Novel", "Ana", "one");
    let book = uuid::Uuid::new_v4().to_string();
    let asset = uuid::Uuid::new_v4().to_string();
    db.execute("INSERT INTO import_job(id,book_id,asset_id,folder,folder_key,filename,size_bytes,sha256,title,author,state)
        VALUES('job',?1,?2,'Novel','novel','Novel.epub',?3,?4,'Novel','Ana','planned')",
        rusqlite::params![book,asset,bytes.len(),hex(&bytes)]).unwrap();
    let folder = root.join("books/Novel");
    fs::create_dir(&folder).unwrap();
    let file = folder.join("Novel.epub");
    fs::write(&file, b"unexpected data").unwrap();
    let partial = Catalog::open(root).unwrap();
    assert_eq!(partial.recovery_issues.len(), 1);
    assert!(partial.library_books().unwrap().is_empty());
    drop(partial);
    assert_eq!(fs::read(&file).unwrap(), b"unexpected data");
    assert_eq!(
        db.query_row("SELECT count(*) FROM book", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    fs::write(file, bytes).unwrap();
    let catalog = Catalog::open(root).unwrap();
    assert_eq!(catalog.search("Novel").unwrap()[0].id, book);
    assert_eq!(records(root)[0].1["files"][0]["asset_id"], asset);
    assert_eq!(
        db.query_row("SELECT count(*) FROM import_job", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert!(matches!(
        Catalog::open(root),
        Err(hanni_desktop::catalog::Error::Busy)
    ));
}

#[test]
fn foreign_metadata_survives_a_catalog_edit_and_pending_changes_retry() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let src = source(dir.path(), "book.epub", &epub("Original", "Ana", "one"));
    let mut catalog = Catalog::open(&root).unwrap();
    let book = id(catalog.import_epub(&src).unwrap());
    let path = records(&root)[0].0.join("metadata.json");
    let foreign = br#"{"book_id":"different","schema_version":1}"#;
    fs::write(&path, foreign).unwrap();
    assert!(matches!(
        catalog.rename(&book, "Revised"),
        Err(hanni_desktop::catalog::Error::Sidecar(_))
    ));
    assert_eq!(fs::read(&path).unwrap(), foreign);
    drop(catalog);
    fs::rename(&path, dir.path().join("foreign.json")).unwrap();
    let reopened = Catalog::open(&root).unwrap();
    assert_eq!(reopened.search("Revised").unwrap()[0].id, book);
    assert_eq!(records(&root)[0].1["title"], "Revised");
}
