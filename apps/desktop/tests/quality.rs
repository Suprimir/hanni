use hanni_desktop::catalog::{
    Error,
    quality::{Report, compare, inspect},
};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

fn png() -> Vec<u8> {
    use base64::prelude::*;
    BASE64_STANDARD.decode(PNG).unwrap()
}

fn zip(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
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

fn has(report: &Report, needle: &str) -> bool {
    report.warnings.iter().any(|w| w.contains(needle))
}

const CONTAINER: &str = r#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;

fn xhtml(body: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xml:lang="es"><head><title>t</title></head><body>{body}</body></html>"#
    )
    .into_bytes()
}

fn opf(title: &str, extra_items: &str, spine: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/">{title}<dc:creator>Ana Ríos</dc:creator><dc:language>es</dc:language><dc:identifier id="id">urn:uuid:1</dc:identifier><meta name="cover" content="cover"/></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="c2.xhtml" media-type="application/xhtml+xml"/><item id="cover" href="cover.png" media-type="image/png" properties="cover-image"/>{extra_items}</manifest><spine>{spine}</spine></package>"#
    )
    .into_bytes()
}

const NAV: &str = r#"<nav xmlns:epub="http://www.idpf.org/2007/ops" epub:type="toc"><ol><li><a href="c1.xhtml">Uno</a></li><li><a href="c2.xhtml#fin">Dos</a></li></ol></nav>"#;
const TITLE: &str = "<dc:title>Mar &amp; cielo</dc:title>";
const SPINE: &str = r#"<itemref idref="c1"/><itemref idref="c2"/>"#;

fn epub_with(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut entries = vec![
        ("mimetype", b"application/epub+zip".to_vec()),
        ("META-INF/container.xml", CONTAINER.as_bytes().to_vec()),
    ];
    entries.extend(parts.iter().map(|(n, d)| (*n, d.clone())));
    zip(&entries)
}

fn good_epub(chapter1: &str) -> Vec<u8> {
    epub_with(&[
        ("OEBPS/content.opf", opf(TITLE, "", SPINE)),
        ("OEBPS/nav.xhtml", xhtml(NAV)),
        ("OEBPS/c1.xhtml", xhtml(chapter1)),
        (
            "OEBPS/c2.xhtml",
            xhtml(r#"<h1 id="fin">La isla</h1><p>El faro iluminó el mar con su luz blanca.</p>"#),
        ),
        ("OEBPS/cover.png", png()),
    ])
}

const CHAPTER: &str = r#"<h1>El puerto</h1><p>Una brújula y un mapa viejo.</p><p><a href="c2.xhtml#fin">Seguir</a></p>"#;

#[test]
fn clean_epub_has_no_warnings_and_exact_counts() {
    let data = good_epub(CHAPTER);
    let r = inspect(&data, "epub").unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(
        (r.chapters, r.images, r.title.as_str()),
        (2, 1, "Mar & cielo")
    );
    assert_eq!(r.size, data.len() as u64);
    // "El puerto" + "Una brújula y un mapa viejo." + "Seguir" + "La isla" + 8 words.
    assert_eq!(r.words, 2 + 6 + 1 + 2 + 9);
    assert!(r.sample.contains("brújula") && r.sample.contains("faro"));
    assert_eq!(inspect(&data, ".EPUB").unwrap().words, r.words);
}

#[test]
fn broken_epub_reports_navigation_links_images_and_empty_chapters() {
    let bad = r##"<h1>Uno</h1><img src="missing.png" alt=""/><a href="nope.xhtml">x</a><a href="c2.xhtml#ghost">y</a><a href="#nowhere">z</a><a href="https://example.com/">ok</a>"##;
    let data = epub_with(&[
        (
            "OEBPS/content.opf",
            opf(
                "",
                r#"<item id="gone" href="gone.xhtml" media-type="application/xhtml+xml"/>"#,
                r#"<itemref idref="c1"/><itemref idref="c2"/><itemref idref="zzz"/>"#,
            ),
        ),
        (
            "OEBPS/nav.xhtml",
            xhtml(
                r#"<nav><ol><li><a href="c1.xhtml">Uno</a></li><li><a href="lost.xhtml">Lost</a></li></ol></nav>"#,
            ),
        ),
        ("OEBPS/c1.xhtml", xhtml(bad)),
        ("OEBPS/c2.xhtml", xhtml("")),
        ("OEBPS/cover.png", b"not an image".to_vec()),
    ]);
    let r = inspect(&data, "epub").unwrap();
    for needle in [
        "title metadata is missing",
        "gone.xhtml is missing",
        "unknown item \"zzz\"",
        "missing image OEBPS/missing.png",
        "missing file OEBPS/nope.xhtml",
        "missing anchor OEBPS/c2.xhtml#ghost",
        "#nowhere",
        "Chapter 2 (OEBPS/c2.xhtml) is empty",
        "navigation document links to the missing file OEBPS/lost.xhtml",
        "cover.png is empty or corrupt",
    ] {
        assert!(has(&r, needle), "missing {needle:?} in {:#?}", r.warnings);
    }
    assert!(!has(&r, "example.com"));
}

#[test]
fn epub_structure_errors_and_malformed_content() {
    let no_nav = epub_with(&[
        ("OEBPS/content.opf", opf(TITLE, "", SPINE)),
        ("OEBPS/c1.xhtml", xhtml("<p>&nbsp;Hola</p>")),
        ("OEBPS/c2.xhtml", xhtml("<p>Adiós</p>")),
    ]);
    let r = inspect(&no_nav, "epub").unwrap();
    assert!(has(&r, "nav.xhtml is missing"), "{:?}", r.warnings);
    assert!(has(&r, "not well-formed XHTML"));
    assert_eq!(r.words, 2);
    let raw = zip(&[("hello.txt", b"hi".to_vec())]);
    assert!(matches!(inspect(&raw, "epub"), Err(Error::Reader)));
    assert!(matches!(inspect(b"junk", "epub"), Err(Error::Reader)));
    assert!(matches!(inspect(b"", "epub"), Err(Error::Reader)));
    let loose = zip(&[
        ("META-INF/container.xml", CONTAINER.as_bytes().to_vec()),
        ("OEBPS/content.opf", opf(TITLE, "", SPINE)),
        ("OEBPS/nav.xhtml", xhtml(NAV)),
        ("OEBPS/c1.xhtml", xhtml(CHAPTER)),
        ("OEBPS/c2.xhtml", xhtml("<p id=\"fin\">x y</p>")),
        ("OEBPS/cover.png", png()),
    ]);
    assert!(has(
        &inspect(&loose, "epub").unwrap(),
        "mimetype file is missing"
    ));
}

#[test]
fn encoding_damage_is_reported() {
    let mut chapter = xhtml("<p>Ã©xito Ã± â€™ Ã¡rbol</p>");
    chapter.extend_from_slice(b"\xff");
    let data = epub_with(&[
        ("OEBPS/content.opf", opf(TITLE, "", SPINE)),
        ("OEBPS/nav.xhtml", xhtml(NAV)),
        ("OEBPS/c1.xhtml", chapter),
        ("OEBPS/c2.xhtml", xhtml("<p id=\"fin\">ok</p>")),
        ("OEBPS/cover.png", png()),
    ]);
    let r = inspect(&data, "epub").unwrap();
    assert!(has(&r, "is not valid UTF-8"), "{:?}", r.warnings);
    assert!(has(&r, "double-encoded"));
    assert!(has(&r, "replacement characters"));
}

#[test]
fn kepub_requires_kobo_spans() {
    let plain = inspect(&good_epub(CHAPTER), "kepub").unwrap();
    assert!(has(&plain, "koboSpan"));
    let spans = good_epub(
        r##"<h1>El puerto</h1><p><span class="koboSpan" id="kobo.1.1">Una brújula.</span></p><a href="c2.xhtml#fin">s</a>"##,
    );
    let r = inspect(&spans, "kepub.epub").unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

const FB2: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0" xmlns:l="http://www.w3.org/1999/xlink">
<description><title-info><author><first-name>Ana</first-name><last-name>Ríos</last-name></author>
<book-title>Mar &amp; cielo</book-title><lang>es</lang></title-info></description>
<body><section><title><p>El puerto</p></title><p>Una brújula y un mapa.</p>
<image l:href="#sun"/><p><a l:href="#end">Seguir</a></p></section>
<section id="end"><title><p>La isla</p></title><p>El faro iluminó el mar.</p></section></body>
<binary id="sun" content-type="image/png">iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=</binary></FictionBook>"##;

#[test]
fn fictionbook_plain_zipped_and_broken() {
    let r = inspect(FB2.as_bytes(), "fb2").unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(
        (r.chapters, r.images, r.title.as_str()),
        (2, 1, "Mar & cielo")
    );
    assert!(r.sample.contains("faro"));
    let z = zip(&[("Book.fb2", FB2.as_bytes().to_vec())]);
    assert_eq!(inspect(&z, "fb2.zip").unwrap().words, r.words);
    let broken = FB2
        .replace("#sun", "#moon")
        .replace("#end", "#nowhere")
        .replace("<lang>es</lang>", "")
        .replace(
            "<section id=\"end\">",
            "<section id=\"end\"><section><title><p>Vacía</p></title></section>",
        )
        .replace("iVBORw0KGgo", "AAAA");
    let r = inspect(broken.as_bytes(), "fb2").unwrap();
    for needle in [
        "#moon has no binary",
        "#nowhere",
        "language is missing",
        "\"Vacía\" is empty",
        "not a valid image",
    ] {
        assert!(has(&r, needle), "{needle}: {:?}", r.warnings);
    }
    assert!(matches!(inspect(b"<x/>", "fb2"), Err(Error::Literature)));
    let legacy = FB2
        .replace("UTF-8", "windows-1251")
        .replace("Mar &amp; cielo", "Книга мира")
        .replace("Ríos", "Rios")
        .replace("brújula", "brujula")
        .replace("iluminó", "ilumino");
    let (bytes, _, _) = encoding_rs::WINDOWS_1251.encode(&legacy);
    let r = inspect(&bytes, "fb2").unwrap();
    assert_eq!(r.title, "Книга мира");
}

fn docx(body: &str, rels: &str, core: bool, media: bool) -> Vec<u8> {
    let w = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;
    let mut e = vec![
        ("[Content_Types].xml", b"<Types/>".to_vec()),
        (
            "word/document.xml",
            format!("<w:document {w}><w:body>{body}</w:body></w:document>").into_bytes(),
        ),
    ];
    if !rels.is_empty() {
        e.push((
            "word/_rels/document.xml.rels",
            format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#).into_bytes(),
        ));
    }
    if core {
        e.push(("docProps/core.xml", br#"<cp:coreProperties xmlns:cp="x" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Informe</dc:title></cp:coreProperties>"#.to_vec()));
    }
    if media {
        e.push(("word/media/a.png", png()));
    }
    zip(&e)
}

#[test]
fn docx_checks_headings_images_links_and_metadata() {
    let body = r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Intro</w:t></w:r></w:p>
<w:p><w:r><w:t>Hola mundo bonito</w:t></w:r><w:r><w:drawing><a:blip r:embed="rId5"/></w:drawing></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Final</w:t></w:r></w:p>
<w:p><w:del><w:r><w:delText>borrado</w:delText></w:r></w:del></w:p>
<w:p><w:bookmarkStart w:id="0" w:name="fin"/><w:hyperlink w:anchor="fin"><w:r><w:t>ir</w:t></w:r></w:hyperlink></w:p>"#;
    let rels = r#"<Relationship Id="rId5" Type="image" Target="media/a.png"/>"#;
    let r = inspect(&docx(body, rels, true, true), "docx").unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(
        (r.chapters, r.images, r.title.as_str(), r.words),
        (2, 1, "Informe", 6)
    );
    let broken = body.replace("w:anchor=\"fin\"", "w:anchor=\"lost\"");
    let r = inspect(&docx(&broken, "", false, false), "docx").unwrap();
    for needle in [
        "no relationships part",
        "missing relationship",
        "bookmark \"lost\"",
        "no properties part",
    ] {
        assert!(has(&r, needle), "{needle}: {:?}", r.warnings);
    }
    let r = inspect(&docx(body, rels, true, false), "docx").unwrap();
    assert!(has(&r, "missing from the file"));
    let empty = inspect(&docx("<w:p/>", "", true, false), "docx").unwrap();
    assert!(has(&empty, "no readable content"));
    assert!(matches!(
        inspect(&zip(&[("a", vec![1])]), "docx"),
        Err(Error::Document)
    ));
}

#[test]
fn rtf_text_unicode_title_and_truncation() {
    let rtf = br"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0 Arial;}}{\info{\title Mi libro}{\author Ana}}{\stylesheet{\s1 heading 1;}}\pard\s1 Cap\'edtulo uno\par\pard Texto con \u8212? raya y \u233?l.\par{\*\generator Word;}{\pict\pngblip 0102}\pard\s1 Dos\par}";
    let r = inspect(rtf, "rtf").unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!((r.title.as_str(), r.chapters, r.images), ("Mi libro", 2, 1));
    assert!(
        r.sample.contains("Capítulo uno") && r.sample.contains("— raya y él."),
        "{}",
        r.sample
    );
    assert!(!r.sample.contains("Arial") && !r.sample.contains("generator"));
    let cut = &rtf[..rtf.len() - 12];
    let r = inspect(cut, "rtf").unwrap();
    assert!(has(&r, "truncated"));
    assert!(matches!(inspect(b"plain", "rtf"), Err(Error::Document)));
}

#[test]
fn txt_encoding_chapters_and_binary_content() {
    let r = inspect(
        "Mi libro\r\nCapítulo 1\r\nHola mundo.\r\nCapítulo 2\r\nAdiós.".as_bytes(),
        "txt",
    )
    .unwrap();
    assert_eq!((r.chapters, r.words, r.title.as_str()), (2, 9, "Mi libro"));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    let r = inspect(b"Caf\xe9 con leche\nMas\r\n", "txt").unwrap();
    assert!(has(&r, "not valid UTF-8") && has(&r, "replacement") && has(&r, "mixed"));
    let r = inspect(b"abc\0\0def", "txt").unwrap();
    assert!(has(&r, "binary"));
    let utf16: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain("Hola".encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    let r = inspect(&utf16, "txt").unwrap();
    assert!(has(&r, "UTF-16") && r.words == 1);
    assert!(has(&inspect(b"  \n ", "txt").unwrap(), "no readable text"));
}

#[test]
fn html_metadata_anchors_images_and_scripts() {
    let good = format!(
        r##"<!doctype html><html lang="es"><head><meta charset="utf-8"><title>Página</title></head><body><h1>Uno</h1><p id="a">Hola <a href="#a">aquí</a></p><img src="data:image/png;base64,{PNG}"></body></html>"##
    );
    let r = inspect(good.as_bytes(), "html").unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(
        (r.title.as_str(), r.chapters, r.images, r.words),
        ("Página", 1, 1, 3)
    );
    let bad = r##"<html><body><script>x()</script><p>Año <a href="#zz">z</a></p><img src="pic.png"><img src="data:image/png;base64,AAAA"></body></html>"##;
    let r = inspect(bad.as_bytes(), "htm").unwrap();
    for needle in [
        "no <title>",
        "lang attribute",
        "script",
        "#zz",
        "linked, not embedded",
        "corrupt",
    ] {
        assert!(has(&r, needle), "{needle}: {:?}", r.warnings);
    }
    let (latin, _, _) = encoding_rs::WINDOWS_1252.encode(
        "<html><head><meta charset=\"windows-1252\"><title>Año</title></head><body>ñandú</body></html>",
    );
    let r = inspect(&latin, "html").unwrap();
    assert_eq!(r.title, "Año");
    assert!(r.sample.contains("ñandú") && r.warnings.iter().all(|w| !w.contains("UTF-8")));
    assert!(matches!(
        inspect(b"no markup", "html"),
        Err(Error::Document)
    ));
}

const PDF: &[u8] = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>endobj\n3 0 obj<</Type /Page/Parent 2 0 R>>endobj\n4 0 obj<</Type/Page/Parent 2 0 R/Resources<</XObject<</I 6 0 R>>>>>>endobj\n5 0 obj<</Title (Mi \\(PDF\\))/Producer (Hanni)>>endobj\n6 0 obj<</Type/XObject/Subtype/Image/Width 1>>stream\nx\nendstream endobj\ntrailer<</Info 5 0 R>>\nstartxref\n9\n%%EOF\n";

#[test]
fn pdf_structure_pages_title_and_truncation() {
    let r = inspect(PDF, "pdf").unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(
        (r.chapters, r.images, r.title.as_str(), r.words),
        (2, 1, "Mi (PDF)", 0)
    );
    let cut = &PDF[..PDF.len() - 30];
    assert!(has(&inspect(cut, "pdf").unwrap(), "truncated"));
    let mut enc = PDF.to_vec();
    enc.splice(10..10, b"/Encrypt 9 0 R ".iter().copied());
    assert!(has(&inspect(&enc, "pdf").unwrap(), "encrypted"));
    assert!(matches!(inspect(b"hello", "pdf"), Err(Error::Pdf)));
}

#[test]
fn cbz_pages_order_corruption_and_comicinfo() {
    let info = br#"<ComicInfo><Title>Tomo</Title><PageCount>3</PageCount></ComicInfo>"#.to_vec();
    let ok = zip(&[
        ("ComicInfo.xml", info.clone()),
        ("001.png", png()),
        ("002.png", png()),
        ("010.png", png()),
    ]);
    let r = inspect(&ok, "cbz").unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!((r.chapters, r.images, r.title.as_str()), (3, 3, "Tomo"));
    let bad = zip(&[
        ("ComicInfo.xml", info),
        ("p1.png", png()),
        ("p2.png", png()),
        ("p10.png", b"broken".to_vec()),
        ("notes.txt", b"x".to_vec()),
    ]);
    let r = inspect(&bad, "cbz").unwrap();
    assert!(has(&r, "zero-padded"), "{:?}", r.warnings);
    assert!(has(&r, "p10.png is empty or corrupt") && has(&r, "not pages"));
    let few = zip(&[
        (
            "ComicInfo.xml",
            br#"<ComicInfo><PageCount>9</PageCount></ComicInfo>"#.to_vec(),
        ),
        ("1.png", png()),
    ]);
    assert!(has(
        &inspect(&few, "cbz").unwrap(),
        "says 9 pages but the archive has 1"
    ));
    let empty = inspect(&zip(&[("a.txt", b"x".to_vec())]), "cbz").unwrap();
    assert!(has(&empty, "no JPEG"));
    assert!(matches!(inspect(b"zzzz", "cbz"), Err(Error::Comic)));
    let rar = inspect(b"Rar!\x1a\x07\x01\x00xxxx", "cbr").unwrap();
    assert!(has(&rar, "not inspected"));
    assert!(matches!(inspect(b"nope", "cbr"), Err(Error::Comic)));
    assert!(has(&inspect(&ok, "cbr").unwrap(), "named CBR"));
}

#[test]
fn kindle_and_unknown_inputs_are_rejected() {
    assert!(matches!(
        inspect(b"not a kindle book at all", "mobi"),
        Err(Error::Mobipocket)
    ));
    assert!(matches!(
        inspect(&[0u8; 200], "azw3"),
        Err(Error::Mobipocket)
    ));
    assert!(matches!(
        inspect(b"x", "odt"),
        Err(Error::UnsupportedExport)
    ));
}

#[test]
fn azw3_roundtrip_through_the_sandboxed_decoder() {
    use boko::{
        Book, Format,
        export::{Azw3Exporter, Exporter},
    };
    let epub = good_epub(CHAPTER);
    let book = Book::from_bytes(&epub, Format::Epub).unwrap();
    let mut out = Cursor::new(Vec::new());
    Azw3Exporter::new().export(&book, &mut out).unwrap();
    let r = inspect(out.get_ref(), "azw3").unwrap();
    assert_eq!(r.title, "Mar & cielo");
    assert!(r.words >= 12 && r.chapters >= 1, "{r:?}");
}

#[test]
fn kindle_chapter_links_resolve_after_decoding() {
    use boko::{
        Book, Format,
        export::{Azw3Exporter, Exporter},
    };
    let source = epub_with(&[
        ("OEBPS/content.opf", opf(TITLE, "", SPINE)),
        (
            "OEBPS/nav.xhtml",
            xhtml(&NAV.replace("c2.xhtml#fin", "c2.xhtml")),
        ),
        (
            "OEBPS/c1.xhtml",
            xhtml(r#"<h1>Start</h1><p><a href="c2.xhtml">Go to island</a></p>"#),
        ),
        (
            "OEBPS/c2.xhtml",
            xhtml("<h1>Island</h1><p>The lighthouse.</p>"),
        ),
        ("OEBPS/cover.png", png()),
    ]);
    let book = Book::from_bytes(&source, Format::Epub).unwrap();
    let mut out = Cursor::new(Vec::new());
    Azw3Exporter::new().export(&book, &mut out).unwrap();
    let report = inspect(out.get_ref(), "azw3").unwrap();
    assert!(!has(&report, "missing anchor"), "{:?}", report.warnings);
    assert!(report.sample.contains("Go to island"));
}

#[test]
fn compare_reports_lost_text_chapters_images_and_title() {
    let before = Report {
        size: 1000,
        words: 1000,
        chapters: 10,
        images: 4,
        title: "Mar".into(),
        sample: "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec romeo sierra tango uniform victor whiskey xray yankee zulu ".repeat(2),
        ..Default::default()
    };
    let mut after = Report {
        size: 900,
        words: 700,
        chapters: 6,
        images: 1,
        title: String::new(),
        sample: "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima "
            .repeat(3),
        ..Default::default()
    };
    compare(&before, &mut after);
    for needle in [
        "300 words (30%)",
        "Fewer chapters",
        "3 of 4 images",
        "title \"Mar\" was lost",
        "distinct words",
    ] {
        assert!(has(&after, needle), "{needle}: {:?}", after.warnings);
    }
    let count = after.warnings.len();
    compare(&before, &mut after);
    assert_eq!(after.warnings.len(), count, "compare is idempotent");
    let mut same = before.clone();
    compare(&before, &mut same);
    assert!(same.warnings.is_empty(), "{:?}", same.warnings);
    let mut fixed = Report {
        chapters: 20,
        ..Default::default()
    };
    compare(&before, &mut fixed);
    assert!(has(&fixed, "could not be verified"));
    let mut blank = Report::default();
    compare(&before, &mut blank);
    assert!(
        has(&blank, "No readable text")
            && has(&blank, "No chapters")
            && has(&blank, "All 4 images")
    );
}

#[test]
fn report_serializes_without_the_sample_and_caps_it() {
    let text = "palabra ".repeat(20_000);
    let r = inspect(text.as_bytes(), "txt").unwrap();
    assert_eq!(r.words, 20_000);
    assert!(r.sample.len() <= 64 * 1024 && r.sample.len() > 60_000);
    let json = serde_json::to_string(&r).unwrap();
    assert!(!json.contains("sample") && !json.contains("palabra"));
    let back: Report = serde_json::from_str(&json).unwrap();
    assert_eq!((back.words, back.sample.len()), (20_000, 0));
}
