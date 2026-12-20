//! Bounded, offline volume splitting and illustrated Kindle output for normalized CBZ comics.
//!
//! Input is trusted only as far as the limits below: entry count, declared and
//! actual sizes, names and image headers are all checked before use.
use super::{Error, Result};
use boko::{Book, Format};
use serde_json::Value;
use std::{
    cmp::Ordering,
    fmt::Write as _,
    io::{Cursor, Read, Write},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAX_ENTRIES: usize = 10_010;
const MAX_PAGES: usize = 10_000;
const MAX_PAGE: u64 = 64 * 1024 * 1024;
const MAX_TOTAL: u64 = super::fixed::MAX_CBZ_UNPACKED;
const MAX_INFO: u64 = 1024 * 1024;
const MAX_SIDE: u32 = 16_384;
const MAX_PIXELS: u64 = 100_000_000;
const MAX_AZW3: u64 = 64 * 1024 * 1024;

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

fn run(s: &[u8]) -> &[u8] {
    let n = s.iter().take_while(|b| b.is_ascii_digit()).count();
    let digits = &s[..n];
    let zeros = digits.iter().take_while(|b| **b == b'0').count();
    &digits[zeros..]
}

/// Compare names with digit runs ordered by value, so `2.jpg` precedes `10.jpg`.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let (ra, rb) = (run(a), run(b));
                let order = ra.len().cmp(&rb.len()).then_with(|| ra.cmp(rb));
                if order != Ordering::Equal {
                    return order;
                }
                let skip = |s: &[u8]| s.iter().take_while(|b| b.is_ascii_digit()).count();
                (a, b) = (&a[skip(a)..], &b[skip(b)..]);
            }
            (Some(x), Some(y)) => {
                let order = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                (a, b) = (&a[1..], &b[1..]);
            }
        }
    }
}

fn extension(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "jpg" | "jpeg" => "jpg",
        "png" => "png",
        "gif" => "gif",
        "webp" => "webp",
        _ => return None,
    })
}

fn safe(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains(['\\', '\0'])
        && name.split('/').all(|part| part != "..")
}

/// Simple leaf elements of ComicInfo.xml, in source order.
#[derive(Default)]
struct Info {
    fields: Vec<(String, String)>,
}

impl Info {
    fn get(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, v)| k == name && !v.is_empty())
            .map(|(_, v)| v.as_str())
    }

    fn rtl(&self) -> bool {
        self.get("Manga")
            .is_some_and(|m| m.to_ascii_lowercase().contains("righttoleft"))
    }
}

fn info(xml: &str) -> Info {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Info::default();
    };
    let fields = doc
        .root_element()
        .children()
        .filter(|n| n.is_element() && n.children().all(|c| c.is_text()))
        .filter_map(|n| {
            let name = n.tag_name().name();
            let ok = !name.is_empty()
                && name.len() <= 64
                && name.bytes().all(|b| b.is_ascii_alphanumeric());
            let text: String = n
                .text()
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_control())
                .take(2048)
                .collect();
            ok.then(|| (name.to_string(), text.trim().to_string()))
        })
        .take(256)
        .collect();
    Info { fields }
}

struct Comic<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    pages: Vec<(usize, String)>,
    info: Info,
    total: u64,
}

impl<'a> Comic<'a> {
    fn open(data: &'a [u8]) -> Result<Self> {
        let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|_| Error::Comic)?;
        if zip.len() > MAX_ENTRIES {
            return Err(Error::Comic);
        }
        let (mut pages, mut declared, mut info_at) = (Vec::new(), 0u64, None);
        for i in 0..zip.len() {
            let entry = zip.by_index_raw(i).map_err(|_| Error::Comic)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().map_err(|_| Error::Comic)?.into_owned();
            if !safe(&name) {
                return Err(Error::Comic);
            }
            if name.eq_ignore_ascii_case("ComicInfo.xml") {
                if entry.size() > MAX_INFO {
                    return Err(Error::Comic);
                }
                info_at = Some(i);
                continue;
            }
            let base = name.rsplit('/').next().unwrap_or("");
            if name.starts_with("__MACOSX/") || base.starts_with('.') || extension(base).is_none() {
                continue;
            }
            if entry.size() > MAX_PAGE || entry.encrypted() {
                return Err(Error::Comic);
            }
            declared = declared.saturating_add(entry.size());
            if declared > MAX_TOTAL {
                return Err(Error::Comic);
            }
            pages.push((i, name));
        }
        if pages.is_empty() || pages.len() > MAX_PAGES {
            return Err(Error::Comic);
        }
        pages.sort_by(|a, b| natural(&a.1, &b.1).then(a.0.cmp(&b.0)));
        let info = match info_at {
            Some(i) => {
                let mut xml = String::new();
                zip.by_index(i)
                    .map_err(|_| Error::Comic)?
                    .take(MAX_INFO + 1)
                    .read_to_string(&mut xml)
                    .map_err(|_| Error::Comic)?;
                if xml.len() as u64 > MAX_INFO {
                    return Err(Error::Comic);
                }
                info(&xml)
            }
            None => Info::default(),
        };
        Ok(Self {
            zip,
            pages,
            info,
            total: 0,
        })
    }

    /// Read page `n` in reading order, enforcing the real (not declared) size.
    fn read(&mut self, n: usize) -> Result<(Vec<u8>, &'static str)> {
        let (index, name) = &self.pages[n];
        let ext = extension(name).ok_or(Error::Comic)?;
        let entry = self.zip.by_index(*index).map_err(|_| Error::Comic)?;
        let mut out = Vec::new();
        entry
            .take(MAX_PAGE + 1)
            .read_to_end(&mut out)
            .map_err(|_| Error::Comic)?;
        self.total += out.len() as u64;
        if out.len() as u64 > MAX_PAGE || self.total > MAX_TOTAL || out.is_empty() {
            return Err(Error::Comic);
        }
        Ok((out, ext))
    }
}

fn xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn put(zip: &mut ZipWriter<Cursor<Vec<u8>>>, name: &str, data: &[u8], stored: bool) -> Result<()> {
    let method = if stored {
        CompressionMethod::Stored
    } else {
        CompressionMethod::Deflated
    };
    zip.start_file(
        name,
        SimpleFileOptions::default().compression_method(method),
    )?;
    zip.write_all(data)?;
    Ok(())
}

fn width(count: usize) -> usize {
    count.to_string().len().max(4)
}

/// Split a normalized CBZ into volumes of at most `pages` pages, in reading order.
///
/// Every volume is a self-contained CBZ with renumbered pages and a ComicInfo
/// that keeps the source fields and adds Volume, Count and PageCount. A source
/// that already fits is returned as its only volume, byte for byte.
pub fn split(data: &[u8], pages: usize, cancel: &AtomicBool) -> Result<Vec<Vec<u8>>> {
    if pages == 0 || pages > MAX_PAGES {
        return Err(Error::Invalid);
    }
    check(cancel)?;
    let mut comic = Comic::open(data)?;
    let count = comic.pages.len();
    if count <= pages {
        return Ok(vec![data.to_vec()]);
    }
    let volumes = count.div_ceil(pages);
    let mut out = Vec::with_capacity(volumes);
    for volume in 0..volumes {
        let range = volume * pages..count.min((volume + 1) * pages);
        let digits = width(range.len());
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (n, page) in range.clone().enumerate() {
            check(cancel)?;
            let (bytes, ext) = comic.read(page)?;
            put(&mut zip, &format!("{:0digits$}.{ext}", n + 1), &bytes, true)?;
        }
        let mut meta = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<ComicInfo>");
        let skip = ["Volume", "Count", "PageCount", "Title"];
        for (key, value) in &comic.info.fields {
            if !skip.contains(&key.as_str()) && !value.is_empty() {
                let _ = write!(meta, "<{key}>{}</{key}>", xml(value));
            }
        }
        if let Some(title) = comic.info.get("Title") {
            let _ = write!(
                meta,
                "<Title>{}</Title>",
                xml(&format!("{title}, Vol. {}", volume + 1))
            );
        }
        let _ = write!(
            meta,
            "<Volume>{}</Volume><Count>{volumes}</Count><PageCount>{}</PageCount>",
            volume + 1,
            range.len()
        );
        meta.push_str("</ComicInfo>\n");
        put(&mut zip, "ComicInfo.xml", meta.as_bytes(), false)?;
        out.push(zip.finish()?.into_inner());
    }
    Ok(out)
}

struct Page {
    data: Vec<u8>,
    ext: &'static str,
    mime: &'static str,
    w: u32,
    h: u32,
}

fn dimensions(w: u32, h: u32) -> Result<()> {
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || u64::from(w) * u64::from(h) > MAX_PIXELS
    {
        return Err(Error::Comic);
    }
    Ok(())
}

/// Validate an image header and return a Kindle-safe encoding: JPEG, PNG and GIF
/// pass through unchanged; WebP is flattened onto white and stored as JPEG.
fn prepare(data: Vec<u8>) -> Result<Page> {
    use image::{ImageDecoder, ImageEncoder, ImageFormat};
    let format = image::guess_format(&data).map_err(|_| Error::Comic)?;
    match format {
        ImageFormat::Gif => {
            let head = data.get(..10).ok_or(Error::Comic)?;
            let (w, h) = (
                u32::from(u16::from_le_bytes([head[6], head[7]])),
                u32::from(u16::from_le_bytes([head[8], head[9]])),
            );
            dimensions(w, h)?;
            Ok(Page {
                data,
                ext: "gif",
                mime: "image/gif",
                w,
                h,
            })
        }
        ImageFormat::Jpeg | ImageFormat::Png => {
            let reader = image::ImageReader::with_format(Cursor::new(&data), format);
            let (w, h) = reader.into_dimensions().map_err(|_| Error::Comic)?;
            dimensions(w, h)?;
            let (ext, mime) = if format == ImageFormat::Png {
                ("png", "image/png")
            } else {
                ("jpg", "image/jpeg")
            };
            Ok(Page {
                data,
                ext,
                mime,
                w,
                h,
            })
        }
        ImageFormat::WebP => {
            let decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(&data))
                .map_err(|_| Error::Comic)?;
            let (w, h) = decoder.dimensions();
            dimensions(w, h)?;
            let decoded = image::DynamicImage::from_decoder(decoder).map_err(|_| Error::Comic)?;
            let gray = !decoded.color().has_color();
            let rgba = decoded.to_rgba8();
            let mut flat = Vec::with_capacity(rgba.pixels().len() * if gray { 1 } else { 3 });
            for p in rgba.pixels() {
                let a = u32::from(p[3]);
                let mix = |c: u8| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8;
                if gray {
                    flat.push(mix(p[0]));
                } else {
                    flat.extend([mix(p[0]), mix(p[1]), mix(p[2])]);
                }
            }
            let kind = if gray {
                image::ExtendedColorType::L8
            } else {
                image::ExtendedColorType::Rgb8
            };
            let mut out = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92)
                .write_image(&flat, w, h, kind)
                .map_err(|_| Error::Comic)?;
            Ok(Page {
                data: out,
                ext: "jpg",
                mime: "image/jpeg",
                w,
                h,
            })
        }
        _ => Err(Error::Comic),
    }
}

fn text(options: &Value, key: &str) -> Result<Option<String>> {
    match options.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let s: String = s.chars().filter(|c| !c.is_control()).take(512).collect();
            let s = s.trim();
            Ok((!s.is_empty()).then(|| s.to_string()))
        }
        Some(_) => Err(Error::Invalid),
    }
}

fn illustrated_epub(
    pages: &[Page],
    title: &str,
    author: Option<&str>,
    rtl: bool,
    id: &str,
) -> Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    put(&mut zip, "mimetype", b"application/epub+zip", true)?;
    put(
        &mut zip,
        "META-INF/container.xml",
        b"<?xml version=\"1.0\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>\n",
        false,
    )?;
    let digits = width(pages.len());
    let step = (pages.len() / 100).max(1);
    let (mut manifest, mut spine, mut toc) = (String::new(), String::new(), String::new());
    for (i, p) in pages.iter().enumerate() {
        let id = format!("p{:0digits$}", i + 1);
        let image = format!("images/{id}.{}", p.ext);
        let cover = if i == 0 {
            " properties=\"cover-image\""
        } else {
            ""
        };
        let _ = writeln!(
            manifest,
            "<item id=\"{id}\" href=\"{id}.xhtml\" media-type=\"application/xhtml+xml\"/>"
        );
        let _ = writeln!(
            manifest,
            "<item id=\"i{id}\" href=\"{image}\" media-type=\"{}\"{cover}/>",
            p.mime
        );
        let _ = writeln!(spine, "<itemref idref=\"{id}\"/>");
        if i % step == 0 {
            let _ = writeln!(toc, "<li><a href=\"{id}.xhtml\">Page {}</a></li>", i + 1);
        }
        let page = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><meta charset=\"utf-8\"/><title>Page {n}</title><meta name=\"viewport\" content=\"width={w}, height={h}\"/><style>html,body{{margin:0;padding:0}}div{{text-align:center;margin:0;padding:0}}img{{max-width:100%;max-height:100%}}</style></head><body><div><img src=\"{image}\" alt=\"Page {n}\"/></div></body></html>\n",
            n = i + 1,
            w = p.w,
            h = p.h
        );
        put(
            &mut zip,
            &format!("OEBPS/{id}.xhtml"),
            page.as_bytes(),
            false,
        )?;
        put(&mut zip, &format!("OEBPS/{image}"), &p.data, true)?;
    }
    let nav = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><meta charset=\"utf-8\"/><title>{t}</title></head><body><nav epub:type=\"toc\"><ol>\n{toc}</ol></nav></body></html>\n",
        t = xml(title)
    );
    put(&mut zip, "OEBPS/nav.xhtml", nav.as_bytes(), false)?;
    let creator = author.map_or(String::new(), |a| {
        format!("<dc:creator>{}</dc:creator>", xml(a))
    });
    let direction = if rtl {
        " page-progression-direction=\"rtl\""
    } else {
        ""
    };
    let first = format!("ip{:0digits$}", 1);
    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"id\">urn:hanni:{id}</dc:identifier><dc:title>{t}</dc:title>{creator}<dc:language>en</dc:language><meta property=\"dcterms:modified\">2000-01-01T00:00:00Z</meta><meta name=\"cover\" content=\"{first}\"/></metadata><manifest>\n<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n{manifest}</manifest><spine{direction}>\n{spine}</spine></package>\n",
        t = xml(title)
    );
    put(&mut zip, "OEBPS/content.opf", opf.as_bytes(), false)?;
    Ok(zip.finish()?.into_inner())
}

/// Convert a normalized CBZ to an illustrated KF8 (AZW3) with one image per page.
///
/// `options` may carry `title`, `author` and `rtl`; otherwise ComicInfo.xml
/// supplies them. `hash` is the source SHA-256 (hex) used as the thumbnail key.
pub fn kindle(data: &[u8], hash: &str, options: &Value, cancel: &AtomicBool) -> Result<Vec<u8>> {
    if hash.len() < 10 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::Invalid);
    }
    if !matches!(options, Value::Null | Value::Object(_)) {
        return Err(Error::Invalid);
    }
    let rtl_option = match options.get("rtl") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(_) => return Err(Error::Invalid),
    };
    let (title_option, author_option) = (text(options, "title")?, text(options, "author")?);
    check(cancel)?;
    let mut comic = Comic::open(data)?;
    let title = title_option
        .or_else(|| comic.info.get("Title").map(str::to_string))
        .unwrap_or_else(|| "Comic".into());
    let author = author_option.or_else(|| comic.info.get("Writer").map(str::to_string));
    let rtl = rtl_option.unwrap_or_else(|| comic.info.rtl());
    let mut pages = Vec::with_capacity(comic.pages.len());
    for n in 0..comic.pages.len() {
        check(cancel)?;
        let (bytes, _) = comic.read(n)?;
        pages.push(prepare(bytes)?);
    }
    let epub = illustrated_epub(
        &pages,
        &title,
        author.as_deref(),
        rtl,
        &hash[..10].to_ascii_lowercase(),
    )?;
    let count = pages.len();
    drop(pages);
    check(cancel)?;
    let source = Book::from_bytes(&epub, Format::Epub).map_err(|_| Error::KindleFormat)?;
    if source.spine().len() != count || source.metadata().cover_image.is_none() {
        return Err(Error::KindleFormat);
    }
    let mut file = tempfile::tempfile()?;
    source
        .export(Format::Azw3, &mut file)
        .map_err(|_| Error::KindleFormat)?;
    drop((source, epub));
    check(cancel)?;
    if file.metadata()?.len() > MAX_AZW3 {
        return Err(Error::KindleLimit);
    }
    super::azw3::assign_key(&mut file, hash)?;
    let mut out = Vec::new();
    {
        use std::io::Seek;
        file.rewind()?;
        (&mut file).take(MAX_AZW3 + 1).read_to_end(&mut out)?;
    }
    if out.len() as u64 > MAX_AZW3 {
        return Err(Error::KindleLimit);
    }
    let result = Book::from_bytes(&out, Format::Azw3).map_err(|_| Error::KindleFormat)?;
    let images = result
        .list_assets()
        .iter()
        .filter(|a| {
            result
                .load_asset(a)
                .is_ok_and(|d| image::guess_format(&d).is_ok())
        })
        .count();
    if result.spine().is_empty() || result.metadata().cover_image.is_none() || images < count {
        return Err(Error::KindleFormat);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::natural;
    use std::cmp::Ordering;

    #[test]
    fn natural_order_compares_digit_runs_by_value() {
        assert_eq!(natural("2.jpg", "10.jpg"), Ordering::Less);
        assert_eq!(natural("a/002.png", "a/2.png"), Ordering::Equal);
        assert_eq!(natural("B1", "a2"), Ordering::Greater);
    }
}
