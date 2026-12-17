use boko::{Book, Format};
use hanni_desktop::catalog::{Error, kindle_cover, volumes};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use serde_json::{Value, json};
use std::{
    io::{Cursor, Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const HASH: &str = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";

fn picture(n: u8, format: ImageFormat) -> Vec<u8> {
    let image = RgbImage::from_fn(24, 32, |x, y| {
        Rgb([n.wrapping_mul(40), x as u8 * 9, y as u8 * 7])
    });
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image)
        .write_to(&mut out, format)
        .unwrap();
    out.into_inner()
}

fn cbz(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

const INFO: &str = "<ComicInfo><Title>Saga &amp; Co</Title><Writer>Ann</Writer><Series>S</Series><Manga>YesAndRightToLeft</Manga><PageCount>7</PageCount></ComicInfo>";

fn comic(count: u8) -> Vec<u8> {
    let mut entries: Vec<(String, Vec<u8>)> = (1..=count)
        .map(|n| (format!("{n}.png"), picture(n, ImageFormat::Png)))
        .collect();
    entries.push(("ComicInfo.xml".into(), INFO.as_bytes().to_vec()));
    // Archive order is deliberately not reading order.
    entries.reverse();
    let borrowed: Vec<_> = entries
        .iter()
        .map(|(n, d)| (n.as_str(), d.clone()))
        .collect();
    cbz(&borrowed)
}

fn names(volume: &[u8]) -> Vec<String> {
    let zip = ZipArchive::new(Cursor::new(volume)).unwrap();
    zip.file_names()
        .map(|name| name.unwrap().into_owned())
        .collect()
}

fn read(volume: &[u8], name: &str) -> Vec<u8> {
    let mut zip = ZipArchive::new(Cursor::new(volume)).unwrap();
    let mut out = Vec::new();
    zip.by_name(name).unwrap().read_to_end(&mut out).unwrap();
    out
}

#[test]
fn split_keeps_natural_order_and_metadata() {
    let source = comic(12);
    let volumes = volumes::split(&source, 5, &AtomicBool::new(false)).unwrap();
    assert_eq!(volumes.len(), 3);
    let mut next = 1u8;
    for (i, volume) in volumes.iter().enumerate() {
        let pages = names(volume)
            .into_iter()
            .filter(|n| n.ends_with(".png"))
            .count();
        assert_eq!(pages, if i < 2 { 5 } else { 2 });
        for p in 1..=pages {
            // Page n of the output is page `next` of the source: 2 comes before 10.
            assert_eq!(
                read(volume, &format!("{p:04}.png")),
                picture(next, ImageFormat::Png)
            );
            next += 1;
        }
        let info = String::from_utf8(read(volume, "ComicInfo.xml")).unwrap();
        let doc = roxmltree::Document::parse(&info).unwrap();
        let get = |tag: &str| {
            doc.descendants()
                .find(|n| n.has_tag_name(tag))
                .and_then(|n| n.text())
                .map(str::to_string)
        };
        assert_eq!(get("Title").unwrap(), format!("Saga & Co, Vol. {}", i + 1));
        assert_eq!(get("Writer").as_deref(), Some("Ann"));
        assert_eq!(get("Series").as_deref(), Some("S"));
        assert_eq!(get("Manga").as_deref(), Some("YesAndRightToLeft"));
        assert_eq!(get("Volume").unwrap(), (i + 1).to_string());
        assert_eq!(get("Count").as_deref(), Some("3"));
        assert_eq!(get("PageCount").unwrap(), pages.to_string());
    }
    assert_eq!(next, 13);
}

#[test]
fn split_returns_small_source_unchanged_and_rejects_bad_input() {
    let source = comic(3);
    let cancel = AtomicBool::new(false);
    assert_eq!(
        volumes::split(&source, 3, &cancel).unwrap(),
        vec![source.clone()]
    );
    assert!(matches!(
        volumes::split(&source, 0, &cancel),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        volumes::split(b"not a zip", 2, &cancel),
        Err(Error::Comic)
    ));
    assert!(matches!(
        volumes::split(&cbz(&[("ComicInfo.xml", b"<a/>".to_vec())]), 2, &cancel),
        Err(Error::Comic)
    ));
    let traversal = cbz(&[("../1.png", picture(1, ImageFormat::Png))]);
    assert!(matches!(
        volumes::split(&traversal, 1, &cancel),
        Err(Error::Comic)
    ));
    let stop = AtomicBool::new(true);
    assert!(matches!(
        volumes::split(&comic(6), 2, &stop),
        Err(Error::Cancelled)
    ));
}

#[test]
fn kindle_builds_illustrated_azw3_with_cover_title_and_direction() {
    let entries = [
        ("0001.jpg", picture(1, ImageFormat::Jpeg)),
        ("0002.png", picture(2, ImageFormat::Png)),
        ("0003.webp", picture(3, ImageFormat::WebP)),
        ("0004.png", picture(4, ImageFormat::Png)),
        ("ComicInfo.xml", INFO.as_bytes().to_vec()),
    ];
    let source = cbz(&entries);
    let out = volumes::kindle(&source, HASH, &Value::Null, &AtomicBool::new(false)).unwrap();
    let book = Book::from_bytes(&out, Format::Azw3).unwrap();
    assert_eq!(book.metadata().title, "Saga & Co");
    assert_eq!(book.metadata().authors, ["Ann"]);
    assert!(book.metadata().is_rtl());
    assert_eq!(book.spine().len(), 4);
    let images = book
        .list_assets()
        .iter()
        .filter(|a| image::guess_format(&book.load_asset(a).unwrap()).is_ok())
        .count();
    assert!(images >= 4, "illustrations: {images}");
    let (key, cover) = kindle_cover(&out).unwrap();
    assert_eq!(key, &HASH[..10].to_ascii_uppercase());
    assert_eq!(cover, entries[0].1.as_slice());
}

#[test]
fn kindle_options_override_and_validate() {
    let source = comic(2);
    let cancel = AtomicBool::new(false);
    let out = volumes::kindle(
        &source,
        HASH,
        &json!({"title":"Mine","author":"Bo","rtl":false}),
        &cancel,
    )
    .unwrap();
    let book = Book::from_bytes(&out, Format::Azw3).unwrap();
    assert_eq!(
        (
            book.metadata().title.as_str(),
            book.metadata().authors.as_slice()
        ),
        ("Mine", ["Bo".to_string()].as_slice())
    );
    assert!(!book.metadata().is_rtl());
    for bad in [json!({"rtl":"yes"}), json!({"title":5}), json!([1])] {
        assert!(
            matches!(
                volumes::kindle(&source, HASH, &bad, &cancel),
                Err(Error::Invalid)
            ),
            "{bad}"
        );
    }
    assert!(matches!(
        volumes::kindle(&source, "xyz", &Value::Null, &cancel),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        volumes::kindle(&source, HASH, &Value::Null, &AtomicBool::new(true)),
        Err(Error::Cancelled)
    ));
    let gif = cbz(&[("1.png", b"GIF89a\x00".to_vec())]);
    assert!(volumes::kindle(&gif, HASH, &Value::Null, &cancel).is_err());
    let _ = Ordering::Relaxed;
}
