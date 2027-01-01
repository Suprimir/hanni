//! Exercise both comic formats without installed books or RAR tools.
use hanni_desktop::catalog::{Catalog, Error, ImportOutcome, fixed, reading::Images};
use image::{ImageFormat, Rgba, RgbaImage};
use rars::{ArchiveVersion, Builder};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Cursor, Read, Write},
    process::{Command, Stdio},
};
use zip::{ZipWriter, write::SimpleFileOptions};
fn cover(color: [u8; 4]) -> Vec<u8> {
    let mut dest = Cursor::new(Vec::new());
    RgbaImage::from_pixel(80, 120, Rgba(color))
        .write_to(&mut dest, ImageFormat::Png)
        .unwrap();
    dest.into_inner()
}
fn pages() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("issue/10.png",cover([0,0,255,255])),
        ("issue/2.png",cover([0,255,0,255])),
        ("issue/1.png",cover([255,0,0,255])),
        ("ComicInfo.xml",b"<ComicInfo><Title>The Crossing</Title><Writer>R. Hill</Writer><Manga>YesAndRightToLeft</Manga></ComicInfo>".to_vec()),
    ]
}
fn cbz(files: Vec<(&str, Vec<u8>)>) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Solid archives need every file before the one that is read.
fn cbr(version: ArchiveVersion, is_solid: bool, files: Vec<(&str, Vec<u8>)>) -> Vec<u8> {
    let mut rar = Builder::new(version).solid(is_solid).store(!is_solid);
    for (name, bytes) in files {
        rar.add_bytes(name.as_bytes().to_vec(), bytes, None, None)
            .unwrap();
    }
    rar.to_bytes().unwrap()
}
#[test]
fn archives_keep_natural_order_metadata_and_originals() {
    for (ext, bytes) in [
        ("cbz", cbz(pages())),
        ("cbr", cbr(ArchiveVersion::Rar29, false, pages())),
        ("cbr", cbr(ArchiveVersion::Rar29, true, pages())),
        ("cbr", cbr(ArchiveVersion::Rar50, false, pages())),
        ("cbr", cbr(ArchiveVersion::Rar50, true, pages())),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join(format!("issue.{}", ext.to_uppercase()));
        fs::write(&src, &bytes).unwrap();
        let root = dir.path().join("library");
        let mut db = Catalog::open(&root).unwrap();
        let mut plan = db.plan_import(&src).unwrap();
        let cached = plan.take_cover().unwrap();
        assert_eq!(cached.get_pixel(20, 20)[0], 255);
        assert_eq!(plan.metadata().title, "The Crossing");
        assert_eq!(plan.metadata().author.as_deref(), Some("R. Hill"));
        let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
            panic!()
        };
        let mut duplicate = db.plan_import(&src).unwrap();
        assert_eq!(duplicate.duplicate_id(), Some(id.as_str()));
        assert!(duplicate.take_cover().is_none());
        assert_eq!(db.library_books().unwrap()[0].format, ext);
        let book = db.open_reader(&id, None).unwrap();
        let Images::Fixed(doc) = &book.images else {
            panic!()
        };
        assert!(doc.comic && doc.rtl);
        let mut q = json!({"op":"layout","section":2,"w":320,"h":240,"style":[1,1,100,0,0,0]});
        let layout = db.layout(&book).unwrap();
        let Images::Fixed(view) = &layout.book else {
            panic!()
        };
        let (frame, pixels) = view.comic_frame(&q).unwrap();
        assert_eq!(frame["section"], 2);
        assert_eq!(pixels[(120 * 320 + 160) * 4 + 2], 255);
        let thumbs = doc.thumbs(0).unwrap();
        q["section"] = json!(0);
        let (frame, pixels) = view.comic_frame(&q).unwrap();
        assert_eq!(frame["section"], 0);
        assert_eq!(pixels[(120 * 320 + 160) * 4], 255);
        assert_eq!(thumbs.len(), 3);
        for (i, thumb) in thumbs.iter().enumerate() {
            assert_eq!(thumb.get_pixel(10, 10)[i], 255)
        }
        assert_eq!(
            fixed::cover(bytes.as_slice(), &src)
                .unwrap()
                .get_pixel(20, 20)[0],
            255
        );
        assert_eq!(layout.location[6], 1);
        let saved = [1, 1_000_250_000, 1, 0, 150, -90, 0, 1, 0, 0];
        db.save_layout(&layout.key, saved).unwrap();
        drop(db);
        let db = Catalog::open(&root).unwrap();
        assert_eq!(
            db.layout(&db.open_reader(&id, None).unwrap())
                .unwrap()
                .location,
            saved
        );
        let receipt = db
            .export_file(&id, None, dir.path(), "Copy", |_| true)
            .unwrap();
        assert_eq!(receipt.path.extension().unwrap(), ext);
        assert_eq!(fs::read(receipt.path).unwrap(), bytes);
        let stored = db.verified_path(&id).unwrap();
        let mut changed = bytes.clone();
        changed[0] ^= 1;
        fs::write(&stored, changed).unwrap();
        assert!(matches!(db.open_reader(&id, None), Err(Error::Damaged)));
        assert!(view.comic_frame(&q).is_ok());
        fs::write(stored, b"damage").unwrap();
        assert!(matches!(db.open_reader(&id, None), Err(Error::Damaged)));
        assert_eq!(fs::read(src).unwrap(), bytes);
    }
}
#[test]
fn continuous_comics_keep_the_page_visible_across_mode_changes() {
    for (ext, data) in [
        ("cbz", cbz(pages())),
        ("cbr", cbr(ArchiveVersion::Rar50, false, pages())),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("strip.{ext}"));
        fs::write(&path, data).unwrap();
        let mut db = Catalog::open(&dir.path().join("library")).unwrap();
        let plan = db.plan_import(&path).unwrap();
        let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
            panic!()
        };
        let Images::Fixed(doc) = db.open_reader(&id, None).unwrap().images else {
            panic!()
        };
        // Each 80x120 page fills 480 rows at this width.
        let mut q = json!({"op":"layout","section":1,"w":320,"h":240,"style":[1,1,100,0,0,0]});
        for (mode, delta, top) in [
            (1, 0, 480),
            (0, 0, 480),
            (0, 180, 660),
            (0, 240, 900),
            (0, 180, 1080),
            (0, -420, 660),
            (1, 0, 480),
            (0, 0, 480),
        ] {
            q["style"][1] = json!(mode);
            q["op"] = json!(if delta == 0 { "layout" } else { "scroll" });
            q["delta"] = json!(delta);
            let (info, pixels) = doc.comic_frame(&q).unwrap();
            // Fitted pages have margins. Continuous mode must fill every row.
            let rows = if mode == 1 { 6..234 } else { 0..240 };
            for y in rows {
                let mut expected = [0, 0, 0, 255];
                expected[(top + y) / 480] = 255;
                let i = (y * 320 + 160) * 4;
                assert_eq!(&pixels[i..i + 4], &expected, "{ext} {q} row {y}");
            }
            q["section"] = info["section"].clone();
            q["anchor"] = info["anchor"].clone();
        }
    }
}

#[test]
fn cover_spreads_and_vertical_seams() {
    let mut child = Command::new(fixed::helper(true).unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let data = cbz(pages());
    input.write_all(&(data.len() as u32).to_be_bytes()).unwrap();
    input.write_all(&data).unwrap();
    let mut paint = |q: Value| {
        writeln!(input, "{q}").unwrap();
        let mut size = [0u8; 4];
        output.read_exact(&mut size).unwrap();
        let mut report = vec![0; u32::from_be_bytes(size) as usize];
        output.read_exact(&mut report).unwrap();
        let mut pixels = RgbaImage::new(320, 240);
        output.read_exact(&mut pixels).unwrap();
        (serde_json::from_slice::<Value>(&report).unwrap(), pixels)
    };
    let mut q = json!({"op":"layout","section":0,"w":320,"h":240,"style":[1,1,100,0,0,1]});
    let (_, single) = paint(q.clone());
    assert_eq!(single.get_pixel(158, 100)[0], 255);
    q["section"] = json!(1);
    let (_, spread) = paint(q.clone());
    assert_eq!(spread.get_pixel(80, 120)[1], 255);
    assert_eq!(spread.get_pixel(240, 120)[2], 255);
    q["style"][4] = json!(1);
    let (_, rtl) = paint(q.clone());
    assert_eq!(rtl.get_pixel(80, 120)[2], 255);
    assert_eq!(rtl.get_pixel(240, 120)[1], 255);
    q["style"][1] = json!(0);
    q["op"] = json!("scroll");
    q["delta"] = json!(240);
    let (edge, _) = paint(q.clone());
    assert_eq!(edge["bottom"], false);
    q["delta"] = json!(360);
    let (info, strip) = paint(q.clone());
    assert_eq!(strip.get_pixel(160, 119)[1], 255);
    assert_eq!(strip.get_pixel(160, 120)[2], 255);
    assert_eq!(info["anchor"], 1_000_750_000);
    q["anchor"] = info["anchor"].clone();
    q["delta"] = json!(240);
    let (info, _) = paint(q);
    assert_eq!(info["section"], 2);
    assert_eq!(info["anchor"], 1_000_250_000);
    drop(input);
    assert!(child.wait().unwrap().success());
}
#[test]
fn cbz_hash_distinguishes_same_size_changes_during_and_after_review() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.cbz");
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let first = cbz(pages());
    let mut other = first.clone();
    // Change a page name in both the local and central headers.
    for pos in 0..other.len() - 11 {
        if other[pos..].starts_with(b"issue/1.png") {
            other[pos + 6] = b'3';
        }
    }
    fs::write(&path, &first).unwrap();
    let plan = db.plan_import(&path).unwrap();
    fs::write(&path, &other).unwrap();
    assert!(matches!(db.commit_import(plan), Err(Error::Conflict)));
    let plan = db.plan_import(&path).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!()
    };
    fs::write(&path, &first).unwrap();
    assert_eq!(fs::read(db.verified_path(&id).unwrap()).unwrap(), other);
    assert!(db.plan_import(&path).unwrap().duplicate_id().is_none());
}

#[test]
fn a_broken_page_does_not_prevent_the_next_page_from_rendering() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken-page.cbz");
    let mut files = pages();
    // Valid dimensions, corrupt compressed pixels on page 2.
    let png = &mut files[1].1;
    let data = png.windows(4).position(|s| s == b"IDAT").unwrap() + 4;
    png[data] ^= 0xff;
    fs::write(&path, cbz(files)).unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let plan = db.plan_import(&path).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!()
    };
    let Images::Fixed(doc) = db.open_reader(&id, None).unwrap().images else {
        panic!()
    };
    let turn = |i: usize| {
        doc.comic_frame(&json!({
            "op":"start", "section":i, "w":320, "h":240, "style":[1,1,100,0,0,0]
        }))
    };
    // At 160 px wide the first page fills exactly 240 px. Page 2 must
    // only be decoded once the viewport actually crosses the seam.
    let strip = |height| {
        doc.comic_frame(&json!({
            "op":"start","section":0,"w":160,"h":height,"style":[1,0,100,0,0,0]
        }))
    };
    assert_eq!(strip(240).unwrap().0["bottom"], false);
    assert!(strip(241).is_err());
    assert_eq!(turn(0).unwrap().0["section"], 0);
    assert!(turn(1).is_err());
    assert_eq!(turn(2).unwrap().0["section"], 2);
    assert!(turn(1).is_err());
    fs::write(db.verified_path(&id).unwrap(), b"changed").unwrap();
    assert!(matches!(turn(0), Err(Error::Damaged)));
}

#[test]
fn oversized_archives_are_rejected_before_reading_the_payload() {
    let dir = tempfile::tempdir().unwrap();
    for (ext, signature, limit) in [
        ("cbz", &b"PK\x03\x04"[..], 1_u64 << 30),
        ("cbr", &b"Rar!\x1a\x07"[..], 256 << 20),
        ("pdf", &b"%PDF-"[..], 256 << 20),
    ] {
        let path = dir.path().join(format!("large.{ext}"));
        let mut file = fs::File::create_new(&path).unwrap();
        file.write_all(signature).unwrap();
        file.set_len(limit + 1).unwrap();
        let error = fixed::file_cover(&path).unwrap_err();
        assert!(matches!(
            (ext, error),
            ("pdf", Error::Pdf) | ("cbz" | "cbr", Error::Comic)
        ));
    }
}

#[test]
fn pages_open_by_their_content_and_convert_with_it() {
    let mut files = pages();
    // Photographs saved with the wrong extension are common.
    files[0].0 = "issue/10.jpg";
    files[1].0 = "issue/2.webp";
    for (ext, bytes) in [
        ("cbz", cbz(files.clone())),
        ("cbr", cbr(ArchiveVersion::Rar50, true, files)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("mixed.{ext}"));
        fs::write(&path, &bytes).unwrap();
        assert_eq!(fixed::file_cover(&path).unwrap().get_pixel(20, 20)[0], 255);
        let (pixels, count) =
            hanni_desktop::catalog::proof::page(&bytes, ext, 1, 320, 240).unwrap();
        assert_eq!(count, 3);
        assert_eq!(pixels[(120 * 320 + 160) * 4 + 1], 255);
        let never = std::sync::atomic::AtomicBool::new(false);
        let copy = hanni_desktop::catalog::plates::convert(&bytes, ext, "cbz", &json!({}), &never)
            .unwrap();
        let (pixels, count) =
            hanni_desktop::catalog::proof::page(&copy, "cbz", 2, 320, 240).unwrap();
        assert_eq!(count, 3);
        assert_eq!(pixels[(120 * 320 + 160) * 4 + 2], 255);
    }
}

#[test]
#[ignore = "set HANNI_LARGE_CBZ to a local CBZ larger than 256 MiB"]
fn large_cbz_round_trip() {
    let src = std::path::PathBuf::from(std::env::var_os("HANNI_LARGE_CBZ").unwrap());
    let file = fs::File::open(&src).unwrap();
    assert!(file.metadata().unwrap().len() > 256 << 20);
    fixed::file_cover(&src).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut db = Catalog::open(dir.path()).unwrap();
    let plan = db.plan_import(&src).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!()
    };
    let book = db.open_reader(&id, None).unwrap();
    let Images::Fixed(doc) = &book.images else {
        panic!()
    };
    for i in 0..doc.pages.min(24) {
        let (frame, _) = doc
            .comic_frame(&json!({
                "op":"start","section":i,"w":1680,"h":1000,"style":[1,1,100,0,0,0]
            }))
            .unwrap();
        assert_eq!(frame["section"], i);
    }
    let last = doc.pages - 1;
    assert_eq!(doc.thumbs(last).unwrap().len(), 1);
    let (frame, pixels) = doc
        .comic_frame(&json!({
            "op":"layout","section":last,"w":400,"h":600,"style":[0,1,100,0,0,0]
        }))
        .unwrap();
    assert_eq!(frame["section"], last);
    assert_eq!(frame["count"], doc.pages);
    assert_eq!(pixels.len(), 400 * 600 * 4);
    eprintln!(
        "Verified {} pages ({} bytes)",
        doc.pages,
        file.metadata().unwrap().len()
    );
    drop(book);
    let data = fs::read(&src).unwrap();
    let (_, count) = hanni_desktop::catalog::proof::page(&data, "cbz", last, 400, 600).unwrap();
    let report = hanni_desktop::catalog::quality::inspect(&data, "cbz").unwrap();
    assert_eq!(report.images, count);
}

#[test]
fn reject_empty_corrupt_wrong_container_and_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalog::open(&dir.path().join("library")).unwrap();
    for (name, bytes) in [
        ("fake.cbr", cbz(pages())),
        ("broken.cbr", b"Rar!\x1a\x07\x00".to_vec()),
        ("empty.cbz", cbz(vec![("info.txt", b"empty".to_vec())])),
        ("fake.cbz", cbz(vec![("image.jpg", b"text".to_vec())])),
        ("bad.cbz", cbz(vec![("../image.png", cover([0; 4]))])),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        assert!(matches!(db.plan_import(&path), Err(Error::Comic)), "{name}");
    }
    assert!(db.library_books().unwrap().is_empty());
}

#[test]
#[ignore = "set HANNI_OCR_CBZ to a local comic; prints the text of a few pages"]
fn read_a_local_comic() {
    let src = std::path::PathBuf::from(std::env::var_os("HANNI_OCR_CBZ").unwrap());
    let languages = std::env::var("HANNI_OCR_LANGUAGES").unwrap_or("eng".into());
    let dir = tempfile::tempdir().unwrap();
    let mut db = Catalog::open(dir.path()).unwrap();
    let plan = db.plan_import(&src).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!()
    };
    let Images::Fixed(doc) = db.open_reader(&id, None).unwrap().images else {
        panic!()
    };
    for page in std::iter::once(5).chain((1..8).map(|i| doc.pages * i / 8)) {
        let start = std::time::Instant::now();
        let count = doc
            .recognize(page, &languages, &std::sync::atomic::AtomicBool::new(false))
            .unwrap();
        let time = start.elapsed();
        let q = json!({"op":"layout","section":page,"w":1000,"h":1400,"style":[0,1,100,0,0,0]});
        let (info, _) = doc.comic_frame(&q).unwrap();
        assert_eq!(doc.text_outlines().len(), count);
        eprintln!("## Page {} · {time:.1?}", page + 1);
        if count > 0 {
            eprintln!("{}", info["text"].as_str().unwrap());
        }
    }
}
