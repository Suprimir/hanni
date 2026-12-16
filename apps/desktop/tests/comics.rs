//! Exercise both native archive decoders without installed books or RAR tools.
#![cfg(target_os = "linux")]
use hanni_desktop::catalog::{Catalog, Error, ImportOutcome, fixed, reading::Images};
use image::{ImageFormat, Rgba, RgbaImage};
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

// RAR 4 store-only fixture. Every block has a truncated CRC32 header checksum.
fn cbr() -> Vec<u8> {
    fn header(out: &mut Vec<u8>, kind: u8, flags: u16, fields: &[u8]) {
        let mut h = vec![kind];
        h.extend(flags.to_le_bytes());
        h.extend(((7 + fields.len()) as u16).to_le_bytes());
        h.extend(fields);
        out.extend((crc32fast::hash(&h) as u16).to_le_bytes());
        out.extend(h);
    }
    let mut out = b"Rar!\x1a\x07\0".to_vec();
    header(&mut out, 0x73, 0, &[0; 6]);
    for (name, bytes) in pages() {
        let mut fields = (bytes.len() as u32).to_le_bytes().repeat(2);
        fields.push(3);
        fields.extend(crc32fast::hash(&bytes).to_le_bytes());
        fields.extend([0, 0, 0, 0, 20, 0x30]);
        fields.extend((name.len() as u16).to_le_bytes());
        fields.extend(0o100644u32.to_le_bytes());
        fields.extend(name.as_bytes());
        header(&mut out, 0x74, 0x8000, &fields);
        out.extend(bytes);
    }
    header(&mut out, 0x7b, 0x4000, &[]);
    out
}
#[test]
fn archives_keep_natural_order_metadata_and_originals() {
    if option_env!("HANNI_COMIC_BUILD").is_none() {
        return;
    }
    for (ext, bytes) in [("cbz", cbz(pages())), ("cbr", cbr())] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join(format!("issue.{}", ext.to_uppercase()));
        fs::write(&src, &bytes).unwrap();
        let root = dir.path().join("library");
        let mut db = Catalog::open(&root).unwrap();
        let plan = db.plan_import(&src).unwrap();
        assert_eq!(plan.metadata().title, "The Crossing");
        assert_eq!(plan.metadata().author.as_deref(), Some("R. Hill"));
        let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
            panic!()
        };
        assert_eq!(
            db.plan_import(&src).unwrap().duplicate_id(),
            Some(id.as_str())
        );
        assert_eq!(db.library_books().unwrap()[0].format, ext);
        let book = db.open_reader(&id, None).unwrap();
        let Images::Fixed(doc) = &book.images else {
            panic!()
        };
        assert!(doc.comic && doc.rtl);
        let thumbs = doc.thumbs(0).unwrap();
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
        let layout = db.layout(&book).unwrap();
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
        fs::write(db.verified_path(&id).unwrap(), b"damage").unwrap();
        assert!(matches!(db.open_reader(&id, None), Err(Error::Damaged)));
        assert_eq!(fs::read(src).unwrap(), bytes);
    }
}
#[test]
fn cover_spreads_and_vertical_seams() {
    if option_env!("HANNI_COMIC_BUILD").is_none() {
        return;
    }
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
fn reject_empty_corrupt_wrong_container_and_traversal() {
    if option_env!("HANNI_COMIC_BUILD").is_none() {
        return;
    }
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
