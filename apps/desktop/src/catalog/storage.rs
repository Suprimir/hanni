//! Checks for managed destinations and repairs using a user-selected file.
use super::{Catalog, Error, Result, directory, import::fingerprint};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

// Leave room for the SQLite journal, directory entries and recovery metadata.
const RESERVE: u64 = 1024 * 1024;

fn check_limits(path: &Path, size: u64, available: u64) -> Result<()> {
    #[cfg(windows)]
    let too_long = path.to_string_lossy().encode_utf16().count() >= 260;
    #[cfg(not(windows))]
    let too_long = path.as_os_str().len()
        >= if cfg!(target_os = "macos") {
            1024
        } else {
            4096
        };
    if too_long || path.components().any(|c| c.as_os_str().len() > 255) {
        return Err(Error::TooLong);
    }
    if available < RESERVE || size > available - RESERVE {
        return Err(Error::Space {
            needed: size.saturating_add(RESERVE),
            available,
        });
    }
    Ok(())
}

pub(super) fn preflight(root: &Path, path: &Path, size: u64) -> Result<u64> {
    let available = fs2::available_space(root)?;
    check_limits(path, size, available)?;
    check_limits(&path.with_file_name("metadata.json"), size, available)?;
    Ok(available)
}

impl Catalog {
    /// Stored size and SHA-256 for comparison with a device snapshot.
    pub fn expected(&self, id: &str, asset: Option<&str>) -> Result<(u64, String)> {
        Ok(self.db.query_row(
            "SELECT size_bytes,sha256 FROM asset WHERE book_id=?1 AND (?2 IS NULL OR id=?2) ORDER BY conversion IS NOT NULL,added_at,id LIMIT 1",
            rusqlite::params![id,asset],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }
    /// Never launch a file whose bytes no longer match the catalog.
    pub fn verified_path(&self, id: &str) -> Result<PathBuf> {
        self.verified_file(id, None)
    }
    pub fn verified_file(&self, id: &str, asset: Option<&str>) -> Result<PathBuf> {
        let path = self.file_for(id, asset)?;
        if fingerprint(&mut File::open(&path)?)? != self.expected(id, asset)? {
            return Err(Error::Damaged);
        }
        Ok(path)
    }
    pub fn original_path(&self, id: &str) -> Result<PathBuf> {
        let source: Option<String> = self.db.query_row(
            "SELECT source_path FROM asset WHERE book_id=?1 ORDER BY conversion IS NOT NULL,added_at,id LIMIT 1",
            [id],
            |r| r.get(0),
        )?;
        let path = PathBuf::from(source.ok_or(Error::Original)?);
        if !path.is_absolute()
            || !path.is_file()
            || fingerprint(&mut File::open(&path)?)? != self.expected(id, None)?
        {
            return Err(Error::Original);
        }
        Ok(path)
    }

    /// Restore only a byte-identical copy. Keep a changed file beside it for inspection.
    pub fn repair(&mut self, id: &str, source: &Path) -> Result<Option<PathBuf>> {
        self.repair_file(id, None, source)
    }
    pub fn repair_file(
        &mut self,
        id: &str,
        asset: Option<&str>,
        source: &Path,
    ) -> Result<Option<PathBuf>> {
        let path = self.destination(id, asset)?;
        let dir = path.parent().ok_or(Error::Invalid)?;
        let expected = self.expected(id, asset)?;
        if !source.is_file() || source.metadata()?.len() != expected.0 {
            return Err(Error::WrongCopy);
        }
        if dir.is_symlink() {
            return Err(Error::Conflict);
        }
        let existing = match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => true,
            Ok(_) => return Err(Error::Conflict),
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(e.into()),
        };
        if existing && fingerprint(&mut File::open(&path)?)? == expected {
            self.refresh(id)?;
            return Ok(None);
        }
        preflight(&self.books, &path, expected.0)?;
        let mut tmp = NamedTempFile::new_in(&self.books)?;
        io::copy(
            &mut File::open(source)?.take(expected.0.saturating_add(1)),
            &mut tmp,
        )?;
        tmp.as_file().sync_all()?;
        if fingerprint(tmp.as_file_mut())? != expected {
            return Err(Error::WrongCopy);
        }
        if !dir.try_exists()? {
            fs::create_dir(dir)?;
        }
        directory(dir)?;
        let saved = if existing {
            let backup = dir.join(format!("changed-{}.bak", uuid::Uuid::new_v4()));
            fs::hard_link(&path, &backup)?;
            tmp.persist(&path).map_err(|e| e.error)?;
            Some(backup)
        } else {
            tmp.persist_noclobber(&path).map_err(|e| e.error)?;
            None
        };
        self.refresh(id)?;
        Ok(saved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capacity_and_length_boundaries() {
        let file = Path::new("book.epub");
        assert!(check_limits(file, 10, RESERVE + 10).is_ok());
        assert!(matches!(
            check_limits(file, 11, RESERVE + 10),
            Err(Error::Space { .. })
        ));
        assert!(matches!(
            check_limits(Path::new(&"a".repeat(256)), 0, RESERVE),
            Err(Error::TooLong)
        ));
        assert!(matches!(
            check_limits(&Path::new("a").join("a/".repeat(2050)), 0, RESERVE),
            Err(Error::TooLong)
        ));
    }
}
