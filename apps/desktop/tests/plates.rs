//! End-to-end PDF, comic, folder, EPUB and TXT conversion through the production helpers.
#![cfg(target_os = "linux")]
use hanni_desktop::catalog::{Error, fixed, plates};
use image::{ImageFormat, Rgb, RgbImage};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    fs,
    io::{Cursor, Read, Write},
    process::Command,
    sync::atomic::AtomicBool,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

fn ready() -> bool {
    option_env!("HANNI_PDF_BUILD").is_some() && option_env!("HANNI_COMIC_BUILD").is_some()
}

fn run(data: &[u8], from: &str, to: &str, options: Value) -> Result<Vec<u8>, Error> {
    plates::convert(data, from, to, &options, &AtomicBool::new(false))
}

fn png(w: u32, h: u32, color: [u8; 3]) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    RgbImage::from_pixel(w, h, Rgb(color))
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn png_with(w: u32, h: u32, paint: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut img = RgbImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels_mut() {
        *p = Rgb(paint(x, y));
    }
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

fn cbz(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn entries(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut zip = ZipArchive::new(Cursor::new(zip)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            (f.name().unwrap().into_owned(), data)
        })
        .collect()
}

fn pages(zip: &[u8]) -> Vec<(String, image::DynamicImage)> {
    entries(zip)
        .into_iter()
        .filter(|(n, _)| !n.ends_with(".xml"))
        .map(|(n, d)| (n, image::load_from_memory(&d).unwrap()))
        .collect()
}

fn comic_info(zip: &[u8]) -> String {
    let e = entries(zip);
    String::from_utf8(
        e.iter()
            .find(|(n, _)| n == "ComicInfo.xml")
            .unwrap()
            .1
            .clone(),
    )
    .unwrap()
}

fn pdf(contents: &[String]) -> Vec<u8> {
    let n = contents.len();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!(
            "<< /Type /Pages /Count {n} /Kids [{}] >>",
            (0..n).fold(String::new(), |mut s, i| {
                let _ = write!(s, "{} 0 R ", 4 + 2 * i);
                s
            })
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for (i, c) in contents.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F 3 0 R >> >> /Contents {} 0 R >>",
            5 + 2 * i
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()));
    }
    objects.push("<< /Title (Fixture) /Author (A. Writer) >>".into());
    let info = objects.len();
    let mut doc = String::from("%PDF-1.4\n");
    let mut xref = String::new();
    for (i, o) in objects.iter().enumerate() {
        let _ = writeln!(xref, "{:010} 00000 n ", doc.len());
        let _ = writeln!(doc, "{} 0 obj\n{o}\nendobj", i + 1);
    }
    let start = doc.len();
    let _ = write!(
        doc,
        "xref\n0 {}\n0000000000 65535 f \n{xref}trailer\n<< /Size {} /Root 1 0 R /Info {info} 0 R >>\nstartxref\n{start}\n%%EOF",
        info + 1,
        info + 1
    );
    doc.into_bytes()
}

fn line(x: i32, y: i32, text: &str) -> String {
    format!("BT /F 12 Tf {x} {y} Td ({text}) Tj ET\n")
}

/// Three pages with a running header and footer and two columns with a hyphenated word.
fn articles() -> Vec<u8> {
    let pages: Vec<String> = (1..=3)
        .map(|n| {
            let mut c = line(72, 750, "Journal of Tests");
            c += &line(72, 30, &format!("Page {n}"));
            c += &line(
                72,
                650,
                &format!("Left column {n} begins with the quick brown fox"),
            );
            c += &line(72, 634, "and keeps running with co-");
            c += &line(72, 618, "operative friends until the end.");
            c += &line(330, 650, &format!("Right column {n} starts here and"));
            c += &line(330, 634, "continues with more words below.");
            c
        })
        .collect();
    pdf(&pages)
}

#[test]
fn pdf_preview_renders_the_requested_page_and_reports_the_total() {
    use hanni_desktop::catalog::proof::page;
    if fixed::helper(false).is_none() {
        return;
    }
    let data = pdf(&[
        "1 0 0 rg 0 0 612 792 re f".into(),
        "0 0 1 rg 0 0 612 792 re f".into(),
    ]);
    for (index, color) in [[255, 0, 0, 255], [0, 0, 255, 255]].iter().enumerate() {
        let (rgba, total) = page(&data, "pdf", index, 450, 600).unwrap();
        assert_eq!(total, 2);
        assert_eq!(rgba.len(), 450 * 600 * 4);
        let center = (300 * 450 + 225) * 4;
        assert_eq!(&rgba[center..center + 4], color);
    }
    assert!(page(&data, "pdf", 2, 450, 600).is_none());
}

#[test]
fn pdf_text_reads_columns_and_removes_repeated_headers() {
    if !ready() {
        return;
    }
    let text = String::from_utf8(run(&articles(), "pdf", "txt", Value::Null).unwrap()).unwrap();
    assert!(
        !text.contains("Journal of Tests") && !text.contains("Page 2"),
        "{text}"
    );
    assert!(
        text.contains("cooperative friends until the end."),
        "{text}"
    );
    let at = |s: &str| {
        text.find(s)
            .unwrap_or_else(|| panic!("{s} missing in {text}"))
    };
    assert!(
        at("Left column 1") < at("until the end.") && at("until the end.") < at("Right column 1")
    );
    assert!(at("Right column 1") < at("Left column 2"), "{text}");
    assert!(text.ends_with('\n') && !text.contains("  "));
}

#[test]
fn scanned_pdf_needs_ocr_and_reports_missing_engine() {
    if !ready() {
        return;
    }
    let scan = run(
        &cbz(&[("1.png", png(300, 400, [255; 3]))]),
        "cbz",
        "pdf",
        Value::Null,
    )
    .unwrap();
    assert!(matches!(
        run(&scan, "pdf", "txt", Value::Null),
        Err(Error::Text)
    ));
    // A language pack that cannot exist fails before any page work.
    let err = run(
        &scan,
        "pdf",
        "txt",
        json!({"ocr": true, "ocr_language": "zzz"}),
    )
    .unwrap_err();
    assert!(matches!(err, Error::Ocr(message) if message.contains("not installed")));
}

#[test]
fn scanned_pdf_is_recognized_when_tesseract_is_installed() {
    if !ready() {
        return;
    }
    let langs = Command::new("tesseract").arg("--list-langs").output();
    let Some(lang) = langs.ok().and_then(|o| {
        let out = String::from_utf8_lossy(&o.stdout).into_owned();
        ["eng", "spa", "afr"]
            .into_iter()
            .find(|l| out.lines().any(|x| x.trim() == *l))
            .map(String::from)
    }) else {
        return;
    };
    // Rasterize real text, then wrap the pictures in an image-only PDF: no digital text remains.
    let pictures = run(
        &articles(),
        "pdf",
        "cbz",
        json!({"width": 1700, "height": 2200}),
    )
    .unwrap();
    let scan = run(&pictures, "cbz", "pdf", Value::Null).unwrap();
    assert!(matches!(
        run(&scan, "pdf", "txt", Value::Null),
        Err(Error::Text)
    ));
    let text = run(
        &scan,
        "pdf",
        "txt",
        json!({"ocr": true, "ocr_language": lang}),
    )
    .unwrap();
    let text = String::from_utf8(text).unwrap().to_lowercase();
    assert!(
        text.contains("brown fox and keeps") && text.contains("more words below"),
        "{text}"
    );
    assert!(!text.contains("journal of tests"), "{text}");
}

#[test]
fn comic_text_is_selected_highlighted_and_kept_outside_the_archive() {
    use hanni_desktop::{
        addons::Inventory,
        catalog::{Catalog, ImportOutcome, notebook::Mark, reading::Images},
    };
    let info = Inventory::scan();
    let Some(lang) = ["eng", "spa", "afr"]
        .into_iter()
        .find(|l| info.version.is_some() && info.available(l))
    else {
        return;
    };
    if !ready() {
        return;
    }
    let pictures = run(
        &articles(),
        "pdf",
        "cbz",
        json!({"width": 1700, "height": 2200}),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("comic.cbz");
    fs::write(&source, &pictures).unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let plan = db.plan_import(&source).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!()
    };
    let open = |db: &Catalog| {
        let book = db.open_reader(&id, None).unwrap();
        let key = db.layout(&book).unwrap().key;
        let Images::Fixed(doc) = book.images else {
            panic!()
        };
        (doc, key)
    };
    let (doc, key) = open(&db);
    let mut q = json!({"op":"layout","section":1,"w":850,"h":1100,"style":[0,1,100,0,0,0]});
    assert_eq!(doc.comic_frame(&q).unwrap().0["recognized"], false);
    assert!(doc.text_outlines().is_empty());
    assert!(matches!(
        doc.recognize(1, lang, &AtomicBool::new(true)),
        Err(Error::Cancelled)
    ));
    assert!(!root.join("text").exists());
    doc.recognize(1, lang, &AtomicBool::new(false)).unwrap();

    let (info, plain) = doc.comic_frame(&q).unwrap();
    assert_eq!(info["recognized"], true);
    assert!(info["text"].as_str().unwrap().contains("brown fox"));
    // Take the first word of the left column, then the whole text around it.
    let [x, y, _, _] = *doc
        .text_outlines()
        .iter()
        .filter(|a| a[1] > 100. && a[1] < 300.)
        .min_by(|a, b| a[0].total_cmp(&b[0]))
        .unwrap();
    q["op"] = json!("preview");
    q["pick"] = json!([x + 4., y + 4., x + 5., y + 4.]);
    let (word, none) = doc.comic_frame(&q).unwrap();
    assert!(none.is_empty());
    assert_eq!(word["selection"][2], "Left");
    q["op"] = json!("select");
    q["pick"] = json!([x + 4., y + 4., x + 4., y + 4.]);
    let (whole, _) = doc.comic_frame(&q).unwrap();
    let quote = whole["selection"][2].as_str().unwrap().to_owned();
    assert!(quote.contains("friends until the end"), "{quote}");

    let mark = Mark {
        section: 1,
        start: whole["selection"][0].as_i64().unwrap() as i32,
        end: whole["selection"][1].as_i64().unwrap() as i32,
        quote,
        note: "Remember".into(),
        color: 2,
        area: serde_json::from_value(whole["area"].clone()).unwrap(),
    };
    let mut notebook = db.notebook(&key).unwrap();
    notebook.marks.push(mark.clone());
    db.save_notebook(&key, &notebook).unwrap();
    drop(doc);
    drop(db);

    // Text and notes return with the library; the archive never changes.
    let db = Catalog::open(&root).unwrap();
    let (doc, key) = open(&db);
    let mark = &db.notebook(&key).unwrap().marks[0];
    assert_eq!(mark.note, "Remember");
    q["op"] = json!("layout");
    q["marks"] = json!([[mark.start, mark.end, mark.color, mark.section, mark.area]]);
    let (info, tinted) = doc.comic_frame(&q).unwrap();
    assert_eq!(info["recognized"], true);
    assert_eq!(info["visible"][0][0], mark.start);
    assert_ne!(plain, tinted);

    // Searching covers what was read; the rest of the book is read on request.
    let found = doc.find_text("brown fox");
    assert!(found.total > 0);
    assert_eq!(found.skipped, doc.pages - 1);
    let hit = &found.hits[0];
    assert_eq!((hit.section, hit.quote.as_str()), (1, "brown fox"));
    q["marks"] = json!([[hit.start, hit.end, 5, hit.section, hit.area]]);
    let (info, flashed) = doc.comic_frame(&q).unwrap();
    assert_eq!(info["visible"], json!([]));
    assert_ne!(plain, flashed);

    let stop = AtomicBool::new(false);
    let mut read = Vec::new();
    let stopped = doc.recognize_all(1, lang, &stop, |page, done| {
        if let Some(page) = page {
            read.push((page, done));
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });
    if doc.pages > 2 {
        assert!(matches!(stopped, Err(Error::Cancelled)));
        assert_eq!(read, [(2, 2)]);
    }
    let mut steps = Vec::new();
    let failed = doc
        .recognize_all(1, lang, &AtomicBool::new(false), |page, done| {
            steps.push((page, done))
        })
        .unwrap();
    assert_eq!(failed, 0);
    assert_eq!(steps[0], (None, 1 + read.len()));
    assert_eq!(steps.last().unwrap().1, doc.pages);
    assert!(steps.iter().all(|s| s.0 != Some(1)));
    assert_eq!(doc.find_text("brown fox").skipped, 0);

    // A correction is searchable at once and survives reading the page again.
    let area = &hit.area;
    assert_eq!(doc.correctable_text(1, area), "brown fox");
    doc.correct_text(1, area, "crimson fox").unwrap();
    assert_eq!(doc.marked_text(1, area), "crimson fox");
    doc.recognize(1, lang, &AtomicBool::new(false)).unwrap();
    assert_eq!(doc.marked_text(1, area), "crimson fox");
    let fixed = doc.find_text("crimson fox");
    assert_eq!((fixed.total, fixed.hits[0].section), (1, 1));
    assert_eq!(fixed.hits[0].start, hit.start);
    assert!(doc.correct_text(doc.pages, area, "x").is_err());
    assert_eq!(fs::read(db.verified_path(&id).unwrap()).unwrap(), pictures);
}

#[test]
fn comic_to_comic_keeps_originals_and_direction() {
    if !ready() {
        return;
    }
    let (a, b, c) = (
        png(40, 60, [255, 0, 0]),
        png(40, 60, [0, 255, 0]),
        png(40, 60, [0, 0, 255]),
    );
    let info =
        b"<ComicInfo><Title>Source</Title><Manga>YesAndRightToLeft</Manga></ComicInfo>".to_vec();
    let src = cbz(&[
        ("ch/10.png", c.clone()),
        ("ch/2.png", b.clone()),
        ("ch/1.png", a.clone()),
        ("ComicInfo.xml", info),
    ]);
    let out = run(&src, "cbz", "cbz", Value::Null).unwrap();
    let e = entries(&out);
    assert_eq!(
        e.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(),
        ["0001.png", "0002.png", "0003.png", "ComicInfo.xml"]
    );
    assert_eq!((&e[0].1, &e[1].1, &e[2].1), (&a, &b, &c));
    let info = comic_info(&out);
    assert!(
        info.contains("<Title>Source</Title>") && info.contains("YesAndRightToLeft"),
        "{info}"
    );
    let info = comic_info(
        &run(
            &src,
            "cbz",
            "cbz",
            json!({"rtl": false, "title": "Mine", "author": "Me"}),
        )
        .unwrap(),
    );
    assert!(
        info.contains("<Manga>No</Manga>")
            && info.contains("<Title>Mine</Title>")
            && info.contains("<Writer>Me</Writer>")
    );
}

#[test]
fn adaptation_options_change_pixels() {
    if !ready() {
        return;
    }
    let photo = png_with(400, 600, |x, y| {
        [(x * 255 / 400) as u8, (y * 255 / 600) as u8, 90]
    });
    let src = cbz(&[("1.png", photo)]);
    let first = |opts: Value| pages(&run(&src, "cbz", "cbz", opts).unwrap()).remove(0).1;

    let compressed = run(&src, "cbz", "cbz", json!({"quality": 20})).unwrap();
    assert!(pages(&compressed)[0].0.ends_with(".jpg"));
    assert_ne!(first(json!({"quality":20})), first(json!({"quality":95})));
    let small = first(json!({"width": 100, "height": 100}));
    assert_eq!((small.width(), small.height()), (67, 100));
    let gray = first(json!({"grayscale": true})).to_rgb8();
    assert!(
        gray.pixels()
            .all(|p| p[0].abs_diff(p[1]) < 3 && p[1].abs_diff(p[2]) < 3)
    );
    let plain = first(json!({})).to_luma8().get_pixel(100, 100).0[0];
    let bright = first(json!({"gamma": 2.0}))
        .to_luma8()
        .get_pixel(100, 100)
        .0[0];
    assert!(bright > plain + 10, "{bright} {plain}");
    let flat = first(json!({"contrast": 0.3})).to_luma8();
    let (lo, hi) = flat
        .pixels()
        .fold((255, 0), |(l, h), p| (l.min(p.0[0]), h.max(p.0[0])));
    assert!(hi - lo < 100, "{lo} {hi}");

    let big = png_with(300, 300, |x, y| {
        [(x * 7 + y * 3) as u8, (x ^ y) as u8, (x * y) as u8]
    });
    let src = cbz(&[("1.png", big)]);
    let size = |q: u32| {
        run(&src, "cbz", "cbz", json!({"quality": q, "width": 299}))
            .unwrap()
            .len()
    };
    assert!(size(10) < size(95));

    let dithered = pages(&run(&src, "cbz", "cbz", json!({"dither": 4})).unwrap());
    let mut levels: Vec<u8> = dithered[0].1.to_luma8().pixels().map(|p| p.0[0]).collect();
    levels.sort_unstable();
    levels.dedup();
    assert!(levels.len() <= 4 && levels.len() >= 2, "{levels:?}");
}

#[test]
fn crop_split_and_webtoon() {
    if !ready() {
        return;
    }
    let framed = png_with(300, 400, |x, y| {
        if (100..200).contains(&x) && (150..250).contains(&y) {
            [0; 3]
        } else {
            [255; 3]
        }
    });
    let out = pages(
        &run(
            &cbz(&[("1.png", framed)]),
            "cbz",
            "cbz",
            json!({"crop": true}),
        )
        .unwrap(),
    );
    assert!(
        out[0].1.width() < 140 && out[0].1.height() < 140,
        "{}x{}",
        out[0].1.width(),
        out[0].1.height()
    );

    let spread = png_with(
        400,
        200,
        |x, _| if x < 200 { [255, 0, 0] } else { [0, 0, 255] },
    );
    let src = cbz(&[("1.png", spread)]);
    let red = |img: &image::DynamicImage| img.to_rgb8().get_pixel(50, 100)[0] > 150;
    let ltr = pages(&run(&src, "cbz", "cbz", json!({"split": true})).unwrap());
    assert_eq!(ltr.len(), 2);
    assert!(red(&ltr[0].1) && !red(&ltr[1].1));
    let rtl = pages(&run(&src, "cbz", "cbz", json!({"split": true, "rtl": true})).unwrap());
    assert!(!red(&rtl[0].1) && red(&rtl[1].1));

    let strip = |c: [u8; 3]| {
        png_with(100, 300, move |x, y| {
            if (120..180).contains(&y) {
                [255; 3]
            } else {
                [c[0] / 2 + x as u8; 3]
            }
        })
    };
    let src = cbz(&[
        ("1.png", strip([0; 3])),
        ("2.png", strip([40; 3])),
        ("3.png", strip([80; 3])),
    ]);
    let out = pages(
        &run(
            &src,
            "cbz",
            "cbz",
            json!({"webtoon": true, "width": 100, "height": 200}),
        )
        .unwrap(),
    );
    assert!(
        out.iter()
            .all(|p| p.1.width() == 100 && p.1.height() <= 200)
    );
    assert_eq!(out.iter().map(|p| p.1.height()).sum::<u32>(), 900);
    // The first cut finds the white gutter (rows 120..180) instead of slicing through content.
    assert_eq!(out[0].1.height(), 180);
    assert!(out[0].1.to_luma8().get_pixel(50, 179).0[0] > 200);
}

#[test]
fn comic_to_pdf_and_epub_are_valid_fixed_layout() {
    if !ready() {
        return;
    }
    let src = cbz(&[
        ("1.png", png(120, 160, [200, 30, 30])),
        ("2.png", png_with(120, 160, |x, _| [x as u8 * 2, 40, 200])),
        ("ComicInfo.xml", b"<ComicInfo><Title>Fixed &amp; Fast</Title><Manga>YesAndRightToLeft</Manga></ComicInfo>".to_vec()),
    ]);
    let pdf_bytes = run(&src, "cbz", "pdf", Value::Null).unwrap();
    assert!(pdf_bytes.starts_with(b"%PDF-"));
    let doc = fixed::Document::open(pdf_bytes.clone()).unwrap();
    assert_eq!((doc.pages, doc.title.as_str()), (2, "Fixed & Fast"));
    // Rendering the generated PDF reproduces the page colors (JPEG streams).
    let back = pages(
        &run(
            &pdf_bytes,
            "pdf",
            "cbz",
            json!({"width": 120, "height": 160}),
        )
        .unwrap(),
    );
    assert_eq!(back.len(), 2);
    let p = back[0].1.to_rgb8().get_pixel(60, 80).0;
    assert!(p[0] > 150 && p[1] < 90 && p[2] < 90, "{p:?}");
    // Dithered pages are lossless gray Flate streams.
    let gray = run(&src, "cbz", "pdf", json!({"dither": 16})).unwrap();
    let back = pages(&run(&gray, "pdf", "cbz", json!({"width": 120, "height": 160})).unwrap());
    let luma = back[0].1.to_luma8().get_pixel(60, 80).0[0];
    assert!((50..110).contains(&luma), "{luma}");

    let epub = run(&src, "cbz", "epub", Value::Null).unwrap();
    let e = entries(&epub);
    assert_eq!(e[0].0, "mimetype");
    assert_eq!(e[0].1, b"application/epub+zip");
    let opf = String::from_utf8(
        e.iter()
            .find(|x| x.0 == "OEBPS/content.opf")
            .unwrap()
            .1
            .clone(),
    )
    .unwrap();
    assert!(
        opf.contains("pre-paginated")
            && opf.contains("page-progression-direction=\"rtl\"")
            && opf.contains("Fixed &amp; Fast")
    );
    assert_eq!(
        e.iter()
            .filter(|x| x.0.ends_with(".xhtml") && x.0 != "OEBPS/nav.xhtml")
            .count(),
        2
    );
    for (name, data) in &e {
        if name.ends_with(".xhtml") || name.ends_with(".opf") {
            let text = String::from_utf8_lossy(data);
            assert!(
                !text.contains("<script") && !text.contains("href=\"http"),
                "{name}"
            );
        }
    }
}

#[test]
fn pdf_pages_convert_to_comic_and_split() {
    if !ready() {
        return;
    }
    let out = run(
        &articles(),
        "pdf",
        "cbz",
        json!({"width": 300, "height": 400, "author": "Me"}),
    )
    .unwrap();
    let p = pages(&out);
    assert_eq!(p.len(), 3);
    assert!(
        p.iter()
            .all(|x| x.1.width() <= 300 && x.1.height() <= 400 && x.1.width() > 250)
    );
    let info = comic_info(&out);
    assert!(
        info.contains("<Title>Fixture</Title>") && info.contains("<Writer>Me</Writer>"),
        "{info}"
    );
    assert!(run(&articles(), "pdf", "epub", json!({"width": 200})).is_ok());
}

const GIF: [u8; 43] = [
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 1, 0, 1, 0, 0x80, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0x21,
    0xf9, 4, 1, 0, 0, 0, 0, 0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0, 0x3b,
];

#[test]
fn folder_builds_cbz_in_natural_order() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("My Book");
    fs::create_dir_all(root.join("extra")).unwrap();
    let (one, two, ten) = (
        png(20, 30, [1, 2, 3]),
        png(20, 30, [4, 5, 6]),
        png(20, 30, [7, 8, 9]),
    );
    fs::write(root.join("10.png"), &ten).unwrap();
    fs::write(root.join("2.png"), &two).unwrap();
    fs::write(root.join("extra/1.png"), &one).unwrap();
    fs::write(root.join("z.gif"), GIF).unwrap();
    fs::write(root.join(".hidden.png"), &one).unwrap();
    fs::write(root.join("notes.txt"), "skip me").unwrap();
    fs::write(dir.path().join("outside.png"), &one).unwrap();
    std::os::unix::fs::symlink(dir.path().join("outside.png"), root.join("link.png")).unwrap();
    let cancel = AtomicBool::new(false);

    let out = plates::folder(&root, &json!({}), &cancel).unwrap();
    let e = entries(&out);
    let names: Vec<_> = e.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(
        names,
        [
            "0001.png",
            "0002.png",
            "0003.png",
            "0004.gif",
            "ComicInfo.xml"
        ]
    );
    assert_eq!(
        (&e[0].1, &e[1].1, &e[2].1),
        (&two, &ten, &one),
        "files by natural order, then folders"
    );
    assert!(comic_info(&out).contains("<Title>My Book</Title>"));
    // The result is a normal comic the production helper accepts, GIF included.
    assert_eq!(fixed::Document::open(out).unwrap().pages, 4);

    let small = plates::folder(&root, &json!({"width": 16, "title": "T"}), &cancel).unwrap();
    let p = pages(&small);
    assert_eq!(p.len(), 4);
    assert!(p.iter().all(|x| x.1.width() <= 16) && p[3].0.ends_with(".jpg"));
    assert!(comic_info(&small).contains("<Title>T</Title>"));

    assert!(matches!(
        plates::folder(&dir.path().join("none"), &json!({}), &cancel),
        Err(Error::Io(_))
    ));
    let empty = dir.path().join("empty");
    fs::create_dir(&empty).unwrap();
    assert!(matches!(
        plates::folder(&empty, &json!({}), &cancel),
        Err(Error::Comic)
    ));
    fs::write(root.join("bad.jpg"), b"not an image").unwrap();
    assert!(matches!(
        plates::folder(&root, &json!({}), &cancel),
        Err(Error::Comic)
    ));
}

#[test]
fn rejects_unsupported_wrong_and_cancelled_requests() {
    let src = cbz(&[("1.png", png(10, 10, [0; 3]))]);
    assert!(matches!(
        run(&src, "cbz", "txt", Value::Null),
        Err(Error::UnsupportedExport)
    ));
    assert!(matches!(
        run(&src, "epub", "cbz", Value::Null),
        Err(Error::UnsupportedExport)
    ));
    assert!(matches!(
        run(&src, "cbz", "cbr", Value::Null),
        Err(Error::UnsupportedExport)
    ));
    assert!(matches!(
        run(&src, "cbz", "cbz", json!({"quality": 0})),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        run(&src, "cbz", "cbz", json!("x")),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        plates::convert(&src, "cbz", "cbz", &Value::Null, &AtomicBool::new(true)),
        Err(Error::Cancelled)
    ));
    if !ready() {
        return;
    }
    assert!(matches!(
        run(&src, "pdf", "cbz", Value::Null),
        Err(Error::Pdf)
    ));
    assert!(matches!(
        run(b"%PDF-1.4 broken", "cbz", "cbz", Value::Null),
        Err(Error::Comic)
    ));
    assert!(matches!(
        run(b"%PDF-1.4 broken", "pdf", "txt", Value::Null),
        Err(Error::Pdf)
    ));
    assert!(matches!(
        run(&src[..src.len() / 2], "cbz", "cbz", Value::Null),
        Err(Error::Comic)
    ));
}

#[test]
#[ignore = "downloads official Spanish and English models; requires Tesseract and PDF helpers"]
fn downloaded_ocr_models() {
    use hanni_desktop::addons::{Inventory, MODELS};
    assert!(ready());
    // Keep real user models and system data out of the test, even on failure.
    if std::env::var_os("HANNI_OCR_TEST_ROOT").is_none() {
        let root = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "downloaded_ocr_models"])
            .env("HANNI_OCR_TEST_ROOT", root.path())
            .env("XDG_DATA_HOME", root.path())
            .env("TESSDATA_PREFIX", root.path())
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let root = std::path::PathBuf::from(std::env::var_os("HANNI_OCR_TEST_ROOT").unwrap());
    assert_eq!(std::env::var_os("XDG_DATA_HOME").unwrap(), root);
    let spanish = MODELS.iter().find(|m| m.code == "spa").unwrap();
    let english = MODELS.iter().find(|m| m.code == "eng").unwrap();
    spanish.download().unwrap();
    english.download().unwrap();
    let info = Inventory::scan();
    assert!(info.available("spa") && info.available("eng"));
    let pictures = run(
        &articles(),
        "pdf",
        "cbz",
        json!({"width":1700,"height":2200}),
    )
    .unwrap();
    let scan = run(&pictures, "cbz", "pdf", Value::Null).unwrap();
    let recognize = || {
        let result = run(&scan, "pdf", "txt", json!({"ocr":true})).unwrap();
        assert!(
            String::from_utf8(result)
                .unwrap()
                .to_lowercase()
                .contains("brown fox and keeps")
        );
    };
    recognize();
    // Simulate English supplied by the system alongside a user Spanish model.
    let system = root.join("eng.traineddata");
    fs::copy(root.join("hanni/ocr/tessdata/eng.traineddata"), &system).unwrap();
    english.remove().unwrap();
    recognize();
    spanish.remove().unwrap();
    assert!(system.is_file());
    assert!(!Inventory::scan().available("spa"));
}
