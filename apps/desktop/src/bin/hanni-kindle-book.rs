//! One-shot, bounded Mobipocket/KF8 decoder. No paths, files or network APIs.
use boko::{Book, Format};
use std::collections::HashSet;
use std::io::{self, Cursor, Read, Write};

const LIMIT: u64 = 64 << 20;
fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
}
fn format(bytes: &[u8]) -> Option<Format> {
    if bytes.get(60..68)? != b"BOOKMOBI" {
        return None;
    }
    let n = u16::from_be_bytes(bytes.get(76..78)?.try_into().ok()?) as usize;
    if n < 2 {
        return None;
    }
    let mut prev = 78 + n * 8 - 1;
    let mut boundary = false;
    let mut kind = Format::Mobi;
    for i in 0..n {
        let start = u32_at(bytes, 78 + 8 * i)?;
        let end = if i + 1 == n {
            bytes.len()
        } else {
            u32_at(bytes, 86 + 8 * i)?
        };
        let record = bytes.get(start..end)?;
        if start <= prev {
            return None;
        }
        // A joint MOBI/KF8 container has a second header after BOUNDARY.
        // Reject encryption on either rendition before invoking the importer.
        if i == 0 || boundary {
            if record.get(16..20)? != b"MOBI"
                || record.get(12..14)? != [0, 0]
                || u32_at(record, 4)? > 256 << 20
            {
                return None;
            }
            match u32_at(record, 36)? {
                1..=7 if i == 0 => {}
                8 => kind = Format::Azw3,
                _ => return None,
            }
        }
        boundary = record.starts_with(b"BOUNDARY");
        prev = start;
    }
    (!boundary).then_some(kind)
}
// The normalized MOBI writer can omit an unreferenced cover. KF8 targets
// can retain synthetic aid fragments for elements that already have an ID.
// Edit only the generated package, preserving all other compressed entries.
fn finish_epub(book: &Book, bytes: Vec<u8>) -> Option<Vec<u8>> {
    use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};
    let mut zip = ZipArchive::new(Cursor::new(&bytes)).ok()?;
    let mut opf = String::new();
    zip.by_name("OEBPS/content.opf")
        .ok()?
        .read_to_string(&mut opf)
        .ok()?;
    let mut extra = None;
    if let Some(path) = &book.metadata().cover_image
        && !opf.contains("properties=\"cover-image\"")
    {
        let data = book.load_asset(path).ok()?;
        let (ext, mime) = match image::guess_format(&data).ok()? {
            image::ImageFormat::Jpeg => ("jpg", "image/jpeg"),
            image::ImageFormat::Png => ("png", "image/png"),
            image::ImageFormat::Gif => ("gif", "image/gif"),
            image::ImageFormat::WebP => ("webp", "image/webp"),
            _ => return Some(bytes),
        };
        let name = format!("hanni-cover.{ext}");
        opf=opf.replacen("</metadata>","<meta name=\"cover\" content=\"hanni-cover\"/>\n  </metadata>",1)
            .replacen("</manifest>",&format!("<item id=\"hanni-cover\" href=\"{name}\" media-type=\"{mime}\" properties=\"cover-image\"/>\n  </manifest>"),1);
        extra = Some((format!("OEBPS/{name}"), data));
    }
    let mut nav = String::new();
    zip.by_name("OEBPS/nav.xhtml")
        .ok()?
        .read_to_string(&mut nav)
        .ok()?;
    let mut missing = HashSet::new();
    let mut last = String::new();
    let mut html = String::new();
    for node in roxmltree::Document::parse(&nav.replace("<!DOCTYPE html>", ""))
        .ok()?
        .descendants()
    {
        let Some(href) = node.attribute("href") else {
            continue;
        };
        let Some((path, id)) = href.split_once("#aid-") else {
            continue;
        };
        if path != last {
            html.clear();
            zip.by_name(&format!("OEBPS/{path}"))
                .ok()?
                .read_to_string(&mut html)
                .ok()?;
            last = path.to_string();
        }
        if !html.contains(&format!("id=\"aid-{id}\"")) && !html.contains(&format!("id='aid-{id}'"))
        {
            missing.insert(href.to_owned());
        }
    }
    if extra.is_none() && missing.is_empty() {
        return Some(bytes);
    }
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for i in 0..zip.len() {
        let mut item = zip.by_index(i).ok()?;
        let name = item.name().ok()?.into_owned();
        match name.as_str() {
            "OEBPS/content.opf" => {
                writer.start_file(name, options).ok()?;
                writer.write_all(opf.as_bytes()).ok()?;
            }
            path if !missing.is_empty()
                && (path == "OEBPS/nav.xhtml"
                    || path == "OEBPS/toc.ncx"
                    || path.starts_with("OEBPS/part") && path.ends_with(".html")) =>
            {
                // KF8 can use the same synthetic destination in chapter links
                // and in the table of contents. Resolve both to the chapter.
                let mut text = String::new();
                item.read_to_string(&mut text).ok()?;
                let fixed = fix_links(&text, &missing);
                writer.start_file(name, options).ok()?;
                writer.write_all(fixed.as_bytes()).ok()?;
            }
            _ => writer.raw_copy_file(item).ok()?,
        }
    }
    if let Some((name, data)) = extra {
        writer
            .start_file(
                name,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )
            .ok()?;
        writer.write_all(&data).ok()?;
    }
    Some(writer.finish().ok()?.into_inner())
}

// The exporter supplies the HTML and NCX wrappers. Skip their doctypes and
// edit only link attributes, preserving literal text, markup and valid IDs.
fn fix_links(text: &str, missing: &HashSet<String>) -> String {
    let start = text
        .find("<html")
        .or_else(|| text.find("<ncx"))
        .unwrap_or(0);
    let Ok(doc) = roxmltree::Document::parse(&text[start..]) else {
        return text.to_owned();
    };
    let mut result = String::new();
    let mut cursor = 0;
    for node in doc.descendants() {
        let key = match node.tag_name().name() {
            "a" => "href",
            "content" => "src",
            _ => continue,
        };
        if let Some(attr) = node.attribute_node(key)
            && missing.contains(attr.value())
        {
            let range = attr.range_value();
            let value = &text[start + range.start..start + range.end];
            if let Some(fragment) = value.find("#aid-") {
                result.push_str(&text[cursor..start + range.start + fragment]);
                cursor = start + range.end;
            }
        }
    }
    result.push_str(&text[cursor..]);
    result
}

#[test]
fn only_missing_synthetic_link_targets_fall_back_to_the_chapter() {
    let missing = HashSet::from(["part0001.html#aid-001O".to_string()]);
    let chapter = r#"<html><body><p> href="part0001.html#aid-001O"</p><a href="part0001.html#aid-001O">Go</a><a href="part0001.html#fin">End</a></body></html>"#;
    assert_eq!(
        fix_links(chapter, &missing),
        chapter.replace(r#"#aid-001O">Go"#, r#"">Go"#)
    );
    let toc = r#"<!DOCTYPE ncx><ncx><content src="part0001.html#aid-001O"/></ncx>"#;
    assert_eq!(fix_links(toc, &missing), toc.replace("#aid-001O", ""));
}

fn run() -> Option<()> {
    let mut data = Vec::new();
    io::stdin().take(LIMIT + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 > LIMIT {
        return None;
    }
    let kind = format(&data)?;
    let book = Book::from_bytes(&data, kind).ok()?;
    if !(1..=10000).contains(&book.spine().len()) {
        return None;
    }
    let meta = book.metadata();
    let mut out = io::stdout().lock();
    match std::env::args().nth(1)?.as_str() {
        "info" => {
            let sample = book
                .toc()
                .iter()
                .take(5)
                .map(|t| t.title.chars().take(90).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n");
            let info = serde_json::json!({"title":meta.title,"author":meta.authors.first(),"pages":book.spine().len(),"sample":sample});
            out.write_all(info.to_string().as_bytes()).ok()?;
        }
        "cover" => {
            let bytes = book.load_asset(meta.cover_image.as_deref()?).ok()?;
            if bytes.len() > 16 << 20 {
                return None;
            }
            out.write_all(&bytes).ok()?;
        }
        "epub" => {
            let mut dest = Cursor::new(Vec::new());
            use boko::export::{EpubConfig, EpubExporter, Exporter};
            // MOBI6 carries legacy HTML and proprietary page-break tags.
            // KF8 already has XHTML and publisher styles worth retaining.
            EpubExporter::new()
                .with_config(EpubConfig {
                    normalize: matches!(kind, Format::Mobi),
                    ..Default::default()
                })
                .export(&book, &mut dest)
                .ok()?;
            if dest.get_ref().len() as u64 > LIMIT {
                return None;
            }
            let epub = finish_epub(&book, dest.into_inner())?;
            if epub.len() as u64 > LIMIT {
                return None;
            }
            out.write_all(&epub).ok()?;
        }
        _ => return None,
    }
    Some(())
}
fn main() {
    #[cfg(target_os = "linux")]
    {
        let limit = libc::rlimit {
            rlim_cur: 1536 << 20,
            rlim_max: 1536 << 20,
        };
        // SAFETY: limit is initialized and lives through the call. Both
        // controls apply only to this short-lived decoder process.
        unsafe {
            if libc::setrlimit(libc::RLIMIT_AS, &limit) != 0 {
                std::process::exit(1)
            }
            libc::alarm(45);
        }
    }
    if run().is_none() {
        std::process::exit(2)
    }
}
