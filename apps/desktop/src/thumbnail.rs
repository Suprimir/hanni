//! Cover thumbnails and publication year from EPUB 2/3 files.
//!
//! Everything is read in memory from the first OPF package; nothing is
//! extracted to disk and no network access is performed. Entry sizes and
//! image dimensions/allocations are bounded; any failure yields `None`.

use image::{ImageReader, Limits, imageops::FilterType};
use roxmltree::Document;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;
use zip::ZipArchive;

const MAX_WIDTH: u32 = 380;
const MAX_HEIGHT: u32 = 570;
const MAX_XML_BYTES: u64 = 4 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SOURCE_DIMENSION: u32 = 12_000;
const MAX_DECODE_ALLOC: u64 = 256 * 1024 * 1024;

/// Returns the cover resized to fit within 380x570 as RGBA pixels.
pub fn read(path: &Path) -> Option<image::RgbaImage> {
    if hanni_desktop::catalog::literature::document(path) {
        return None;
    }
    if hanni_desktop::catalog::literature::fiction(path) {
        return thumbnail(&hanni_desktop::catalog::literature::cover(path).ok()?);
    }
    if hanni_desktop::catalog::mobipocket::supported(path) {
        return thumbnail(&hanni_desktop::catalog::mobipocket::cover(path).ok()?);
    }
    if path.extension().is_some_and(|x| x == "pdf") || hanni_desktop::catalog::fixed::comic(path) {
        return hanni_desktop::catalog::fixed::file_cover(path).ok();
    }
    let mut archive = ZipArchive::new(File::open(path).ok()?).ok()?;
    let (opf_path, doc_text) = opf(&mut archive)?;
    let doc = Document::parse(&doc_text).ok()?;
    let href = cover_href(&doc)?;
    let target = resolve(&opf_path, &href)?;
    let bytes = entry(&mut archive, &target, MAX_IMAGE_BYTES)?;
    thumbnail(&bytes)
}

/// Returns the publication year from the first parseable `dc:date`.
pub fn year(path: &Path) -> Option<u16> {
    if hanni_desktop::catalog::literature::document(path) {
        return None;
    }
    if hanni_desktop::catalog::literature::fiction(path) {
        return hanni_desktop::catalog::literature::publication_year(path);
    }
    let mut archive = ZipArchive::new(File::open(path).ok()?).ok()?;
    let (_, text) = opf(&mut archive)?;
    let doc = Document::parse(&text).ok()?;
    doc.descendants()
        .filter(|n| n.has_tag_name(("http://purl.org/dc/elements/1.1/", "date")))
        .filter_map(|n| parse_year(n.text()?))
        .next()
}

fn parse_year(text: &str) -> Option<u16> {
    let digits: String = text.trim().chars().take(4).collect();
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|year| *year > 0)
}

fn entry<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    limit: u64,
) -> Option<Vec<u8>> {
    let file = archive.by_name(name).ok()?;
    if file.size() > limit {
        return None;
    }
    let mut out = Vec::new();
    // Take one extra byte so lying headers are detected.
    file.take(limit + 1).read_to_end(&mut out).ok()?;
    (out.len() as u64 <= limit).then_some(out)
}

/// Returns the first rootfile's path and the OPF text.
fn opf<R: Read + std::io::Seek>(archive: &mut ZipArchive<R>) -> Option<(String, String)> {
    let container = entry(archive, "META-INF/container.xml", MAX_XML_BYTES)?;
    let container = String::from_utf8(container).ok()?;
    let doc = Document::parse(&container).ok()?;
    let path = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "rootfile")?
        .attribute("full-path")?
        .to_owned();
    let path = normalize(&path)?;
    let text = String::from_utf8(entry(archive, &path, MAX_XML_BYTES)?).ok()?;
    Some((path, text))
}

fn cover_href(doc: &Document<'_>) -> Option<String> {
    let items: Vec<_> = doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "item")
        .collect();
    let is_image = |n: &roxmltree::Node<'_, '_>| {
        n.attribute("media-type")
            .is_some_and(|m| m.starts_with("image/"))
    };

    // EPUB 3: properties="cover-image".
    if let Some(item) = items.iter().find(|n| {
        n.attribute("properties")
            .is_some_and(|p| p.split_whitespace().any(|p| p == "cover-image"))
    }) {
        return item.attribute("href").map(str::to_owned);
    }
    // EPUB 2: <meta name="cover" content="id"/>.
    let cover_id = doc
        .descendants()
        .find(|n| {
            n.is_element() && n.tag_name().name() == "meta" && n.attribute("name") == Some("cover")
        })
        .and_then(|n| n.attribute("content"));
    if let Some(id) = cover_id
        && let Some(item) = items.iter().find(|n| n.attribute("id") == Some(id))
        && is_image(item)
    {
        return item.attribute("href").map(str::to_owned);
    }
    // Conventional ids.
    items
        .iter()
        .find(|n| {
            is_image(n)
                && n.attribute("id").is_some_and(|id| {
                    matches!(
                        id.to_ascii_lowercase().as_str(),
                        "cover" | "cover-image" | "coverimage"
                    )
                })
        })
        .and_then(|n| n.attribute("href"))
        .map(str::to_owned)
}

pub(crate) fn selected_cover(path: &Path) -> Option<image::RgbaImage> {
    let file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return None;
    }
    thumbnail(&bytes)
}
pub(crate) fn thumbnail(bytes: &[u8]) -> Option<image::RgbaImage> {
    resized(bytes, MAX_WIDTH, MAX_HEIGHT)
}
pub(crate) fn resized(bytes: &[u8], width: u32, height: u32) -> Option<image::RgbaImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_DIMENSION);
    limits.max_image_height = Some(MAX_SOURCE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let image = if image.width() > width || image.height() > height {
        image.resize(width, height, FilterType::Lanczos3)
    } else {
        image
    };
    Some(image.into_rgba8())
}

/// Resolves `href` against the OPF's directory inside the archive.
fn resolve(opf_path: &str, href: &str) -> Option<String> {
    let href = href.split(['#', '?']).next()?;
    let decoded = percent_decode(href)?;
    if decoded.starts_with('/') {
        return normalize(&decoded);
    }
    let dir = opf_path.rsplit_once('/').map_or("", |(dir, _)| dir);
    normalize(&format!("{dir}/{decoded}"))
}

fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image = image::RgbImage::from_pixel(width, height, image::Rgb([200, 30, 30]));
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    fn epub(dir: &Path, opf: &str, files: &[(&str, Vec<u8>)]) -> std::path::PathBuf {
        let path = dir.join("book.epub");
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        let options = SimpleFileOptions::default();
        zip.start_file("mimetype", options).unwrap();
        zip.write_all(b"application/epub+zip").unwrap();
        zip.start_file("META-INF/container.xml", options).unwrap();
        zip.write_all(
            br#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        )
        .unwrap();
        zip.start_file("OEBPS/content.opf", options).unwrap();
        zip.write_all(opf.as_bytes()).unwrap();
        for (name, data) in files {
            zip.start_file(*name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    fn opf(meta: &str, manifest: &str) -> String {
        format!(
            r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/">{meta}</metadata><manifest>{manifest}</manifest></package>"#
        )
    }

    #[test]
    fn epub3_cover_is_resized_to_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let opf = opf(
            "<dc:date>2019-04-02</dc:date>",
            r#"<item id="c" href="img/my%20cover.png" media-type="image/png" properties="cover-image"/>"#,
        );
        let path = epub(
            dir.path(),
            &opf,
            &[("OEBPS/img/my cover.png", png(1000, 2000))],
        );
        let out = read(&path).unwrap();
        assert!(out.width() <= MAX_WIDTH && out.height() <= MAX_HEIGHT);
        assert_eq!(out.height(), MAX_HEIGHT);
        assert_eq!(year(&path), Some(2019));
    }

    #[test]
    fn epub2_meta_cover_and_small_images_are_not_upscaled() {
        let dir = tempfile::tempdir().unwrap();
        let opf = opf(
            r#"<meta name="cover" content="img"/><dc:date>1999</dc:date>"#,
            r#"<item id="img" href="../OEBPS/c.png" media-type="image/png"/>"#,
        );
        let path = epub(dir.path(), &opf, &[("OEBPS/c.png", png(40, 60))]);
        let out = read(&path).unwrap();
        assert_eq!((out.width(), out.height()), (40, 60));
        assert_eq!(year(&path), Some(1999));
    }

    #[test]
    fn malformed_inputs_fall_back_to_none() {
        let dir = tempfile::tempdir().unwrap();
        let missing = opf(
            "<dc:date>soon</dc:date>",
            r#"<item id="cover" href="x.png" media-type="image/png"/>"#,
        );
        let path = epub(dir.path(), &missing, &[]);
        assert_eq!(read(&path), None);
        assert_eq!(year(&path), None);

        let corrupt = opf(
            "",
            r#"<item id="cover" href="x.png" media-type="image/png"/>"#,
        );
        let path = epub(
            dir.path(),
            &corrupt,
            &[("OEBPS/x.png", b"not an image".to_vec())],
        );
        assert_eq!(read(&path), None);

        let garbage = dir.path().join("garbage.epub");
        std::fs::write(&garbage, b"nope").unwrap();
        assert_eq!(read(&garbage), None);
        assert_eq!(year(&garbage), None);
        assert_eq!(read(&dir.path().join("absent.epub")), None);
    }

    #[test]
    fn path_escape_is_rejected() {
        assert_eq!(resolve("OEBPS/a.opf", "../../x.png"), None);
        assert_eq!(resolve("a.opf", "x/../y.png").as_deref(), Some("y.png"));
    }
}
