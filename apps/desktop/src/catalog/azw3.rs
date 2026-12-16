//! Bounded, offline EPUB to Kindle Format 8 conversion.
use super::{Catalog, Error, Result, conversion::Preview, export::check_epub, storage::preflight};
use boko::{Book, Format, TocEntry};
use std::{
    fs::File,
    io::{Read, Seek},
    sync::atomic::AtomicBool,
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const MAX: u64 = 64 * 1024 * 1024;

fn labels(entries: &[TocEntry]) -> Vec<&str> {
    let mut stack: Vec<_> = entries.iter().rev().collect();
    let mut names = Vec::new();
    while let Some(entry) = stack.pop() {
        names.push(entry.title.trim());
        stack.extend(entry.children.iter().rev());
    }
    names
}

impl Catalog {
    fn verified_binary(&self, id: &str, asset: Option<&str>) -> Result<(Vec<u8>, String)> {
        use sha2::{Digest, Sha256};
        let (size, hash) = self.expected(id, asset)?;
        if size > MAX {
            return Err(Error::KindleLimit);
        }
        let mut bytes = Vec::new();
        File::open(self.file_for(id, asset)?)?
            .take(size + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size
            || Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
                != hash
        {
            return Err(Error::Damaged);
        }
        Ok((bytes, hash))
    }

    /// Return the exact managed KF8 bytes to transfer, checked against the catalog.
    pub fn verified_azw3(&self, id: &str, asset: &str) -> Result<(Vec<u8>, String)> {
        if self
            .file_for(id, Some(asset))?
            .extension()
            .is_none_or(|ext| ext != "azw3")
        {
            return Err(Error::Invalid);
        }
        self.verified_binary(id, Some(asset))
    }

    pub(super) fn epub_source(&self, id: &str, asset: Option<&str>) -> Result<(Book, String)> {
        let (bytes, hash) = self.verified_binary(id, asset)?;
        let mut file = std::io::Cursor::new(&bytes);
        check_epub(&mut file)?;
        file.rewind()?;
        let mut archive = zip::ZipArchive::new(&mut file)?;
        if archive.len() > 10000 {
            return Err(Error::KindleLimit);
        }
        let mut total = 0u64;
        for i in 0..archive.len() {
            let entry = archive.by_index_raw(i)?;
            total = total.saturating_add(entry.size());
            if total > 4 * MAX || entry.size() > MAX {
                return Err(Error::KindleLimit);
            }
        }
        drop(archive);
        let book = Book::from_bytes(&bytes, Format::Epub).map_err(|_| Error::KindleFormat)?;
        if book.spine().is_empty() {
            return Err(Error::KindleFormat);
        }
        Ok((book, hash))
    }

    pub(super) fn preview_azw3(&self, id: &str) -> Result<Preview> {
        let (book, _) = self.epub_source(id, None)?;
        let entries = labels(book.toc());
        Ok(Preview {
            azw3: true,
            chapters: entries.len(),
            first_heading: entries.first().map(|s| s.to_string()),
            sample: entries
                .iter()
                .take(5)
                .map(|s| s.chars().take(75).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n"),
        })
    }

    pub(super) fn convert_azw3(&mut self, id: &str, cancel: &AtomicBool) -> Result<String> {
        let path = self.conversion_path(id, "azw3")?;
        let (book, hash) = self.epub_source(id, None)?;
        super::conversion::check(cancel)?;
        preflight(&self.books, &path, self.expected(id, None)?.0)?;
        let mut tmp = NamedTempFile::new_in(&self.books)?;
        book.export(Format::Azw3, tmp.as_file_mut())
            .map_err(|_| Error::KindleFormat)?;
        super::conversion::check(cancel)?;
        if tmp.as_file().metadata()?.len() > MAX {
            return Err(Error::KindleLimit);
        }
        assign_key(tmp.as_file_mut(), &hash)?;
        let result =
            Book::open_format(tmp.path(), Format::Azw3).map_err(|_| Error::KindleFormat)?;
        let entries = labels(book.toc());
        if result.spine().is_empty()
            || (!entries.is_empty() && labels(result.toc()) != entries)
            || (book.metadata().cover_image.is_some() && result.metadata().cover_image.is_none())
        {
            return Err(Error::KindleFormat);
        }
        let info = serde_json::json!({"source_sha256":hash,"converter":"boko","version":"0.6.0",
            "format":"KF8","contents":entries.len(),"cover":result.metadata().cover_image.is_some()});
        drop(result);
        self.publish_conversion(id, Uuid::new_v4().to_string(), path, tmp, info, cancel)
    }
}

// KF8 uses the EXTH 113 identifier and 501 document type for the library
// thumbnail key. Patch only the writer's fixed-size placeholder in record 0.
fn word(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

fn exth(data: &[u8], tag: usize) -> Option<std::ops::Range<usize>> {
    let base = word(data, 78)?;
    let end = word(data, 86)?;
    let first = data.get(..end)?;
    let start = base.checked_add(16)?;
    if first.get(start..start.checked_add(4)?)? != b"MOBI" {
        return None;
    }
    let header = start.checked_add(word(first, start + 4)?)?;
    if first.get(header..header.checked_add(4)?)? != b"EXTH" {
        return None;
    }
    let limit = header.checked_add(word(first, header + 4)?)?;
    let records = first.get(..limit)?;
    let mut pos = header + 12;
    for _ in 0..word(records, header + 8)? {
        let kind = word(records, pos)?;
        let size = word(records, pos + 4)?;
        let next = pos.checked_add(size)?;
        if size < 8 || next > limit {
            return None;
        }
        if kind == tag {
            return Some(pos + 8..next);
        }
        pos = next;
    }
    None
}

fn assign_key(file: &mut File, hash: &str) -> Result<()> {
    use std::io::{SeekFrom, Write};
    file.rewind()?;
    let mut header = Vec::new();
    (&mut *file).take(1024 * 1024).read_to_end(&mut header)?;
    let field = exth(&header, 113).ok_or(Error::KindleFormat)?;
    if &header[field.clone()] != b"EBOK000000" {
        return Err(Error::KindleFormat);
    }
    file.seek(SeekFrom::Start(field.start as u64))?;
    file.write_all(hash[..10].to_ascii_uppercase().as_bytes())?;
    Ok(())
}

/// Only send a thumbnail for a new, per-source key. Older books use a
/// shared placeholder that could associate the wrong image with a book.
pub fn kindle_cover(data: &[u8]) -> Option<(&str, &[u8])> {
    let key = std::str::from_utf8(data.get(exth(data, 113)?)?).ok()?;
    if key.len() != 10
        || !key.bytes().all(|b| b.is_ascii_hexdigit())
        || data.get(exth(data, 501)?)? != b"EBOK"
    {
        return None;
    }
    let offset = word(data.get(exth(data, 201)?)?, 0)?;
    let base = word(data, 78)?;
    let index = word(data, base.checked_add(108)?)?.checked_add(offset)?;
    let count = u16::from_be_bytes(data.get(76..78)?.try_into().ok()?) as usize;
    if index + 1 >= count {
        return None;
    }
    let pos = 78 + index * 8;
    let image = data.get(word(data, pos)?..word(data, pos + 8)?)?;
    (image.len() <= 16 * 1024 * 1024).then_some((key, image))
}
