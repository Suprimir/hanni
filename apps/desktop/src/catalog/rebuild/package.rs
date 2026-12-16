//! EPUB 3 writer for the paragraph model (with an EPUB 2 NCX for old readers).
use super::{
    Error, OUTPUT_LIMIT, Result,
    chapters::Brk,
    check, escape,
    options::Options,
    outline::{self, Flat},
    text::Model,
};
use std::{
    io::{Cursor, Write},
    ops::Range,
    sync::atomic::AtomicBool,
    time::{SystemTime, UNIX_EPOCH},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const STYLE: &str = "body{line-height:1.45}p{margin:0 0 .7em;text-indent:0}h1,h2,h3,h4,h5,h6{line-height:1.2;margin:1.4em 0 .6em;page-break-after:avoid}";

pub(super) fn now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Paragraph ranges, one per content document.
pub(super) fn layout(model: &Model, o: &Options) -> Vec<Range<usize>> {
    let mut files = Vec::new();
    let (mut start, mut size, mut body) = (0, 0, false);
    for (i, p) in model.paras.iter().enumerate() {
        let opens =
            p.heading.as_ref().is_some_and(|h| h.level <= o.split_level) && p.brk != Brk::Never;
        let cut = p.brk == Brk::Force || opens || (size >= o.max_file_bytes && p.heading.is_none());
        if i > start && cut && body {
            files.push(start..i);
            (start, size, body) = (i, 0, false);
        }
        size += p.text.len() + 16;
        body |= p.heading.is_none();
    }
    files.push(start..model.paras.len());
    files
}

pub(super) struct Entry {
    pub at: usize,
    pub level: u8,
    pub label: String,
    pub file: usize,
}
pub(super) fn entries(model: &Model, files: &[Range<usize>]) -> Vec<Entry> {
    let mut out = Vec::new();
    for (file, range) in files.iter().enumerate() {
        for i in range.clone() {
            if let Some(h) = &model.paras[i].heading {
                out.push(Entry {
                    at: i,
                    level: h.level,
                    label: h.label.clone(),
                    file,
                });
            }
        }
    }
    out
}

fn depth(t: &outline::Tree, ids: &[usize]) -> usize {
    ids.iter()
        .map(|i| 1 + depth(t, &t.items[*i].children))
        .max()
        .unwrap_or(0)
}

pub(super) fn write(model: &Model, o: &Options, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let files = layout(model, o);
    if files.len() > 9_000 {
        return Err(Error::TooManyHeadings);
    }
    let title = o.title.clone().unwrap_or_else(|| "Untitled".into());
    let lang = o.language.clone().unwrap_or_else(|| "und".into());
    let uid = o
        .identifier
        .clone()
        .unwrap_or_else(|| format!("urn:uuid:{}", uuid::Uuid::new_v4()));
    let modified = o.modified.clone().unwrap_or_else(now);
    let name = |n: usize| format!("c{:04}.xhtml", n + 1);
    let head = |t: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\"><head><meta charset=\"utf-8\"/><title>{}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/></head><body>",
            escape(t)
        )
    };
    let mut flat = Vec::new();
    let mut ordinal = 0;
    let mut pages = Vec::with_capacity(files.len());
    for (n, range) in files.iter().enumerate() {
        check(cancel)?;
        let mut body = String::new();
        let mut page_title = None;
        for p in &model.paras[range.clone()] {
            match &p.heading {
                Some(h) => {
                    ordinal += 1;
                    let id = format!("h{ordinal}");
                    body.push_str(&format!(
                        "<h{0} id=\"{id}\">{1}</h{0}>\n",
                        h.level,
                        escape(&p.text)
                    ));
                    page_title.get_or_insert_with(|| h.label.clone());
                    flat.push(Flat {
                        level: h.level,
                        label: h.label.clone(),
                        href: format!("{}#{id}", name(n)),
                    });
                }
                None => body.push_str(&format!(
                    "<p>{}</p>\n",
                    escape(&p.text).replace('\n', "<br/>")
                )),
            }
        }
        pages.push((head(page_title.as_deref().unwrap_or(&title)), body));
    }
    if o.flat || flat.is_empty() {
        flat = vec![Flat {
            level: 1,
            label: title.clone(),
            href: name(0),
        }];
    }
    let tree = outline::tree(flat, o.hierarchy);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = stored.compression_method(CompressionMethod::Deflated);
    zip.start_file("mimetype", stored)?;
    zip.write_all(b"application/epub+zip")?;
    zip.start_file("META-INF/container.xml", deflated)?;
    zip.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#)?;
    let mut manifest = String::new();
    let mut spine = String::new();
    for n in 0..pages.len() {
        manifest.push_str(&format!(
            "<item id=\"c{n}\" href=\"{}\" media-type=\"application/xhtml+xml\"/>",
            name(n)
        ));
        spine.push_str(&format!("<itemref idref=\"c{n}\"/>"));
    }
    let creator = o
        .author
        .as_ref()
        .map(|a| format!("<dc:creator>{}</dc:creator>", escape(a)))
        .unwrap_or_default();
    zip.start_file("OEBPS/content.opf", deflated)?;
    write!(
        zip,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"uid\">{}</dc:identifier><dc:title>{}</dc:title>{creator}<dc:language>{lang}</dc:language><meta property=\"dcterms:modified\">{modified}</meta></metadata><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/><item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>{manifest}</manifest><spine toc=\"ncx\">{spine}</spine></package>",
        escape(&uid),
        escape(&title)
    )?;
    zip.start_file("OEBPS/nav.xhtml", deflated)?;
    write!(
        zip,
        "{}<nav epub:type=\"toc\" id=\"toc\"><h1>{}</h1>{}</nav></body></html>",
        head(&title),
        escape(&title),
        outline::nav_list(&tree)
    )?;
    zip.start_file("OEBPS/toc.ncx", deflated)?;
    write!(
        zip,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\"><head><meta name=\"dtb:uid\" content=\"{}\"/><meta name=\"dtb:depth\" content=\"{}\"/><meta name=\"dtb:totalPageCount\" content=\"0\"/><meta name=\"dtb:maxPageNumber\" content=\"0\"/></head><docTitle><text>{}</text></docTitle><navMap>{}</navMap></ncx>",
        escape(&uid),
        depth(&tree, &tree.roots).max(1),
        escape(&title),
        outline::ncx_points(&tree)
    )?;
    zip.start_file("OEBPS/style.css", deflated)?;
    zip.write_all(STYLE.as_bytes())?;
    for (n, (top, body)) in pages.iter().enumerate() {
        zip.start_file(format!("OEBPS/{}", name(n)), deflated)?;
        zip.write_all(top.as_bytes())?;
        zip.write_all(body.as_bytes())?;
        zip.write_all(b"</body></html>")?;
    }
    let bytes = zip.finish()?.into_inner();
    if bytes.len() > OUTPUT_LIMIT {
        return Err(Error::Text);
    }
    Ok(bytes)
}
