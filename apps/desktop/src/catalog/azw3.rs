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

    fn kindle_source(&self, id: &str) -> Result<(Book, String)> {
        let (bytes, hash) = self.verified_binary(id, None)?;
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
        let (book, _) = self.kindle_source(id)?;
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
        let (book, hash) = self.kindle_source(id)?;
        super::conversion::check(cancel)?;
        preflight(&self.books, &path, self.expected(id, None)?.0)?;
        let mut tmp = NamedTempFile::new_in(&self.books)?;
        book.export(Format::Azw3, tmp.as_file_mut())
            .map_err(|_| Error::KindleFormat)?;
        super::conversion::check(cancel)?;
        if tmp.as_file().metadata()?.len() > MAX {
            return Err(Error::KindleLimit);
        }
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
