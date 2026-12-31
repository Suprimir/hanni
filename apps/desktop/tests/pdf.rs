//! Exercise the production PDF helper with a self-contained two-page file.
use hanni_desktop::catalog::{Catalog, Error, ImportOutcome, fixed, notebook, reading::Images};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    fs,
    io::{Read, Write},
    process::{Command, Stdio},
};

fn document(objects: &[String]) -> String {
    let mut doc = "%PDF-1.4\n".to_owned();
    let mut offsets = String::new();
    for (i, obj) in objects.iter().enumerate() {
        writeln!(offsets, "{:010} 00000 n ", doc.len()).unwrap();
        writeln!(doc, "{} 0 obj\n{obj}\nendobj", i + 1).unwrap();
    }
    let start = doc.len();
    let size = objects.len() + 1;
    writeln!(doc,"xref\n0 {size}\n0000000000 65535 f \n{offsets}trailer\n<< /Size {size} /Root 1 0 R /Info 7 0 R >>\nstartxref\n{start}\n%%EOF").unwrap();
    doc
}

fn fixture() -> String {
    let stream = "BT /F 20 Tf 40 320 Td (Water transport) Tj ET";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 300 400] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Resources << >> >>".into(),
        "<< /Type /Page /Parent 2 0 R /Resources << /Font << /F 5 0 R >> >> /Contents 6 0 R >>"
            .into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ),
        "<< /Title (Currents) /Author (A. Reader) >>".into(),
    ];
    document(&objects)
}

/// The fixture with a picture on its second page that is too large to draw.
fn undrawable() -> String {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 300 400] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Resources << >> >>".into(),
        "<< /Type /Page /Parent 2 0 R /Resources << /XObject << /I 5 0 R >> >> /Contents 6 0 R >>"
            .into(),
        "<< /Type /XObject /Subtype /Image /Width 100000 /Height 100000 /BitsPerComponent 8 \
         /ColorSpace /DeviceRGB /Length 0 >>\nstream\n\nendstream"
            .into(),
        "<< /Length 30 >>\nstream\nq 300 0 0 400 0 0 cm /I Do Q  \nendstream".into(),
        "<< /Title (Too large) >>".into(),
    ];
    document(&objects)
}

#[test]
fn pdf_prose_conversions_keep_the_first_line_of_every_page() {
    use hanni_desktop::catalog::advanced::Request;
    use std::sync::atomic::AtomicBool;

    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 4 /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /MediaBox [0 0 600 800] >>"
            .to_owned(),
    ];
    for stream in 9..=12 {
        objects.push(format!("<< /Type /Page /Parent 2 0 R /Resources << /Font << /F 8 0 R >> >> /Contents {stream} 0 R >>"));
    }
    objects.push("<< /Title (Cobalt) >>".into());
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    for n in 1..=4 {
        let stream = format!(
            "BT /F 14 Tf 40 760 Td (Section {n} Alpha lighthouse on the river. Second sentence.) Tj 0 -120 Td (Next paragraph.) Tj ET"
        );
        objects.push(format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ));
    }
    let temp = tempfile::tempdir().unwrap();
    let src = temp.path().join("sample.pdf");
    fs::write(&src, document(&objects)).unwrap();
    let mut db = Catalog::open(&temp.path().join("library")).unwrap();
    let plan = db.plan_import(&src).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!()
    };
    let flag = AtomicBool::new(false);
    for target in [
        "txt", "epub", "html", "kepub", "docx", "fb2", "rtf", "mobi", "azw3",
    ] {
        let request = Request {
            book: id.clone(),
            target: target.into(),
            ..Default::default()
        };
        let copy = db.prepare(&request, &flag).unwrap();
        assert_eq!(
            copy.after.sample.matches("lighthouse").count(),
            4,
            "{target}: {}",
            copy.after.sample
        );
        if target == "txt" {
            let asset = db.publish(copy, &flag).unwrap();
            let text = db.open_reader(&id, Some(&asset)).unwrap();
            assert!(
                db.layout(&text).unwrap().sections[0]
                    .2
                    .starts_with("Section 1")
            );
        }
    }
}

#[test]
fn pdf_round_trip_and_verified_source() {
    let temp = tempfile::tempdir().unwrap();
    let src = temp.path().join("File.PDF");
    let original = fixture();
    fs::write(&src, &original).unwrap();
    let root = temp.path().join("Library");
    let mut db = Catalog::open(&root).unwrap();
    let plan = db.plan_import(&src).unwrap();
    assert_eq!(plan.metadata().title, "Currents");
    assert_eq!(plan.metadata().author.as_deref(), Some("A. Reader"));
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!()
    };
    assert_eq!(
        db.plan_import(&src).unwrap().duplicate_id(),
        Some(id.as_str())
    );
    assert_eq!(db.library_books().unwrap()[0].format, "pdf");
    let book = db.open_reader(&id, None).unwrap();
    let Images::Fixed(doc) = &book.images else {
        panic!()
    };
    assert_eq!(doc.thumbs(0).unwrap().len(), 2);
    let cover = fixed::cover(original.as_bytes(), &src).unwrap();
    assert_eq!(cover.width(), 380);
    let mut layout = db.layout(&book).unwrap();
    let mut found = notebook::find(&book.images, &layout.sections, "WATER transport");
    assert_eq!((found.total, found.skipped), (1, 0));
    let mut mark = found.hits.pop().unwrap();
    assert_eq!((mark.section, mark.start, mark.end), (1, 0, 15));
    // A result has its place, so a highlight made from it does too.
    assert_eq!(mark.area.len(), 1);
    // An older highlight has none, and its offsets are from another text engine.
    let place = std::mem::take(&mut mark.area);
    (mark.start, mark.end) = (3, 18);
    mark.quote = "W ater transport".into();
    mark.note = "Follow up".into();
    let mut lost = mark.clone();
    lost.quote = "Not in this document".into();
    layout.notebook.marks.extend([mark, lost]);
    db.save_notebook(&layout.key, &layout.notebook).unwrap();
    layout.location = [1, 1000050000, 1, 0, 125, 0, 0, 0, 0, 0];
    db.save_layout(&layout.key, layout.location).unwrap();
    drop(db);
    let db = Catalog::open(&root).unwrap();
    let restored = db.layout(&db.open_reader(&id, None).unwrap()).unwrap();
    // Opening the book gives the old highlight its place on the page and saves it.
    let area = &restored.notebook.marks[0].area;
    assert_eq!(area, &place);
    let [x, y, w, h] = area[0];
    // "Water transport" in 20 pt Helvetica at (40, 320) on a 300 x 400 page.
    assert!((x - 40. / 300.).abs() < 0.01, "{x}");
    assert!(y > 0.1 && y + h < 0.25 && h > 0.03, "{y} {h}");
    assert!(w > 0.4 && w < 0.7, "{w}");
    layout.notebook.marks[0].area = area.clone();
    // The other one was not found: it stays, without a place.
    assert_eq!(restored.notebook, layout.notebook);
    assert_eq!(
        db.layout(&db.open_reader(&id, None).unwrap())
            .unwrap()
            .notebook,
        layout.notebook
    );
    assert_eq!(restored.location, layout.location);
    let out = db
        .export_file(&id, None, temp.path(), "Copy", |_| true)
        .unwrap();
    assert_eq!(fs::read_to_string(out.path).unwrap(), original);
    let managed = db.verified_file(&id, None).unwrap();
    assert_eq!(fs::read_to_string(&managed).unwrap(), original);
    fs::write(managed, "corrupt").unwrap();
    assert!(matches!(db.open_reader(&id, None), Err(Error::Damaged)));
    assert_eq!(fs::read_to_string(&src).unwrap(), original);
    fs::write(&src, "%PDF-1.4\nbroken").unwrap();
    assert!(matches!(db.plan_import(&src), Err(Error::Pdf)));
}

#[test]
fn pdf_viewport_tracks_text_across_zoom_and_page_boundaries() {
    let mut child = Command::new(fixed::helper(false).unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let data = fixture();
    input.write_all(&(data.len() as u32).to_be_bytes()).unwrap();
    input.write_all(data.as_bytes()).unwrap();
    let mut command = |q: Value| {
        writeln!(input, "{q}").unwrap();
        let mut size = [0; 4];
        output.read_exact(&mut size).unwrap();
        let mut bytes = vec![0; u32::from_be_bytes(size) as usize];
        output.read_exact(&mut bytes).unwrap();
        let mut pixels = vec![];
        if q["op"] != "preview" {
            pixels.resize(320 * 360 * 4, 0);
            output.read_exact(&mut pixels).unwrap();
        }
        (serde_json::from_slice::<Value>(&bytes).unwrap(), pixels)
    };
    let mut q = json!({"op":"layout","w":320,"h":360,"section":0,"style":[1,0,100,0],"anchor":0,"marks":[[0,15,2,1]]});
    let (first, _) = command(q.clone());
    assert!(first["visible"].as_array().unwrap().is_empty());
    q["op"] = json!("scroll");
    q["delta"] = json!(240);
    let (second, _) = command(q.clone());
    assert_eq!(second["section"], 0);
    assert_eq!(second["pageText"], "");
    let boxes = &second["visible"][0][2];
    assert_eq!(second["visible"][0][3], 1);
    let y = boxes[0][1].as_f64().unwrap() + 4.;
    let pts = json!([
        boxes[0][0],
        y,
        boxes[0][0].as_f64().unwrap() + boxes[0][2].as_f64().unwrap() - 1.,
        y
    ]);
    let (preview, _) = command(json!({"op":"preview","pick":pts}));
    let (selected, _) = command(json!({"op":"select","pick":pts}));
    assert_eq!(preview["selection"], json!([0, 15, "Water transport"]));
    assert_eq!(selected["pickPage"], 1);
    assert_eq!(selected["selection"], preview["selection"]);
    assert!(preview.get("area").is_none());
    // The selection also gives its place as page fractions, and a mark with a place is
    // drawn there whatever its offsets say.
    let area = selected["area"].clone();
    assert_eq!(area.as_array().unwrap().len(), 1);
    let mut placed = q.clone();
    placed["op"] = json!("refresh");
    placed["marks"] = json!([[300, 400, 2, 1, area]]);
    let (moved, _) = command(placed);
    assert_eq!(moved["visible"][0][0], 300);
    for (a, b) in moved["visible"][0][2][0]
        .as_array()
        .unwrap()
        .iter()
        .zip(boxes[0].as_array().unwrap())
    {
        assert!(
            (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 0.5,
            "{a} {b}"
        );
    }
    q["op"] = json!("layout");
    q["section"] = json!(1);
    q["style"] = json!([1, 0, 150, 0]);
    let (zoom, pixels) = command(q.clone());
    assert_eq!(zoom["pageText"].as_str().unwrap().trim(), "Water transport");
    assert!(zoom["visible"][0][2][0][2].as_f64().unwrap() > boxes[0][2].as_f64().unwrap());
    q["marks"] = json!([]);
    assert_ne!(command(q).1, pixels);
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[test]
fn a_page_that_cannot_be_drawn_is_blank_and_a_lost_helper_starts_again() {
    let doc = fixed::Document::open(undrawable().into_bytes()).unwrap();
    assert_eq!(doc.thumbs(0).unwrap().len(), 2);
    let mut view = fixed::PdfView::new(doc);
    let mut q = json!({"op":"layout","w":320,"h":360,"section":0,"style":[1,0,100,0],"anchor":1_000_000_000,"marks":[]});
    let (first, _) = view.frame(&q).unwrap();
    assert_eq!(first["blank"], json!([]));
    q["op"] = json!("scroll");
    q["delta"] = json!(200);
    let (second, pixels) = view.frame(&q).unwrap();
    assert_eq!(second["blank"], json!([1]));
    // White paper at the bottom of the second page, not the color around the pages.
    assert_eq!(pixels[(350 * 320 + 160) * 4..][..4], [255; 4]);

    // The helper ends on a request that it does not accept. Scrolling goes on from there.
    let mut bad = q.clone();
    bad["w"] = json!(1);
    assert!(view.frame(&bad).is_err());
    q["section"] = second["section"].clone();
    q["delta"] = json!(-50);
    let (third, _) = view.frame(&q).unwrap();
    let moved = second["anchor"].as_i64().unwrap() - third["anchor"].as_i64().unwrap();
    assert!((100_000..130_000).contains(&moved), "{moved}");
}

#[test]
fn pdf_contents_have_their_place() {
    let contents = |view: &mut fixed::PdfView| {
        let (info, pixels) = view.frame(&json!({"op":"contents"})).unwrap();
        assert!(pixels.is_empty());
        serde_json::from_value::<Vec<fixed::Heading>>(info["headings"].clone()).unwrap()
    };
    let doc = fixed::Document::open(fixture().into_bytes()).unwrap();
    assert!(contents(&mut fixed::PdfView::new(doc)).is_empty());

    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R >>".into(),
        "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 300 400] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Resources << >> >>".into(),
        "<< /Type /Page /Parent 2 0 R /Resources << >> >>".into(),
        "<< /Type /Outlines /First 6 0 R /Last 6 0 R /Count 1 >>".into(),
        "<< /Title (Part one) /Parent 5 0 R /First 8 0 R /Last 8 0 R >>".into(),
        "<< /Title (Currents) >>".into(),
        "<< /Title (Rivers) /Parent 6 0 R /Dest [4 0 R /XYZ 30 200 0] >>".into(),
    ];
    let doc = fixed::Document::open(document(&objects).into_bytes()).unwrap();
    let mut view = fixed::PdfView::new(doc);
    let mut q = json!({"op":"layout","w":320,"h":360,"section":0,"style":[1,0,300,0],"anchor":1_000_000_000,"marks":[]});
    assert_eq!(
        view.frame(&q).unwrap().0["at"].as_f64().unwrap().floor(),
        0.
    );
    let headings = contents(&mut view);
    let titles: Vec<_> = headings.iter().map(|h| (&*h.title, h.level)).collect();
    assert_eq!(titles, [("Part one", 0), ("Rivers", 1)]);
    assert_eq!(headings[0].place, None);
    let (page, x, y) = headings[1].place.unwrap();
    assert_eq!(page, 1);
    assert!(
        (x - 0.1).abs() < 0.001 && (y - 0.5).abs() < 0.001,
        "{x} {y}"
    );
    // Once there, it is the one being read.
    q["section"] = json!(page);
    q["target"] = json!([x, y, 0, 0]);
    let at = view.frame(&q).unwrap().0["at"].as_f64().unwrap();
    assert!((1.5..1.52).contains(&at), "{at}");
}

#[test]
fn pdf_links_have_their_words_and_only_go_to_places_and_addresses() {
    let stream = "BT /F 20 Tf 40 320 Td (Water transport) Tj ET";
    let link =
        |rect: &str, to: &str| format!("<< /Type /Annot /Subtype /Link /Rect [{rect}] {to} >>");
    let annotations = [
        link("38 315 92 340", "/Dest [3 0 R /XYZ 30 200 0]"),
        link(
            "94 315 180 340",
            "/A << /S /URI /URI (https://example.org/) >>",
        ),
        link("38 200 92 220", "/A << /S /Launch /F (program) >>"),
        link(
            "38 100 92 120",
            "/A << /S /URI /URI (file:///etc/passwd) >>",
        ),
    ];
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 300 400] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Resources << >> >>".into(),
        format!(
            "<< /Type /Page /Parent 2 0 R /Resources << /Font << /F 5 0 R >> >> /Contents 6 0 R \
             /Annots [{}] >>",
            annotations.join(" ")
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ),
        "<< /Title (Links) >>".into(),
    ];
    let doc = fixed::Document::open(document(&objects).into_bytes()).unwrap();
    let mut view = fixed::PdfView::new(doc);
    let q = json!({"op":"layout","w":320,"h":420,"section":1,"style":[1,0,100,0],"anchor":1_000_000_000,"marks":[]});
    let (info, _) = view.frame(&q).unwrap();
    let links = info["links"].as_array().unwrap();
    assert_eq!(links.len(), 2, "{links:?}");
    assert_eq!(links[0]["text"], "Water");
    assert_eq!(links[0]["target"][0], 0);
    assert!((links[0]["target"][2].as_f64().unwrap() - 0.5).abs() < 0.001);
    // The page is as wide as the window without its margins, one pixel for each point.
    let place: [f64; 4] = serde_json::from_value(links[0]["boxes"][0].clone()).unwrap();
    for (a, b) in place.iter().zip([48., 66., 54., 25.]) {
        assert!((a - b).abs() < 0.5, "{place:?}");
    }
    assert_eq!(links[1]["text"], "transport");
    assert_eq!(links[1]["target"], "https://example.org/");
}

#[test]
fn pdf_selection_starts_and_ends_at_any_letter() {
    // In the font of the second line, "x" is a letter with an accent that has no joined form.
    let map = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
        1 begincodespacerange <00> <FF> endcodespacerange\n\
        3 beginbfchar <61> <0061> <62> <0062> <78> <00710301> endbfchar\n\
        endcmap end end";
    let stream = "BT /F 20 Tf 40 320 Td (Water transport) Tj /G 20 Tf 0 -40 Td (axb) Tj ET";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 300 400] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Resources << /Font << /F 4 0 R /G 5 0 R >> >> \
         /Contents 6 0 R >>"
            .into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode 8 0 R >>".into(),
        format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ),
        "<< /Title (Letters) >>".into(),
        format!("<< /Length {} >>\nstream\n{map}\nendstream", map.len()),
    ];
    let doc = fixed::Document::open(document(&objects).into_bytes()).unwrap();
    let mut view = fixed::PdfView::new(doc);
    // One pixel for each point, and the page starts at (10, 6).
    let q = json!({"op":"layout","w":320,"h":420,"section":0,"style":[1,0,100,0],"anchor":1_000_000_000,"marks":[]});
    view.frame(&q).unwrap();
    let mut select = |pick: [f64; 4]| {
        let (info, _) = view
            .frame(&json!({"op":"select","w":320,"h":420,"pick":pick}))
            .unwrap();
        (
            info["selection"].clone(),
            serde_json::from_value::<Vec<[f64; 4]>>(info["area"].clone()).unwrap_or_default(),
        )
    };
    // Helvetica: W is 18.9 points wide at this size, a 11.1, t 5.6, e 11.1 and r 6.7.
    let (inside, area) = select([70., 80., 93., 80.]);
    assert_eq!(inside, json!([1, 4, "ate"]));
    assert!((area[0][2] - 27.8 / 300.).abs() < 0.005, "{area:?}");
    // The same backwards, and across a space without taking it alone.
    assert_eq!(select([93., 80., 70., 80.]).0, inside);
    assert_eq!(select([93., 80., 125., 80.]).0, json!([4, 8, "r tr"]));
    assert_eq!(select([108., 80., 125., 80.]).0, json!([6, 8, "tr"]));
    // Too short to reach the middle of a letter.
    assert_eq!(select([51., 80., 56., 80.]).0, Value::Null);
    // Without dragging, the whole word.
    assert_eq!(select([80., 80., 80., 80.]).0, json!([0, 5, "Water"]));
    // An accent stays with its letter from both sides.
    let accented = json!([16, 19, "aq\u{301}"]);
    let (left, middle, right) = (51., 67., 82.);
    assert_eq!(select([left, 120., middle, 120.]).0, accented);
    assert_eq!(
        select([middle, 120., right, 120.]).0,
        json!([17, 20, "q\u{301}b"])
    );
}

#[test]
fn pdf_layout_goes_to_the_place_of_a_highlight() {
    let doc = fixed::Document::open(fixture().into_bytes()).unwrap();
    let mut view = fixed::PdfView::new(doc);
    let q = json!({"op":"layout","w":320,"h":360,"section":1,"style":[1,0,300,0],
        "anchor":1_000_000_000,"marks":[],"target":[0.6, 0.5, 0.1, 0.05]});
    let (info, _) = view.frame(&q).unwrap();
    // The page is 900 by 1200 pixels: 32 above the place, and a third of the window before it.
    let anchor = info["anchor"].as_f64().unwrap() - 1e9;
    assert!(
        (anchor - (600. - 32.) / 1212. * 1e6).abs() < 2000.,
        "{anchor}"
    );
    assert!((info["pan"].as_i64().unwrap() - (540 - 106)).abs() <= 1);
}
