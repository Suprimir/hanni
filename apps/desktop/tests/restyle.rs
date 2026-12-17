use hanni_desktop::catalog::{Error, restyle::apply};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read, Write},
    sync::atomic::AtomicBool,
};
use tempfile::tempdir;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const CONTAINER: &str = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;

const OPF: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="uid">urn:uuid:1234</dc:identifier>
    <dc:title id="t">Old Title</dc:title>
    <dc:creator id="c1">Old Author</dc:creator>
    <meta refines="#c1" property="file-as">Author, Old</meta>
    <dc:language>en</dc:language>
    <meta property="dcterms:modified">2024-01-01T00:00:00Z</meta>
    <meta name="cover" content="cover"/>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="ch1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/>
    <item id="css" href="css/style.css" media-type="text/css"/>
    <item id="cover" href="images/cover.png" media-type="image/png" properties="cover-image"/>
    <item id="pic" href="images/pic.png" media-type="image/png"/>
    <item id="copy" href="images/copy.png" media-type="image/png"/>
    <item id="font" href="fonts/book.ttf" media-type="font/ttf"/>
  </manifest>
  <spine><itemref idref="ch1"/></spine>
</package>"##;

const CHAPTER: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>One</title><link rel="stylesheet" href="../css/style.css"/></head>
<body><p>Don't panic.</p><img src="../images/pic.png" alt="a"/><img src='../images/copy.png' alt="b"/>
<img src="../images/cover.png" alt="c"/><p style="background:url(../images/pic.png)">x</p></body></html>"#;

const NAV: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>n</title></head><body><nav><a href="text/ch1.xhtml">One</a></nav></body></html>"#;

const STYLE: &str = "@font-face{font-family:'Book';src:url(../fonts/book.ttf)}\nbody{background:url('../images/pic.png')}\np{margin:0}\n";

fn png(w: u32, h: u32, colour: [u8; 3]) -> Vec<u8> {
    let mut image = RgbImage::new(w, h);
    for (x, y, p) in image.enumerate_pixels_mut() {
        *p = Rgb([
            colour[0].wrapping_add((x * 3) as u8),
            colour[1].wrapping_add((y * 5) as u8),
            colour[2],
        ]);
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn archive(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn files(opf: &str) -> Vec<(&'static str, Vec<u8>)> {
    let pic = png(400, 300, [10, 20, 30]);
    vec![
        ("mimetype", b"application/epub+zip".to_vec()),
        ("META-INF/container.xml", CONTAINER.as_bytes().to_vec()),
        ("OEBPS/content.opf", opf.as_bytes().to_vec()),
        ("OEBPS/nav.xhtml", NAV.as_bytes().to_vec()),
        ("OEBPS/text/ch1.xhtml", CHAPTER.as_bytes().to_vec()),
        ("OEBPS/css/style.css", STYLE.as_bytes().to_vec()),
        ("OEBPS/images/cover.png", png(200, 300, [200, 0, 0])),
        ("OEBPS/images/pic.png", pic.clone()),
        ("OEBPS/images/copy.png", pic),
        ("OEBPS/fonts/book.ttf", b"\0\x01\0\0fakefontdata".to_vec()),
    ]
}

fn book() -> Vec<u8> {
    archive(&files(OPF))
}

fn run(data: &[u8], options: Value) -> Vec<u8> {
    apply(data, &options, &AtomicBool::new(false)).unwrap()
}

fn read(data: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut zip = ZipArchive::new(Cursor::new(data)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).unwrap();
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).unwrap();
            (f.name().unwrap().into_owned(), buf)
        })
        .collect()
}

fn text(files: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(
        files
            .get(name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .clone(),
    )
    .unwrap()
}

/// Every manifest item exists, every XML part parses and no reference dangles.
fn assert_consistent(data: &[u8]) {
    let files = read(data);
    assert_eq!(
        ZipArchive::new(Cursor::new(data))
            .unwrap()
            .by_index(0)
            .unwrap()
            .name()
            .unwrap(),
        "mimetype"
    );
    let opf = text(&files, "OEBPS/content.opf");
    let doc = roxmltree::Document::parse(&opf).unwrap();
    let mut ids = Vec::new();
    for item in doc.descendants().filter(|n| n.has_tag_name("item")) {
        let href = item.attribute("href").unwrap();
        assert!(
            files.contains_key(&format!("OEBPS/{href}")),
            "manifest names missing {href}"
        );
        ids.push(item.attribute("id").unwrap());
    }
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "duplicate manifest ids");
    for r in doc.descendants().filter(|n| n.has_tag_name("itemref")) {
        assert!(ids.contains(&r.attribute("idref").unwrap()));
    }
    if let Some(m) = doc
        .descendants()
        .find(|n| n.has_tag_name("meta") && n.attribute("name") == Some("cover"))
    {
        assert!(
            ids.contains(&m.attribute("content").unwrap()),
            "dangling cover meta"
        );
    }
    for name in ["OEBPS/text/ch1.xhtml", "OEBPS/nav.xhtml"] {
        roxmltree::Document::parse(&text(&files, name)).unwrap();
    }
}

fn opf_of(data: &[u8]) -> String {
    text(&read(data), "OEBPS/content.opf")
}

#[test]
fn defaults_preserve_the_book_bytes() {
    let data = book();
    assert_eq!(run(&data, json!({})), data);
    assert_eq!(run(&data, Value::Null), data);
    assert_eq!(
        run(
            &data,
            json!({"style":"original","keep_cover":true,"keep_images":true,"font":"original"})
        ),
        data
    );
}

#[test]
fn optimized_style_adds_one_stylesheet_and_links_every_document() {
    let out = run(
        &book(),
        json!({"style":"optimized","font":"Georgia, serif","font_size":"110%","margins":"1.5em"}),
    );
    assert_consistent(&out);
    let files = read(&out);
    let sheet = text(&files, "OEBPS/hanni-restyle.css");
    assert!(sheet.contains("font-family:\"Georgia\", serif!important"));
    assert!(sheet.contains("font-size:110%!important"));
    assert!(sheet.contains("line-height:1.5!important"));
    assert!(sheet.contains("margin-left:1.5em!important"));
    assert!(sheet.contains("text-align:justify"));
    assert!(text(&files, "OEBPS/text/ch1.xhtml").contains(r#"href="../hanni-restyle.css""#));
    assert!(
        text(&files, "OEBPS/nav.xhtml").contains(
            r#"<link rel="stylesheet" type="text/css" href="hanni-restyle.css"/></head>"#
        )
    );
    let opf = opf_of(&out);
    assert!(opf.contains(r#"href="hanni-restyle.css" media-type="text/css""#));
    // Untouched parts keep their exact bytes.
    let before = read(&book());
    assert_eq!(
        files["OEBPS/images/pic.png"],
        before["OEBPS/images/pic.png"]
    );
    assert_eq!(files["OEBPS/css/style.css"], before["OEBPS/css/style.css"]);
}

#[test]
fn restyling_twice_does_not_duplicate_links_or_items() {
    let options = json!({"style":"optimized","color":"#222","background":"#fffff0"});
    let once = run(&book(), options.clone());
    let twice = run(&once, options);
    assert_consistent(&twice);
    let files = read(&twice);
    assert_eq!(
        text(&files, "OEBPS/text/ch1.xhtml")
            .matches("hanni-restyle")
            .count(),
        1,
        "{}",
        text(&files, "OEBPS/text/ch1.xhtml")
    );
    assert_eq!(opf_of(&twice).matches("hanni-restyle.css").count(), 1);
}

#[test]
fn explicit_font_is_embedded_and_registered() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("My Font.otf");
    std::fs::write(&path, b"OTTOfake-font").unwrap();
    let out = run(
        &book(),
        json!({"font":"Merriweather","font_path":path,"line_height":1.7}),
    );
    assert_consistent(&out);
    let files = read(&out);
    assert_eq!(files["OEBPS/fonts/hanni-embedded.otf"], b"OTTOfake-font");
    let sheet = text(&files, "OEBPS/hanni-restyle.css");
    assert!(sheet.contains(r#"src:url("fonts/hanni-embedded.otf")"#));
    assert!(sheet.contains(r#"font-family:"Hanni Embedded", "Merriweather""#));
    assert!(opf_of(&out).contains(r#"media-type="font/otf""#));

    let bad = dir.path().join("notes.txt");
    std::fs::write(&bad, b"not a font").unwrap();
    let err = apply(&book(), &json!({"font_path":bad}), &AtomicBool::new(false)).unwrap_err();
    assert!(matches!(err, Error::Invalid));
    let err = apply(
        &book(),
        &json!({"font_path":dir.path().join("missing.ttf")}),
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert!(matches!(err, Error::Io(_)));
}

#[test]
fn strip_fonts_removes_files_rules_and_manifest_entries() {
    let out = run(&book(), json!({"strip_fonts":true}));
    assert_consistent(&out);
    let files = read(&out);
    assert!(!files.contains_key("OEBPS/fonts/book.ttf"));
    assert!(!text(&files, "OEBPS/css/style.css").contains("font-face"));
    assert!(text(&files, "OEBPS/css/style.css").contains("body{background"));
    assert!(!opf_of(&out).contains("fonts/book.ttf"));
}

#[test]
fn font_obfuscation_is_kept_or_stripped_but_other_encryption_is_refused() {
    let encryption = |alg: &str| {
        format!(
            r#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData><enc:EncryptionMethod Algorithm="{alg}"/><enc:CipherData><enc:CipherReference URI="OEBPS/fonts/book.ttf"/></enc:CipherData></enc:EncryptedData></encryption>"#
        )
    };
    let mut with = files(OPF);
    with.push((
        "META-INF/encryption.xml",
        encryption("http://www.idpf.org/2008/embedding").into_bytes(),
    ));
    let data = archive(&with);
    let kept = run(&data, json!({"deduplicate":true,"style":"optimized"}));
    assert!(read(&kept).contains_key("META-INF/encryption.xml"));
    assert!(read(&kept).contains_key("OEBPS/fonts/book.ttf"));
    let stripped = run(&data, json!({"strip_fonts":true}));
    assert!(!read(&stripped).contains_key("META-INF/encryption.xml"));

    let mut drm = files(OPF);
    drm.push((
        "META-INF/encryption.xml",
        encryption("http://www.w3.org/2001/04/xmlenc#aes128-cbc").into_bytes(),
    ));
    let err = apply(
        &archive(&drm),
        &json!({"style":"optimized"}),
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert!(matches!(err, Error::Reader));
}

#[test]
fn images_are_resized_converted_and_every_reference_follows() {
    let out = run(
        &book(),
        json!({"width":100,"height":100,"image_format":"jpeg","quality":60}),
    );
    assert_consistent(&out);
    let files = read(&out);
    assert!(!files.contains_key("OEBPS/images/pic.png"));
    let jpeg = &files["OEBPS/images/pic.jpg"];
    let image = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg).unwrap();
    assert!(image.width() <= 100 && image.height() <= 100);
    assert_eq!(image.width(), 100);
    let chapter = text(&files, "OEBPS/text/ch1.xhtml");
    assert!(chapter.contains(r#"src="../images/pic.jpg""#));
    assert!(chapter.contains(r#"src='../images/copy.jpg'"#));
    assert!(chapter.contains("url(../images/pic.jpg)"));
    assert!(text(&files, "OEBPS/css/style.css").contains("url('../images/pic.jpg')"));
    let opf = opf_of(&out);
    assert!(
        opf.contains(r#"href="images/cover.jpg" media-type="image/jpeg" properties="cover-image""#)
    );
    assert!(!opf.contains(".png"));
    // Small images are never enlarged.
    let cover = image::load_from_memory(&files["OEBPS/images/cover.jpg"]).unwrap();
    assert_eq!((cover.width(), cover.height()), (67, 100));
}

#[test]
fn grayscale_and_contrast_change_pixels_and_keep_the_format() {
    let out = run(&book(), json!({"grayscale":true,"contrast":30}));
    assert_consistent(&out);
    let files = read(&out);
    let pixel = image::load_from_memory(&files["OEBPS/images/cover.png"])
        .unwrap()
        .to_rgb8();
    let p = pixel.get_pixel(5, 5);
    assert!(p[0] == p[1] && p[1] == p[2]);
    assert!(opf_of(&out).contains("images/cover.png"));
}

#[test]
fn deduplicate_merges_identical_resources_and_redirects_references() {
    let out = run(&book(), json!({"deduplicate":true}));
    assert_consistent(&out);
    let files = read(&out);
    assert!(files.contains_key("OEBPS/images/pic.png"));
    assert!(!files.contains_key("OEBPS/images/copy.png"));
    assert!(!opf_of(&out).contains("copy.png"));
    assert!(text(&files, "OEBPS/text/ch1.xhtml").contains(r#"src='../images/pic.png'"#));
}

#[test]
fn dropping_images_keeps_the_cover_unless_asked() {
    let out = run(&book(), json!({"keep_images":false}));
    assert_consistent(&out);
    let files = read(&out);
    let chapter = text(&files, "OEBPS/text/ch1.xhtml");
    assert_eq!(chapter.matches("<img").count(), 1);
    assert!(chapter.contains("cover.png"));
    assert!(chapter.contains("background:none"));
    assert!(!files.contains_key("OEBPS/images/pic.png"));
    assert!(files.contains_key("OEBPS/images/cover.png"));
    assert!(text(&files, "OEBPS/css/style.css").contains("background:none"));

    let out = run(&book(), json!({"keep_images":false,"keep_cover":false}));
    assert_consistent(&out);
    assert_eq!(
        text(&read(&out), "OEBPS/text/ch1.xhtml")
            .matches("<img")
            .count(),
        0
    );
    let opf = opf_of(&out);
    assert!(!opf.contains("cover-image") && !opf.contains(r#"name="cover""#));
}

#[test]
fn a_user_cover_replaces_the_existing_one_and_renames_references() {
    let dir = tempdir().unwrap();
    let jpeg = dir.path().join("new.jpg");
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(RgbImage::from_pixel(120, 180, Rgb([0, 90, 200])))
        .write_to(&mut bytes, ImageFormat::Jpeg)
        .unwrap();
    std::fs::write(&jpeg, bytes.get_ref()).unwrap();
    let out = run(&book(), json!({"cover_path":jpeg}));
    assert_consistent(&out);
    let files = read(&out);
    assert!(!files.contains_key("OEBPS/images/cover.png"));
    assert_eq!(files["OEBPS/images/cover.jpg"], *bytes.get_ref());
    let opf = opf_of(&out);
    assert!(
        opf.contains(r#"href="images/cover.jpg" media-type="image/jpeg" properties="cover-image""#)
    );
    assert!(text(&files, "OEBPS/text/ch1.xhtml").contains("../images/cover.jpg"));

    let junk = dir.path().join("junk.png");
    std::fs::write(&junk, b"not an image").unwrap();
    let err = apply(
        &book(),
        &json!({"cover_path":junk}),
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert!(matches!(err, Error::Invalid));
}

fn without_cover() -> Vec<u8> {
    let opf = OPF
        .replace(r#"    <meta name="cover" content="cover"/>
"#, "")
        .replace(r#"    <item id="cover" href="images/cover.png" media-type="image/png" properties="cover-image"/>
"#, "");
    let mut f = files(&opf);
    f.retain(|(n, _)| *n != "OEBPS/images/cover.png");
    let chapter = CHAPTER.replace(r#"<img src="../images/cover.png" alt="c"/>"#, "");
    for e in f.iter_mut() {
        if e.0 == "OEBPS/text/ch1.xhtml" {
            e.1 = chapter.clone().into_bytes();
        }
    }
    archive(&f)
}

#[test]
fn generated_cover_is_added_only_when_missing_and_is_deterministic() {
    let data = without_cover();
    let out = run(&data, json!({"generate_cover":true}));
    assert_consistent(&out);
    let files = read(&out);
    let cover = &files["OEBPS/images/hanni-cover.png"];
    let image = image::load_from_memory_with_format(cover, ImageFormat::Png).unwrap();
    assert_eq!((image.width(), image.height()), (800, 1200));
    let opf = opf_of(&out);
    assert!(opf.contains(r#"media-type="image/png" properties="cover-image""#));
    assert!(opf.contains(r#"<meta name="cover" content="hanni-cover-image"/>"#));
    assert!(run(&data, json!({"generate_cover":true})) == out);

    // A book that already has a cover keeps it.
    let kept = run(&book(), json!({"generate_cover":true}));
    assert!(kept == book(), "existing cover must leave the bytes alone");
    // "always" replaces it in place, "keep_cover":false regenerates it.
    for options in [
        json!({"generate_cover":"always"}),
        json!({"generate_cover":true,"keep_cover":false}),
    ] {
        let out = run(&book(), options);
        assert_consistent(&out);
        let files = read(&out);
        assert_ne!(
            files["OEBPS/images/cover.png"],
            read(&book())["OEBPS/images/cover.png"]
        );
        assert_eq!(
            image::load_from_memory(&files["OEBPS/images/cover.png"])
                .unwrap()
                .width(),
            800
        );
    }
    // Different titles get different covers.
    let other = run(
        &data,
        json!({"generate_cover":true,"metadata":{"title":"Another Book"}}),
    );
    assert_ne!(read(&other)["OEBPS/images/hanni-cover.png"], *cover);
}

#[test]
fn metadata_is_replaced_added_and_cleared_without_dangling_refinements() {
    let out = run(
        &book(),
        json!({"metadata":{
            "title":"New & <Title>","author":["Ana Ríos","Luis Gómez"],"language":"es-MX",
            "publisher":"Hanni Press","date":"2025-03-04","description":"A \"quoted\" text",
            "isbn":"978-0-306-40615-7","series":"Sea Saga","volume":2,"tags":["fiction","sea"]}}),
    );
    assert_consistent(&out);
    let opf = opf_of(&out);
    let doc = roxmltree::Document::parse(&opf).unwrap();
    let dc = |name: &str| -> Vec<String> {
        doc.descendants()
            .filter(|n| {
                n.tag_name().name() == name
                    && n.tag_name().namespace() == Some("http://purl.org/dc/elements/1.1/")
            })
            .map(|n| n.text().unwrap_or("").to_string())
            .collect()
    };
    assert_eq!(dc("title"), ["New & <Title>"]);
    assert_eq!(dc("creator"), ["Ana Ríos", "Luis Gómez"]);
    assert_eq!(dc("language"), ["es-MX"]);
    assert_eq!(dc("publisher"), ["Hanni Press"]);
    assert_eq!(dc("date"), ["2025-03-04"]);
    assert_eq!(dc("description"), ["A \"quoted\" text"]);
    assert_eq!(dc("subject"), ["fiction", "sea"]);
    let identifiers = dc("identifier");
    assert!(identifiers.contains(&"urn:uuid:1234".to_string()));
    assert!(identifiers.contains(&"urn:isbn:9780306406157".to_string()));
    assert!(
        !opf.contains("file-as"),
        "refinement of removed creator must go"
    );
    assert!(opf.contains(r#"property="belongs-to-collection" id="hanni-series">Sea Saga"#));
    assert!(opf.contains(r##"refines="#hanni-series" property="group-position">2<"##));
    assert!(opf.contains(r#"name="calibre:series_index" content="2""#));
    assert!(opf.contains("dcterms:modified"));

    // Series can be updated through the volume alone and cleared with null.
    let again = run(&out, json!({"metadata":{"volume":"3.5"}}));
    assert!(opf_of(&again).contains(">3.5<"));
    assert_eq!(opf_of(&again).matches("belongs-to-collection").count(), 1);
    let cleared = run(
        &again,
        json!({"metadata":{"series":null,"tags":[],"publisher":""}}),
    );
    let opf = opf_of(&cleared);
    assert!(
        !opf.contains("belongs-to-collection")
            && !opf.contains("calibre:")
            && !opf.contains("subject")
    );
    assert!(!opf.contains("Hanni Press"));
    assert_consistent(&cleared);
}

#[test]
fn invalid_options_are_rejected_before_any_work() {
    let data = book();
    let flag = AtomicBool::new(false);
    for options in [
        json!([]),
        json!({"style":"fancy"}),
        json!({"font":"Evil;} body{display:none"}),
        json!({"font_size":"900%"}),
        json!({"line_height":9}),
        json!({"color":"red;background:url(x)"}),
        json!({"align":"diagonal"}),
        json!({"quality":0}),
        json!({"quality":101}),
        json!({"width":4}),
        json!({"image_format":"bmp"}),
        json!({"margins":{"middle":"1em"}}),
        json!({"metadata":{"isbn":"123"}}),
        json!({"metadata":{"language":"not a language"}}),
        json!({"metadata":{"date":"yesterday"}}),
        json!({"metadata":{"title":null}}),
        json!({"metadata":{"volume":"2"}}),
        json!({"metadata":{"unknown":"x"}}),
        json!({"strip_fonts":"yes"}),
    ] {
        let result = apply(&data, &options, &flag);
        assert!(
            matches!(result, Err(Error::Invalid)),
            "{options}: {result:?}"
        );
    }
}

#[test]
fn unsafe_incomplete_and_fixed_layout_books_are_refused() {
    let flag = AtomicBool::new(false);
    let options = json!({"style":"optimized"});
    let mut slip = files(OPF);
    slip.push(("../evil.txt", b"x".to_vec()));
    assert!(matches!(
        apply(&archive(&slip), &options, &flag),
        Err(Error::Reader)
    ));
    let mut absolute = files(OPF);
    absolute.push(("/etc/passwd", b"x".to_vec()));
    assert!(matches!(
        apply(&archive(&absolute), &options, &flag),
        Err(Error::Reader)
    ));
    let mut no_mime = files(OPF);
    no_mime.remove(0);
    assert!(matches!(
        apply(&archive(&no_mime), &options, &flag),
        Err(Error::Reader)
    ));
    let fixed = OPF.replace(
        "</metadata>",
        r#"<meta property="rendition:layout">pre-paginated</meta></metadata>"#,
    );
    assert!(matches!(
        apply(&archive(&files(&fixed)), &options, &flag),
        Err(Error::Reader)
    ));
    assert!(matches!(
        apply(b"not a zip", &options, &flag),
        Err(Error::Reader)
    ));
    // Documents cannot make the tool read local files: hostile references are inert.
    let hostile = CHAPTER.replace("../images/pic.png", "file:///etc/passwd");
    let mut f = files(OPF);
    f[4].1 = hostile.into_bytes();
    let out = run(&archive(&f), json!({"width":50}));
    assert!(text(&read(&out), "OEBPS/text/ch1.xhtml").contains("file:///etc/passwd"));
}

#[test]
fn cancellation_returns_a_dedicated_error() {
    let stop = AtomicBool::new(true);
    let result = apply(&book(), &json!({"width":100}), &stop);
    assert!(matches!(result, Err(Error::Cancelled)));
}

#[test]
fn undecodable_images_are_kept_as_they_are() {
    let mut f = files(OPF);
    f[7].1 = b"\x89PNG broken".to_vec();
    let out = run(&archive(&f), json!({"width":50,"image_format":"webp"}));
    assert_consistent(&out);
    assert_eq!(read(&out)["OEBPS/images/pic.png"], b"\x89PNG broken");
    assert!(read(&out).contains_key("OEBPS/images/cover.webp"));
}
