//! Fixed-layout conversion between PDF, CBZ/CBR, EPUB and TXT, and image folders to CBZ.
//!
//! Everything is local and bounded: sources are decoded by the existing hanni-pdf and
//! hanni-comic helpers (no scripts, links or file paths), pages are adapted in memory and
//! written as plain image containers. OCR, when requested, runs the local `tesseract` binary.
mod bubbles;
mod ocr;
mod options;
mod pipeline;
mod raster;
mod session;
mod text;
mod writer;

use super::{Error, Result, fixed};
use pipeline::{Engine, Format};
use serde_json::Value;
use session::{Comic, Pdf, render_box};
use std::{
    cmp::Ordering as Cmp,
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use writer::Meta;

pub(super) use bubbles::{Block, read as lettering};
pub use options::Options;
pub(super) use raster::Raster;
pub(super) use session::Pdf as PdfSession;

const MAX_FILES: usize = 10000;
const MAX_IMAGE: u64 = 64 << 20;
/// Pixels rendered for OCR: about 290 dpi on A4.
const OCR_BOX: (u32, u32) = (2400, 3400);

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

fn extension(name: &str) -> String {
    name.trim().trim_start_matches('.').to_ascii_lowercase()
}

/// Convert verified source bytes. `from`: pdf, cbz or cbr. `to`: cbz, pdf, epub, or txt (PDF only).
///
/// Options: width, height (fit box, never enlarges), quality (JPEG 1-100), grayscale, rtl, split
/// (landscape spreads into two pages), crop (bool or tolerance), webtoon (restitch and reslice a
/// vertical strip), dither (bool or 2-16 levels), gamma, contrast, ocr, ocr_language, title, author.
pub fn convert(
    data: &[u8],
    from: &str,
    to: &str,
    options: &Value,
    cancel: &AtomicBool,
) -> Result<Vec<u8>> {
    let o = Options::parse(options)?;
    check(cancel)?;
    let (from, to) = (extension(from), extension(to));
    match (from.as_str(), to.as_str()) {
        ("pdf", "txt") => pdf_text(data, &o, cancel),
        ("pdf", "cbz" | "pdf" | "epub") => pdf_pages(data, &to, &o, cancel),
        ("cbz" | "cbr", "cbz" | "pdf" | "epub") => comic_pages(data, &to, &o, cancel, None),
        _ => Err(Error::UnsupportedExport),
    }
}

fn write(to: &str, pages: &[pipeline::Encoded], meta: &Meta) -> Result<Vec<u8>> {
    match to {
        "cbz" => writer::cbz(pages, meta),
        "pdf" => writer::pdf(pages, meta),
        "epub" => writer::epub(pages, meta),
        _ => Err(Error::UnsupportedExport),
    }
}

fn meta(o: &Options, title: &str, author: Option<String>, fallback: &str, rtl: bool) -> Meta {
    Meta {
        title: o
            .title
            .clone()
            .or_else(|| Some(title.trim().to_string()).filter(|t| !t.is_empty()))
            .unwrap_or_else(|| fallback.to_string()),
        author: o.author.clone().or(author),
        rtl,
    }
}

fn pdf_pages(data: &[u8], to: &str, o: &Options, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let mut pdf = Pdf::open(data)?;
    let (width, height) = render_box(o);
    let rtl = o.rtl.unwrap_or(false);
    let mut engine = Engine::new(o, rtl, cancel, false);
    for page in 0..pdf.pages {
        engine.check()?;
        engine.push(pdf.render(page, width, height, o.split)?)?;
    }
    let pages = engine.finish()?;
    write(
        to,
        &pages,
        &meta(o, &pdf.title, pdf.author.clone(), "Untitled", rtl),
    )
}

fn decode(data: &[u8]) -> Result<raster::Raster> {
    let mut reader = image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|_| Error::Comic)?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP)
    ) {
        return Err(Error::Comic);
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(32000);
    limits.max_image_height = Some(32000);
    limits.max_alloc = Some(768 << 20);
    reader.limits(limits);
    let img = reader.decode().map_err(|_| Error::Comic)?;
    if u64::from(img.width()) * u64::from(img.height()) > 40_000_000 {
        return Err(Error::Comic);
    }
    Ok(raster::Raster::from_image(img))
}

fn comic_pages(
    data: &[u8],
    to: &str,
    o: &Options,
    cancel: &AtomicBool,
    fallback: Option<&str>,
) -> Result<Vec<u8>> {
    let mut comic = Comic::open(data)?;
    let rtl = o.rtl.unwrap_or(comic.rtl);
    let keep = o.neutral() && to == "cbz";
    let mut engine = Engine::new(o, rtl, cancel, true);
    while let Some(page) = comic.next()? {
        engine.check()?;
        match Format::parse(&page.format) {
            Some(format) if keep => engine.keep(page.data, format, page.w, page.h)?,
            _ => engine.push(decode(&page.data)?)?,
        }
    }
    let (title, author) = (comic.title.clone(), comic.author.clone());
    comic.finish()?;
    let pages = engine.finish()?;
    write(
        to,
        &pages,
        &meta(o, &title, author, fallback.unwrap_or("Untitled"), rtl),
    )
}

fn pdf_text(data: &[u8], o: &Options, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let engine = o
        .ocr
        .then(|| crate::addons::Engine::prepare(&o.ocr_language))
        .transpose()
        .map_err(Error::Ocr)?;
    let mut pdf = Pdf::open(data)?;
    let mut pages = Vec::with_capacity(pdf.pages);
    let mut size = 0usize;
    for index in 0..pdf.pages {
        check(cancel)?;
        let (height, words) = pdf.words(index)?;
        let chars: usize = words.iter().map(|w| w.text.chars().count()).sum();
        let page = if chars < 30
            && let Some(engine) = &engine
        {
            let image = pdf.render(index, OCR_BOX.0, OCR_BOX.1, false)?;
            let (height, words) =
                ocr::recognize(engine, &image, &o.ocr_language, o.ocr_confidence, cancel)?;
            text::layout(words, height)
        } else {
            text::layout(words, height)
        };
        size += page.lines.iter().map(|l| l.text.len() + 1).sum::<usize>();
        if size > text::MAX_TEXT {
            return Err(Error::Text);
        }
        pages.push(page);
    }
    let text = text::assemble(pages);
    if text.trim().is_empty() {
        return Err(Error::Text);
    }
    Ok(text.into_bytes())
}

/// Natural order: digit runs compare by value, other characters case-insensitively.
fn natural(a: &str, b: &str) -> Cmp {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Cmp::Equal,
            (None, _) => return Cmp::Less,
            (_, None) => return Cmp::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let run = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        s.push(c);
                    }
                    s.trim_start_matches('0').to_string()
                };
                let (x, y) = (run(&mut a), run(&mut b));
                match x.len().cmp(&y.len()).then_with(|| x.cmp(&y)) {
                    Cmp::Equal => {}
                    other => return other,
                }
            }
            (Some(x), Some(y)) => {
                let (x, y) = (
                    x.to_lowercase().next().unwrap_or(x),
                    y.to_lowercase().next().unwrap_or(y),
                );
                if x != y {
                    return x.cmp(&y);
                }
                a.next();
                b.next();
            }
        }
    }
}

fn gather(dir: &Path, depth: u8, out: &mut Vec<(String, PathBuf)>, seen: &mut usize) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        *seen += 1;
        if *seen > 100_000 {
            return Err(Error::Comic);
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry.file_type()?;
        if name.starts_with('.') || kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            if depth < 4 {
                gather(&entry.path(), depth + 1, out, seen)?;
            }
        } else if kind.is_file()
            && matches!(
                extension(name.rsplit('.').next().unwrap_or("")).as_str(),
                "jpg" | "jpeg" | "png" | "webp" | "gif"
            )
        {
            out.push((entry.path().to_string_lossy().into_owned(), entry.path()));
        }
    }
    Ok(())
}

fn sniff(data: &[u8]) -> Option<Format> {
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(Format::Jpeg)
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Format::Png)
    } else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some(Format::Webp)
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some(Format::Gif)
    } else {
        None
    }
}

fn dimensions(data: &[u8], format: Format) -> Result<(u32, u32)> {
    let (w, h) = if format == Format::Gif {
        let d = data.get(6..10).ok_or(Error::Comic)?;
        (
            u32::from(u16::from_le_bytes([d[0], d[1]])),
            u32::from(u16::from_le_bytes([d[2], d[3]])),
        )
    } else {
        image::ImageReader::new(Cursor::new(data))
            .with_guessed_format()
            .map_err(|_| Error::Comic)?
            .into_dimensions()
            .map_err(|_| Error::Comic)?
    };
    if w == 0 || h == 0 || w > 32000 || h > 32000 || u64::from(w) * u64::from(h) > 40_000_000 {
        return Err(Error::Comic);
    }
    Ok((w, h))
}

/// Build a CBZ from the JPEG, PNG, WebP and GIF files in a directory (subfolders up to four levels,
/// natural order, hidden files and symbolic links skipped). Unchanged originals are stored when
/// no pixel option is set.
pub fn folder(path: &Path, options: &Value, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let o = Options::parse(options)?;
    if !fs::metadata(path)?.is_dir() {
        return Err(Error::Invalid);
    }
    let root = path.to_string_lossy().into_owned();
    let mut files = Vec::new();
    gather(path, 0, &mut files, &mut 0)?;
    if files.is_empty() || files.len() > MAX_FILES {
        return Err(Error::Comic);
    }
    let relative = |s: &str| {
        s.strip_prefix(&root)
            .unwrap_or(s)
            .trim_start_matches('/')
            .to_string()
    };
    files.sort_by(|a, b| natural(&relative(&a.0), &relative(&b.0)));
    let mut images = Vec::with_capacity(files.len());
    let mut total = 0u64;
    for (_, file) in &files {
        check(cancel)?;
        let mut data = Vec::new();
        fs::File::open(file)?
            .take(MAX_IMAGE + 1)
            .read_to_end(&mut data)?;
        total += data.len() as u64;
        if data.len() as u64 > MAX_IMAGE || total > fixed::MAX {
            return Err(Error::Comic);
        }
        let format = sniff(&data).ok_or(Error::Comic)?;
        let (w, h) = dimensions(&data, format)?;
        images.push((data, format, w, h));
    }
    let fallback = path
        .file_name()
        .map_or_else(|| "Untitled".into(), |n| n.to_string_lossy().into_owned());
    let rtl = o.rtl.unwrap_or(false);
    let mut engine = Engine::new(&o, rtl, cancel, true);
    if !o.neutral() && images.iter().any(|i| i.1 == Format::Gif) {
        // GIF decoding lives in the comic helper: round-trip through an in-memory archive.
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (i, (data, format, ..)) in images.iter().enumerate() {
            zip.start_file(
                format!("{:05}.{}", i + 1, format.ext()),
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )?;
            std::io::Write::write_all(&mut zip, data)?;
        }
        let archive = zip.finish()?.into_inner();
        return comic_pages(&archive, "cbz", &o, cancel, Some(&fallback));
    }
    for (data, format, w, h) in images {
        if o.neutral() {
            engine.keep(data, format, w, h)?;
        } else {
            engine.push(decode(&data)?)?;
        }
    }
    let pages = engine.finish()?;
    writer::cbz(&pages, &meta(&o, "", None, &fallback, rtl))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec![
            "10.png", "2.png", "B/1.png", "a/01.png", "A/2.png", "02.png",
        ];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(
            v,
            [
                "2.png", "02.png", "10.png", "a/01.png", "A/2.png", "B/1.png"
            ]
        );
    }
}
