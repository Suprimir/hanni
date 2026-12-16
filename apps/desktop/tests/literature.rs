use hanni_desktop::catalog::{
    Catalog, Error, ImportOutcome,
    conversion::Settings,
    literature,
    notebook::{Notebook, find},
};
use std::{
    fs,
    io::{Cursor, Read, Write},
    sync::atomic::AtomicBool,
};
use tempfile::tempdir;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const BOOK: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0" xmlns:l="http://www.w3.org/1999/xlink">
<description><title-info><author><first-name>Ana</first-name><last-name>Ríos</last-name></author>
<book-title>Mar &amp; cielo</book-title><coverpage><image l:href="#sun"/></coverpage><lang>es</lang></title-info></description>
<body><section><title><p>El puerto</p></title><p>Una <emphasis>brújula</emphasis> y un mapa.</p>
<image l:href="#sun" alt="Sol"/><p><a l:href="#end">Seguir</a></p></section>
<section id="end"><title><p>La isla</p></title><p>El faro iluminó el mar.</p></section></body>
<binary id="sun" content-type="image/png">iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=</binary></FictionBook>"##;

fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        zip.start_file(
            *name,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn fictionbook_original_resume_conversion_and_export() {
    for (suffix, data) in [
        ("fb2", BOOK.as_bytes().to_vec()),
        ("fb2.zip", archive(&[("folder/Book.FB2", BOOK.as_bytes())])),
    ] {
        let dir = tempdir().unwrap();
        let root = dir.path().join("library");
        let input = dir.path().join(format!("read.{}", suffix.to_uppercase()));
        fs::write(&input, &data).unwrap();
        let mut db = Catalog::open(&root).unwrap();
        let plan = db.plan_import(&input).unwrap();
        let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
            panic!()
        };
        let row = db.library_books().unwrap().remove(0);
        assert_eq!(
            (&*row.title, &*row.author, &*row.format),
            ("Mar & cielo", "Ana Ríos", suffix)
        );
        assert!(row.generated.is_none());
        let original = db.verified_path(&id).unwrap();
        let cover = literature::cover(&original).unwrap();
        assert_eq!(image::load_from_memory(&cover).unwrap().width(), 1);
        let publication = db.open_reader(&id, None).unwrap();
        let mut layout = db.layout(&publication).unwrap();
        assert_eq!(layout.sections.len(), 2);
        assert_eq!(layout.sections[1].2, "La isla");
        assert_eq!(publication.images.load("image0.png").unwrap(), cover);
        assert_eq!(
            find(&publication.images, &layout.sections, "brujula").total,
            1
        );
        let mut hit = find(&publication.images, &layout.sections, "faro")
            .hits
            .remove(0);
        assert_eq!(hit.section, 1);
        hit.note = "Return here".into();
        hit.color = 2;
        layout.location[0] = 1;
        db.save_layout(&layout.key, layout.location).unwrap();
        let notes = Notebook {
            marks: vec![hit],
            ..Default::default()
        };
        db.save_notebook(&layout.key, &notes).unwrap();
        let preview = db.preview_conversion(&id).unwrap();
        assert!(preview.structured_source && preview.sample.contains("La isla"));
        assert!(matches!(
            db.convert(&id, Settings::default(), &AtomicBool::new(true)),
            Err(Error::Cancelled)
        ));
        let flag = AtomicBool::new(false);
        let asset = db.convert(&id, Settings::default(), &flag).unwrap();
        assert!(matches!(
            db.convert(&id, Settings::default(), &flag),
            Err(Error::Conflict)
        ));
        drop(db);
        let db = Catalog::open(&root).unwrap();
        let resumed = db.layout(&db.open_reader(&id, None).unwrap()).unwrap();
        assert_eq!(resumed.location[0], 1);
        assert_eq!(resumed.notebook, notes);
        let generated = db
            .layout(&db.open_reader(&id, Some(&asset)).unwrap())
            .unwrap();
        assert_eq!(generated.sections, resumed.sections);
        let copy = db
            .export_file(&id, None, dir.path(), "Original", |_| true)
            .unwrap();
        assert!(copy.path.ends_with(format!("Original.{suffix}")));
        assert_eq!(fs::read(copy.path).unwrap(), data);
        let out = db
            .export_file(&id, Some(&asset), dir.path(), "Converted", |_| true)
            .unwrap();
        let mut zip = ZipArchive::new(fs::File::open(&out.path).unwrap()).unwrap();
        let mut html = String::new();
        zip.by_name("text.xhtml")
            .unwrap()
            .read_to_string(&mut html)
            .unwrap();
        let doc = roxmltree::Document::parse(&html).unwrap();
        let target = doc
            .descendants()
            .find_map(|n| n.attribute("href"))
            .unwrap()
            .trim_start_matches('#');
        assert!(doc.descendants().any(|n| n.attribute("id") == Some(target)));
        assert!(html.contains("<em>brújula</em>"));
        assert_eq!(fs::read(&original).unwrap(), data);
        fs::write(&original, b"changed").unwrap();
        assert!(matches!(db.open_reader(&id, None), Err(Error::Damaged)));
    }
}

#[test]
fn kepub_preserves_anchor_and_export_suffix() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let mut entries=vec![
        ("mimetype",&b"application/epub+zip"[..]),
        ("META-INF/container.xml",br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#),
        ("book.opf",br#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">coast</dc:identifier><dc:title>Coast</dc:title><dc:language>en</dc:language></metadata><manifest><item id="body" href="content.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="body"/></spine></package>"#),
        ("content.xhtml",br#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Coast</title></head><body><p><span class="koboSpan" id="kobo.1.1">On the coast.</span></p></body></html>"#)
    ];
    let path = dir.path().join("Book.KEPUB.EPUB");
    let data = archive(&entries);
    fs::write(&path, &data).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(db.plan_import(&path).unwrap()).unwrap()
    else {
        panic!()
    };
    let short = dir.path().join("Book.kepub");
    fs::write(&short, &data).unwrap();
    assert_eq!(
        db.plan_import(&short).unwrap().duplicate_id(),
        Some(id.as_str())
    );
    assert_eq!(db.library_books().unwrap()[0].format, "kepub");
    let before = db.open_reader(&id, None).unwrap();
    assert_eq!(
        find(
            &before.images,
            &db.layout(&before).unwrap().sections,
            "coast"
        )
        .total,
        1
    );
    let asset = db
        .convert(&id, Settings::default(), &AtomicBool::new(false))
        .unwrap();
    let mut zip =
        ZipArchive::new(fs::File::open(db.verified_file(&id, Some(&asset)).unwrap()).unwrap())
            .unwrap();
    let mut html = String::new();
    zip.by_name("content.xhtml")
        .unwrap()
        .read_to_string(&mut html)
        .unwrap();
    assert!(
        !html.contains("koboSpan") && html.contains("kobo.1.1") && html.contains("On the coast.")
    );
    let copy = db
        .export_file(&id, None, dir.path(), "Copy", |_| true)
        .unwrap();
    assert!(copy.path.ends_with("Copy.kepub.epub"));
    assert_eq!(fs::read(copy.path).unwrap(), data);
    entries.push(("META-INF/rights.xml", b"<rights/>"));
    fs::write(&path, archive(&entries)).unwrap();
    assert!(matches!(db.plan_import(&path), Err(Error::Literature)));
}

#[test]
fn reject_invalid_xml_ambiguous_and_unsafe_archives() {
    let dir = tempdir().unwrap();
    let db = Catalog::open(&dir.path().join("library")).unwrap();
    for (name, data) in [
        ("broken.fb2", b"<FictionBook>".to_vec()),
        ("other.fb2", b"<html/>".to_vec()),
 ("empty.fb2",b"<FictionBook><description><title-info><book-title>Empty</book-title></title-info></description><body/></FictionBook>".to_vec()),
        ("wrong.fb2.zip", archive(&[("book.txt", BOOK.as_bytes())])),
        (
            "escape.fb2.zip",
            archive(&[("../book.fb2", BOOK.as_bytes())]),
        ),
        (
            "pair.fb2.zip",
            archive(&[("A.fb2", BOOK.as_bytes()), ("B.fb2", BOOK.as_bytes())]),
        ),
        ("invalid.kepub", BOOK.as_bytes().to_vec()),
    ] {
        let input = dir.path().join(name);
        fs::write(&input, data).unwrap();
        assert!(
            matches!(db.plan_import(&input), Err(Error::Literature)),
            "{name}"
        );
    }
    assert!(db.library_books().unwrap().is_empty());
}

#[test]
fn fictionbook_declared_legacy_encoding_and_publication_date() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let path = dir.path().join("legacy.fb2");
    let xml = r#"<?xml version="1.0" encoding="windows-1251"?>
<FictionBook><description><title-info><book-title>Маяк</book-title><lang>ru</lang></title-info>
<publish-info><year>1986</year></publish-info></description>
<body><section><p>Волны и ветер.</p></section></body></FictionBook>"#;
    let (encoded, _, errors) = encoding_rs::WINDOWS_1251.encode(xml);
    assert!(!errors);
    fs::write(&path, encoded).unwrap();
    let plan = db.plan_import(&path).unwrap();
    assert_eq!(plan.metadata().title, "Маяк");
    assert_eq!(literature::publication_year(&path), Some(1986));
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!()
    };
    let publication = db.open_reader(&id, None).unwrap();
    assert_eq!(
        find(
            &publication.images,
            &db.layout(&publication).unwrap().sections,
            "ветер"
        )
        .total,
        1
    );
}
