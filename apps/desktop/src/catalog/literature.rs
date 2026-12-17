//! Reflowable formats backed by the same verified EPUB reader.
use super::{
    Catalog, Error, Result,
    azw3::parse_epub,
    conversion::{Preview, check},
    fiction,
    storage::preflight,
};
use crate::layout::BookFormat;
use std::{
    fs::File,
    io::{Cursor, Read, Write},
    path::Path,
    sync::atomic::AtomicBool,
};
use tempfile::NamedTempFile;
use uuid::Uuid;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAX: u64 = 64 << 20;

pub(super) fn format(path: &Path) -> Option<BookFormat> {
    let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    if name.ends_with(".html") {
        Some(BookFormat::Html)
    } else if name.ends_with(".htm") {
        Some(BookFormat::Htm)
    } else if name.ends_with(".rtf") {
        Some(BookFormat::Rtf)
    } else if name.ends_with(".docx") {
        Some(BookFormat::Docx)
    } else if name.ends_with(".fb2.zip") {
        Some(BookFormat::FictionZip)
    } else if name.ends_with(".fb2") {
        Some(BookFormat::FictionBook)
    } else if name.ends_with(".kepub") || name.ends_with(".kepub.epub") {
        Some(BookFormat::Kepub)
    } else {
        None
    }
}

pub fn document(path: &Path) -> bool {
    matches!(
        format(path),
        Some(BookFormat::Html | BookFormat::Htm | BookFormat::Rtf | BookFormat::Docx)
    )
}
pub(super) fn document_epub(data: &[u8], path: &Path, modified: &str) -> Result<Vec<u8>> {
    let extension = format(path).ok_or(Error::Document)?.extension();
    let fallback = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut header = serde_json::to_vec(&(fallback, modified)).map_err(|_| Error::Document)?;
    header.push(b'\n');
    super::decoder::Decoder::Document.decode(data, extension, &header, MAX)
}

pub fn fiction(path: &Path) -> bool {
    matches!(
        format(path),
        Some(BookFormat::FictionBook | BookFormat::FictionZip)
    )
}

fn bounded(input: impl Read) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    input
        .take(MAX + 1)
        .read_to_end(&mut data)
        .map_err(|_| Error::Literature)?;
    if data.len() as u64 > MAX {
        return Err(Error::Literature);
    }
    Ok(data)
}

pub(super) fn xml(data: Vec<u8>, path: &Path) -> Result<Vec<u8>> {
    if !matches!(format(path), Some(BookFormat::FictionZip)) {
        return Ok(data);
    }
    let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|_| Error::Literature)?;
    if zip.len() > 128 {
        return Err(Error::Literature);
    }
    let mut result = None;
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(|_| Error::Literature)?;
        if file.enclosed_name().is_none() || file.is_symlink() {
            return Err(Error::Literature);
        }
        if file.is_dir() {
            continue;
        }
        let name = file.name().map_err(|_| Error::Literature)?;
        if result.is_some() || !name.to_ascii_lowercase().ends_with(".fb2") || file.size() > MAX {
            return Err(Error::Literature);
        }
        result = Some(bounded(file)?);
    }
    result.ok_or(Error::Literature)
}

pub fn publication_year(path: &Path) -> Option<u16> {
    fiction::publication_year(&xml(bounded(File::open(path).ok()?).ok()?, path).ok()?)
}
pub fn cover(path: &Path) -> Result<Vec<u8>> {
    fiction::cover(&xml(bounded(File::open(path)?)?, path)?)
}

impl Catalog {
    pub(super) fn modification_time(&self) -> Result<String> {
        Ok(self
            .db
            .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ','now')", [], |row| {
                row.get(0)
            })?)
    }
    pub(super) fn literature_preview(
        &self,
        input: &mut File,
        path: &Path,
    ) -> Result<hanni_core::Preview> {
        let data = bounded(input).map_err(|e| if document(path) { Error::Document } else { e })?;
        let book = if document(path) {
            document_epub(&data, path, &self.modification_time()?)?
        } else if fiction(path) {
            fiction::epub(
                &xml(data, path)?,
                &AtomicBool::new(false),
                &self.modification_time()?,
            )?
        } else {
            data
        };
        if book.len() as u64 > MAX {
            return Err(Error::Literature);
        }
        parse_epub(&book).map_err(|_| {
            if document(path) {
                Error::Document
            } else {
                Error::Literature
            }
        })?;
        hanni_core::preview(
            &crate::metadata_reader(),
            &mut Cursor::new(book),
            &path.file_stem().unwrap_or_default().to_string_lossy(),
        )
        .map_err(|_| Error::Literature)
    }
}

// Drop Kobo's segmentation class but keep the element and its ID: links,
// annotations and text offsets must continue to address the same passage.
fn clean_spans(html: &str) -> Result<String> {
    if !html.contains("koboSpan") {
        return Ok(html.into());
    }
    // A legacy XHTML public DOCTYPE need not be resolved or copied to
    // inspect attributes. Keep its bytes in the output.
    let clean = html
        .split_once("<!DOCTYPE")
        .and_then(|(before, rest)| {
            let (decl, tail) = rest.split_once('>')?;
            (!before.contains("<html") && !decl.contains('[')).then_some(tail)
        })
        .unwrap_or(html);
    let doc = roxmltree::Document::parse_with_options(
        clean,
        roxmltree::ParsingOptions {
            nodes_limit: 1_000_000,
            ..Default::default()
        },
    )
    .map_err(|_| Error::Literature)?;
    let mut out = html[..html.len() - clean.len()].to_owned();
    let mut start = 0;
    for node in doc.descendants().filter(|n| n.has_tag_name("span")) {
        if let Some(class) = node.attribute_node("class")
            && class.value() == "koboSpan"
        {
            let range = class.range();
            out.push_str(&clean[start..range.start]);
            start = range.end;
        }
    }
    out.push_str(&clean[start..]);
    Ok(out)
}

pub(super) fn kepub(data: &[u8], cancel: &AtomicBool) -> Result<Vec<u8>> {
    parse_epub(data).map_err(|_| Error::Literature)?;
    let mut archive = ZipArchive::new(Cursor::new(data))?;
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    writer.start_file(
        "mimetype",
        options.compression_method(zip::CompressionMethod::Stored),
    )?;
    writer.write_all(b"application/epub+zip")?;
    for i in 0..archive.len() {
        check(cancel)?;
        let mut file = archive.by_index(i)?;
        if file.enclosed_name().is_none() || file.is_symlink() {
            return Err(Error::Literature);
        }
        let name = file.name()?.into_owned();
        if name == "mimetype" || file.is_dir() {
            continue;
        }
        if name.to_ascii_lowercase().ends_with(".xhtml")
            || name.to_ascii_lowercase().ends_with(".html")
        {
            let html = String::from_utf8(bounded(&mut file)?).map_err(|_| Error::Literature)?;
            writer.start_file(
                name,
                options.compression_method(zip::CompressionMethod::Deflated),
            )?;
            writer.write_all(clean_spans(&html)?.as_bytes())?;
        } else {
            writer.raw_copy_file(file)?;
        }
    }
    Ok(writer.finish()?.into_inner())
}

impl Catalog {
    pub(super) fn literature_reader(
        &self,
        id: &str,
        asset: Option<&str>,
    ) -> Result<(boko::Book, String)> {
        let path = self.file_for(id, asset)?;
        let (data, hash) = self.verified_binary(
            id,
            asset,
            MAX,
            if document(&path) {
                Error::Document
            } else {
                Error::Literature
            },
        )?;
        let epub = if document(&path) {
            document_epub(&data, &path, &self.modification_time()?)?
        } else if fiction(&path) {
            fiction::epub(
                &xml(data, &path)?,
                &AtomicBool::new(false),
                &self.modification_time()?,
            )?
        } else {
            data
        };
        Ok((parse_epub(&epub).map_err(|_| Error::Literature)?, hash))
    }

    pub(super) fn preview_literature(&self, id: &str) -> Result<Preview> {
        let (book, _) = self.literature_reader(id, None)?;
        let labels = super::azw3::labels(book.toc());
        Ok(Preview {
            azw3: false,
            structured_source: true,
            chapters: labels.len().max(book.spine().len()),
            first_heading: None,
            sample: labels
                .iter()
                .take(5)
                .map(|s| s.chars().take(90).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n"),
        })
    }

    pub(super) fn convert_literature(&mut self, id: &str, cancel: &AtomicBool) -> Result<String> {
        let path = self.conversion_path(id, "epub")?;
        let source = self.asset_path(id)?;
        let (data, hash) = self.verified_binary(id, None, MAX, Error::Literature)?;
        let epub = if document(&source) {
            document_epub(&data, &source, &self.modification_time()?)?
        } else if fiction(&source) {
            fiction::epub(&xml(data, &source)?, cancel, &self.modification_time()?)?
        } else {
            kepub(&data, cancel)?
        };
        check(cancel)?;
        if epub.len() as u64 > MAX {
            return Err(Error::Literature);
        }
        let book = parse_epub(&epub).map_err(|_| Error::Literature)?;
        for section in book.spine() {
            check(cancel)?;
            book.load_chapter(section.id)
                .map_err(|_| Error::Literature)?;
        }
        preflight(&self.books, &path, epub.len() as u64)?;
        let mut tmp = NamedTempFile::new_in(&self.books)?;
        tmp.write_all(&epub)?;
        let kind = format(&source).ok_or(Error::Literature)?.extension();
        let info = serde_json::json!({"source_sha256":hash,"source_format":kind,"format":"EPUB",
            "converter":"hanni","version":env!("CARGO_PKG_VERSION"),"sections":book.spine().len()});
        self.publish_conversion(id, Uuid::new_v4().to_string(), path, tmp, info, cancel)
    }
}
