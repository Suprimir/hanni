use hanni_desktop::catalog::{Catalog, Error, ImportOutcome, conversion::Settings};
use std::{fs, io::Read, path::Path, sync::atomic::AtomicBool};
use tempfile::tempdir;
use zip::ZipArchive;

const TEXT: &str =
    "\u{feff}Capítulo 1 — El río\r\nAna & José\r\n3 < 5\r\n\r\nCapítulo 2\r¡Llegamos!";

fn import(db: &mut Catalog, src: &Path) -> String {
    let plan = db.plan_import(src).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!("unexpected duplicate")
    };
    id
}

fn entry(path: &Path, name: &str) -> String {
    let mut zip = ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    zip.by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    roxmltree::Document::parse(&text).unwrap();
    text
}

#[test]
fn converted_edition_survives_restart_and_both_files_repair_independently() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let src = dir.path().join("Viaje.TXT");
    fs::write(&src, TEXT).unwrap();
    let id = import(&mut db, &src);
    let txt = db.verified_path(&id).unwrap();
    assert_eq!(
        db.plan_import(&src).unwrap().duplicate_id(),
        Some(id.as_str())
    );
    db.edit_details(&id, "Viaje <1>", "D & J").unwrap();
    let preview = db.preview_conversion(&id).unwrap();
    assert_eq!(preview.chapters, 2);
    let options = Settings {
        language: 1,
        ..Default::default()
    };
    assert!(preview.opening(options).contains("Ana & José 3 < 5"));
    let asset = db.convert(&id, options, &AtomicBool::new(false)).unwrap();
    drop(db);
    let mut db = Catalog::open(&root).unwrap();
    let books = db.library_books().unwrap();
    assert_eq!(books.len(), 1);
    assert_eq!(books[0].generated.as_ref(), Some(&asset));
    assert_eq!(db.original_path(&id).unwrap(), src);
    assert_eq!(db.verified_path(&id).unwrap(), txt);
    let epub = db.verified_file(&id, Some(&asset)).unwrap();
    assert_eq!(epub, txt.with_extension("epub"));
    assert_eq!(fs::read_to_string(&src).unwrap(), TEXT);
    assert_eq!(fs::read_to_string(&txt).unwrap(), TEXT);
    let opf = entry(&epub, "book.opf");
    assert!(
        opf.contains("xml:lang=\"es\"")
            && opf.contains("D &amp; J")
            && opf.contains("Viaje &lt;1&gt;")
    );
    let nav = entry(&epub, "nav.xhtml");
    let body = entry(&epub, "text.xhtml");
    for n in 1..=2 {
        assert!(nav.contains(&format!("text.xhtml#c{n}\"")));
        assert!(body.contains(&format!("<h2 id=\"c{n}\"")));
    }
    let doc = roxmltree::Document::parse(&body).unwrap();
    let prose = doc
        .descendants()
        .filter(|n| n.has_tag_name("p") || n.has_tag_name("h2"))
        .map(|n| n.text().unwrap())
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        prose,
        TEXT.trim_start_matches('\u{feff}')
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    );
    let sidecar: serde_json::Value =
        serde_json::from_slice(&fs::read(txt.with_file_name("metadata.json")).unwrap()).unwrap();
    let files = sidecar["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    let file = |ext: &str| files.iter().find(|f| f["format"] == ext).unwrap();
    let info = &file("epub")["conversion"];
    assert_eq!(info["source_sha256"], file("txt")["sha256"]);
    assert_eq!(info["language"], "es");
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
    assert!(db.convert(&id, options, &AtomicBool::new(false)).is_err());
    let backup = dir.path().join("backup.epub");
    fs::copy(&epub, &backup).unwrap();
    fs::remove_file(&epub).unwrap();
    assert!(db.verified_file(&id, Some(&asset)).is_err());
    db.verified_path(&id).unwrap();
    db.repair_file(&id, Some(&asset), &backup).unwrap();
    fs::remove_file(&txt).unwrap();
    db.verified_file(&id, Some(&asset)).unwrap();
    db.repair(&id, &src).unwrap();
    db.verified_path(&id).unwrap();
}

#[test]
fn explicit_line_breaks_and_title_only_navigation() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let src = dir.path().join("poem.txt");
    fs::write(&src, TEXT).unwrap();
    let id = import(&mut db, &src);
    let asset = db
        .convert(
            &id,
            Settings {
                flat: true,
                keep_lines: true,
                ..Default::default()
            },
            &AtomicBool::new(false),
        )
        .unwrap();
    let path = db.verified_file(&id, Some(&asset)).unwrap();
    assert!(entry(&path, "text.xhtml").contains("Ana &amp; José<br/>3 &lt; 5"));
    assert_eq!(entry(&path, "nav.xhtml").matches("<li>").count(), 1);
}

#[test]
fn cancel_writer_error_changed_input_and_collision_never_publish() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let src = dir.path().join("many.txt");
    fs::write(&src, "# Heading\n".repeat(10001)).unwrap();
    let id = import(&mut db, &src);
    let txt = db.verified_path(&id).unwrap();
    let epub = txt.with_extension("epub");
    let run =
        |db: &mut Catalog, cancel| db.convert(&id, Settings::default(), &AtomicBool::new(cancel));
    assert!(matches!(run(&mut db, true), Err(Error::Cancelled)));
    assert!(matches!(run(&mut db, false), Err(Error::TooManyHeadings)));
    assert!(!epub.exists());
    assert_eq!(fs::read_dir(root.join("books")).unwrap().count(), 1);
    fs::write(&epub, "unrelated").unwrap();
    assert!(matches!(run(&mut db, false), Err(Error::Conflict)));
    assert_eq!(fs::read_to_string(&epub).unwrap(), "unrelated");
    fs::remove_file(&epub).unwrap();
    fs::write(&txt, "replacement").unwrap();
    assert!(matches!(run(&mut db, false), Err(Error::Damaged)));
    assert!(!epub.exists());
    assert!(db.library_books().unwrap()[0].generated.is_none());
}

#[test]
fn reject_invalid_text_before_copying() {
    let dir = tempdir().unwrap();
    let db = Catalog::open(&dir.path().join("library")).unwrap();
    let src = dir.path().join("bad.txt");
    for data in [&b"\xff"[..], b"  ", b"bad\0", b"\x01", b"\xef\xbb\xbf"] {
        fs::write(&src, data).unwrap();
        assert!(matches!(db.plan_import(&src), Err(Error::Text)));
    }
    fs::File::create(&src)
        .unwrap()
        .set_len(8 * 1024 * 1024 + 1)
        .unwrap();
    assert!(matches!(db.plan_import(&src), Err(Error::Text)));
    assert!(db.library_books().unwrap().is_empty());
}

#[test]
fn epub_to_kf8_preserves_navigation_source_and_verified_export() {
    let dir = tempdir().unwrap();
    let mut source = Catalog::open(&dir.path().join("fixture")).unwrap();
    let txt = dir.path().join("sample.txt");
    fs::write(&txt, TEXT).unwrap();
    let source_id = import(&mut source, &txt);
    let flag = AtomicBool::new(false);
    let asset = source
        .convert(&source_id, Settings::default(), &flag)
        .unwrap();
    let epub = source.verified_file(&source_id, Some(&asset)).unwrap();
    let original = fs::read(&epub).unwrap();
    let root = dir.path().join("test");
    let mut db = Catalog::open(&root).unwrap();
    let id = import(&mut db, &epub);
    let preview = db.preview_conversion(&id).unwrap();
    assert!(preview.azw3 && preview.chapters >= 2);
    let path = db.verified_path(&id).unwrap().with_extension("azw3");
    assert!(matches!(
        db.convert(&id, Settings::default(), &AtomicBool::new(true)),
        Err(Error::Cancelled)
    ));
    assert!(!path.exists());
    fs::write(&path, b"occupied").unwrap();
    assert!(matches!(
        db.convert(&id, Settings::default(), &flag),
        Err(Error::Conflict)
    ));
    assert_eq!(fs::read(&path).unwrap(), b"occupied");
    fs::remove_file(&path).unwrap();
    let kf = db.convert(&id, Settings::default(), &flag).unwrap();
    drop(db);
    let db = Catalog::open(&root).unwrap();
    let book = db.library_books().unwrap().pop().unwrap();
    assert_eq!(book.kindle_format(), Some("azw3"));
    assert_eq!(book.generated.as_ref(), Some(&kf));
    assert_eq!(fs::read(db.verified_path(&id).unwrap()).unwrap(), original);
    let copy = db.verified_file(&id, Some(&kf)).unwrap();
    let kindle = boko::Book::open(&copy).unwrap();
    assert_eq!(kindle.toc().len(), preview.chapters);
    assert!(kindle.toc().iter().any(|v| v.title.contains("El río")));
    let out = dir.path().join("out");
    fs::create_dir(&out).unwrap();
    let receipt = db
        .export_file(&id, Some(&kf), &out, "Test", |_| true)
        .unwrap();
    assert_eq!(receipt.path, out.join("Test.azw3"));
    assert_eq!(fs::read(&copy).unwrap(), fs::read(receipt.path).unwrap());
    assert_eq!(db.verified_azw3(&id, &kf).unwrap().1, receipt.sha256);
    fs::write(copy, b"modified").unwrap();
    assert!(matches!(db.verified_azw3(&id, &kf), Err(Error::Damaged)));
}
