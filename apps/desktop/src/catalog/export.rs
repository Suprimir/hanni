//! Folder export is a verified file copy, not a device import receipt.
use super::{Catalog, Destination, Error, Result, storage::preflight};
use crate::layout::{key, portable};
use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Debug)]
pub struct Receipt {
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
}

pub fn suggested_name(title: &str) -> String {
    for suffix in [".fb2.zip", ".kepub.epub"] {
        if title.to_ascii_lowercase().ends_with(suffix) {
            return portable(&title[..title.len() - suffix.len()], 160);
        }
    }
    let base = title
        .rsplit_once('.')
        .filter(|(_, ext)| {
            ext.eq_ignore_ascii_case("epub")
                || ext.eq_ignore_ascii_case("pdf")
                || ext.eq_ignore_ascii_case("cbz")
                || ext.eq_ignore_ascii_case("cbr")
                || ext.eq_ignore_ascii_case("txt")
                || ext.eq_ignore_ascii_case("azw3")
                || ext.eq_ignore_ascii_case("mobi")
                || ext.eq_ignore_ascii_case("fb2")
                || ext.eq_ignore_ascii_case("kepub")
                || matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "html" | "htm" | "rtf" | "docx"
                )
        })
        .map_or(title, |(base, _)| base);
    portable(base, 160)
}

fn available(path: &Path) -> Result<()> {
    let name = key(path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(Error::ExportName)?);
    for entry in fs::read_dir(path.parent().ok_or(Error::ExportFolder)?)? {
        if key(&entry?.file_name().to_string_lossy()) == name {
            return Err(Error::Occupied);
        }
    }
    Ok(())
}

pub(super) fn check_epub(file: &mut (impl Read + Seek)) -> Result<()> {
    let mut zip = zip::ZipArchive::new(file).map_err(|_| Error::UnsupportedExport)?;
    if zip.index_for_name("META-INF/rights.xml").is_some() {
        return Err(Error::UnsupportedExport);
    }
    if zip.index_for_name("META-INF/encryption.xml").is_some() {
        let mut xml = String::new();
        zip.by_name("META-INF/encryption.xml")
            .map_err(|_| Error::UnsupportedExport)?
            .take(262145)
            .read_to_string(&mut xml)
            .map_err(|_| Error::UnsupportedExport)?;
        if xml.len() > 262144 {
            return Err(Error::UnsupportedExport);
        }
        let doc = roxmltree::Document::parse(&xml).map_err(|_| Error::UnsupportedExport)?;
        let mut methods = doc
            .descendants()
            .filter(|n| n.has_tag_name("EncryptionMethod"))
            .peekable();
        // Standard font obfuscation alone does not restrict copying an EPUB.
        if methods.peek().is_none()
            || methods.any(|n| {
                !matches!(
                    n.attribute("Algorithm"),
                    Some("http://www.idpf.org/2008/embedding" | "http://ns.adobe.com/pdf/enc#RC")
                )
            })
        {
            return Err(Error::UnsupportedExport);
        }
    }
    for index in 0..zip.len() {
        if zip
            .by_index_raw(index)
            .map_err(|_| Error::UnsupportedExport)?
            .encrypted()
        {
            return Err(Error::UnsupportedExport);
        }
    }
    Ok(())
}

fn stamp(file: &File) -> io::Result<String> {
    #[cfg(windows)]
    {
        let (volume, index) = super::destination::windows_id(file)?;
        Ok(format!(
            "{volume}:{index}:{:?}",
            file.metadata()?.created().ok()
        ))
    }
    #[cfg(not(windows))]
    {
        Ok(metadata_stamp(&file.metadata()?))
    }
}

#[cfg(not(windows))]
fn metadata_stamp(meta: &fs::Metadata) -> String {
    #[cfg(unix)]
    let inode = {
        use std::os::unix::fs::MetadataExt;
        meta.ino()
    };
    #[cfg(not(unix))]
    let inode = 0;
    format!("{inode}:{:?}", meta.created().ok())
}

fn matches_stage(path: &Path, meta: &fs::Metadata, identity: &str) -> io::Result<bool> {
    if !meta.is_file() {
        return Ok(false);
    }
    #[cfg(windows)]
    {
        Ok(stamp(&File::open(path)?)? == identity)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Ok(metadata_stamp(meta) == identity)
    }
}

// Some macOS volumes support neither exclusive rename nor hard links.
// The final name can be visible during this copy. Never use plain rename,
// which could overwrite a file created after the last availability check.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn copy_exclusive(
    source: &mut File,
    path: &Path,
    destination: &Destination,
    size: u64,
    sha256: &str,
) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    destination.pin()?;
    preflight(destination.path(), path, size)?;
    available(path)?;
    source.rewind()?;
    let mut output = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(publication_error)?;
    let result = (|| {
        if io::copy(&mut source.take(size), &mut output)? != size {
            return Err(Error::Damaged);
        }
        output.sync_all()?;
        let (bytes, hash) = super::import::fingerprint(&mut output)?;
        if bytes != size || hash != sha256 {
            return Err(Error::Damaged);
        }
        destination.pin()?;
        if !matches_stage(path, &path.symlink_metadata()?, &stamp(&output)?)? {
            #[cfg(debug_assertions)]
            eprintln!("Exclusive copy identity changed during verification");
            return Err(Error::Conflict);
        }
        Ok(())
    })();
    if result.is_err()
        && destination.pin().is_ok()
        && let (Ok(meta), Ok(id)) = (path.symlink_metadata(), stamp(&output))
        && matches_stage(path, &meta, &id).unwrap_or(false)
    {
        let _ = fs::remove_file(path);
    }
    result
}

fn publication_error(error: io::Error) -> Error {
    if error.kind() == io::ErrorKind::AlreadyExists {
        Error::Occupied
    } else {
        Error::Io(error)
    }
}

impl Catalog {
    // Only examine the exact randomized name recorded by this catalog, and only
    // after the user selects the same directory again. Never sweep by prefix.
    fn recover_export(&self, folder: &Path, journal: &str) -> Result<()> {
        if !folder.is_dir() {
            return Err(Error::ExportFolder);
        }
        let old: Option<String> = self
            .db
            .query_row(
                "SELECT value FROM catalog_meta WHERE key=?1",
                [journal],
                |r| r.get(0),
            )
            .optional()?;
        let Some(old) = old else { return Ok(()) };
        let (token, identity) = old.split_once(':').ok_or(Error::Conflict)?;
        let token = Uuid::parse_str(token).map_err(|_| Error::Conflict)?;
        let path = folder.join(format!(".hanni-{token}.part"));
        match path.symlink_metadata() {
            Ok(meta) if matches_stage(&path, &meta, identity)? => fs::remove_file(path)?,
            // An older export may have recorded the provisional inode of an
            // empty exFAT file. Leave an unrecognized file alone and retry
            // with a fresh UUID instead of blocking every export here.
            Ok(meta) if meta.is_file() => {}
            Ok(_) => return Err(Error::Conflict),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        self.db
            .execute("DELETE FROM catalog_meta WHERE key=?1", [journal])?;
        Ok(())
    }

    /// Progress runs on the worker. Returning false cancels before publication.
    pub fn export_file(
        &self,
        id: &str,
        asset: Option<&str>,
        folder: &Path,
        stem: &str,
        progress: impl FnMut(u8) -> bool,
    ) -> Result<Receipt> {
        self.export_to(id, asset, &Destination::inspect(folder)?, stem, progress)
    }

    pub fn export_to(
        &self,
        id: &str,
        asset: Option<&str>,
        destination: &Destination,
        stem: &str,
        mut progress: impl FnMut(u8) -> bool,
    ) -> Result<Receipt> {
        if stem.is_empty()
            || stem.starts_with('.')
            || suggested_name(stem) != stem
            || stem.to_lowercase().ends_with(".epub")
            || stem.to_lowercase().ends_with(".txt")
            || stem.to_lowercase().ends_with(".pdf")
        {
            return Err(Error::ExportName);
        }
        let pin = destination.pin()?;
        let folder = destination.path().to_owned();
        if !folder.is_dir() || folder.starts_with(self.books.parent().ok_or(Error::Invalid)?) {
            return Err(Error::ExportFolder);
        }
        // The same mount point can expose a different folder after removal.
        let mut hash = Sha256::new();
        hash.update(folder.as_os_str().as_encoded_bytes());
        hash.update(stamp(&pin)?.as_bytes());
        let journal = format!(
            "export:{}",
            hash.finalize()
                .iter()
                .map(|v| format!("{v:02x}"))
                .collect::<String>()
        );
        // Keep all writes on the reviewed directory even if a mount is replaced.
        #[cfg(target_os = "linux")]
        let pinned = {
            use std::os::fd::AsRawFd;
            PathBuf::from(format!("/proc/self/fd/{}", pin.as_raw_fd()))
        };
        #[cfg(not(target_os = "linux"))]
        let pinned = folder.clone();
        self.recover_export(&pinned, &journal)?;
        let source = self.file_for(id, asset).map_err(|_| Error::Damaged)?;
        let (size, sha256) = self.expected(id, asset)?;
        let mut input = File::open(&source)?;
        if input.metadata()?.len() != size {
            return Err(Error::Damaged);
        }
        let ext = match source.extension().and_then(|v| v.to_str()) {
            Some("epub") => {
                check_epub(&mut input)?;
                input.rewind()?;
                "epub"
            }
            Some("txt") => "txt",
            Some("pdf") => "pdf",
            Some("cbz") => "cbz",
            Some("cbr") => "cbr",
            Some("azw3") => "azw3",
            Some("mobi") => "mobi",
            Some("fb2") => "fb2",
            Some("zip") if source.to_string_lossy().ends_with(".fb2.zip") => "fb2.zip",
            Some("kepub") => {
                check_epub(&mut input)?;
                input.rewind()?;
                "kepub.epub"
            }
            Some(ext @ ("html" | "htm" | "rtf" | "docx")) => ext,
            _ => return Err(Error::UnsupportedExport),
        };
        let path = pinned.join(format!("{stem}.{ext}"));
        available(&path)?;
        preflight(&pinned, &folder.join(format!("{stem}.{ext}")), size)?;
        if !progress(0) {
            return Err(Error::ExportCancelled);
        }
        let token = Uuid::new_v4();
        destination.pin()?;
        let stage = pinned.join(format!(".hanni-{token}.part"));
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut output = options.open(&stage)?;
        let mut temp = tempfile::TempPath::try_from_path(&stage)?;
        let mut identity = stamp(&output)?;
        let record = format!("{token}:{identity}");
        self.db.execute(
            "INSERT INTO catalog_meta(key,value) VALUES(?1,?2)",
            [&journal, &record],
        )?;
        // From here cleanup is explicit so a replaced path cannot be deleted on drop.
        temp.disable_cleanup(true);
        let result = (|| -> Result<()> {
            let mut buf = [0; 65536];
            let mut written = 0;
            loop {
                let n = input.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                if n as u64 > size - written {
                    return Err(Error::Damaged);
                }
                let write = output.write_all(&buf[..n]);
                if written == 0 {
                    // macOS exFAT can assign a new inode on first allocation.
                    // Only trust the original open handle, never the path.
                    // Record it before cancellation, even after a partial write.
                    let allocated = stamp(&output)?;
                    if allocated != identity {
                        let updated = self.db.execute(
                            "UPDATE catalog_meta SET value=?1 WHERE key=?2 AND value=?3",
                            rusqlite::params![format!("{token}:{allocated}"), journal, record],
                        )?;
                        if updated != 1 {
                            return Err(Error::Conflict);
                        }
                        identity = allocated;
                    }
                }
                write?;
                written += n as u64;
                if !progress((written * 50 / size.max(1)) as u8) {
                    return Err(Error::ExportCancelled);
                }
            }
            if written != size {
                return Err(Error::Damaged);
            }
            output.sync_all()?;
            drop(output);
            if !stage.symlink_metadata()?.is_file() {
                return Err(Error::Conflict);
            }
            let mut copy = File::open(&stage)?;
            if stamp(&copy)? != identity {
                #[cfg(debug_assertions)]
                eprintln!("Export stage identity changed on reopen");
                return Err(Error::Conflict);
            }
            // A volume can round the write time when the writer closes.
            // Snapshot it on the reader before verifying the contents.
            let modified = copy.metadata()?.modified()?;
            let mut digest = Sha256::new();
            let mut read = 0;
            loop {
                let n = copy.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                read += n as u64;
                if read > size {
                    return Err(Error::Damaged);
                }
                digest.update(&buf[..n]);
                if !progress(50 + (read * 49 / size.max(1)) as u8) {
                    return Err(Error::ExportCancelled);
                }
            }
            let actual: String = digest
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            if read != size || actual != sha256 {
                return Err(Error::Damaged);
            }
            drop(copy);
            available(&path)?;
            if !progress(100) {
                return Err(Error::ExportCancelled);
            }
            destination.pin()?;
            let meta = stage.symlink_metadata()?;
            if !matches_stage(&stage, &meta, &identity)?
                || meta.len() != size
                || meta.modified()? != modified
            {
                #[cfg(debug_assertions)]
                eprintln!(
                    "Export stage changed before publication: identity match {}, size match {}, modified {:?} -> {:?}",
                    matches_stage(&stage, &meta, &identity)?,
                    meta.len() == size,
                    modified,
                    meta.modified()?
                );
                return Err(Error::Conflict);
            }
            match temp.persist_noclobber(&path) {
                Ok(()) => Ok(()),
                // Darwin ENOTSUP can map to Uncategorized on older Rust.
                #[cfg(target_os = "macos")]
                Err(e)
                    if e.error.raw_os_error() == Some(libc::ENOTSUP)
                        || e.error.kind() == io::ErrorKind::Unsupported =>
                {
                    copy_exclusive(&mut input, &path, destination, size, &sha256)?;
                    destination.pin()?;
                    self.recover_export(&pinned, &journal)
                }
                Err(e) => Err(publication_error(e.error)),
            }
        })();
        // A disconnected volume can prevent removal. Retain its journal until retry.
        if result.is_err() {
            if destination.pin().is_ok() && stage.symlink_metadata().is_ok() {
                let _ = self.recover_export(&pinned, &journal);
            }
        } else {
            let _ = self
                .db
                .execute("DELETE FROM catalog_meta WHERE key=?1", [journal]);
        }
        result?;
        #[cfg(target_os = "linux")]
        pin.sync_all().map_err(|_| Error::ExportSync)?;
        destination.pin().map_err(|_| Error::ExportSync)?;
        Ok(Receipt {
            path: folder.join(format!("{stem}.{ext}")),
            size,
            sha256,
        })
    }
}

#[cfg(all(test, unix))]
#[test]
fn exclusive_copy_checks_content_and_preserves_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let dest = Destination::inspect(dir.path()).unwrap();
    let path = dest.path().join("Book.txt");
    let mut source = tempfile::tempfile().unwrap();
    source.write_all(b"verified").unwrap();
    let (size, hash) = super::import::fingerprint(&mut source).unwrap();
    assert!(matches!(
        copy_exclusive(&mut source, &path, &dest, size, "wrong"),
        Err(Error::Damaged)
    ));
    assert!(!path.exists());
    copy_exclusive(&mut source, &path, &dest, size, &hash).unwrap();
    source.rewind().unwrap();
    source.write_all(b"overwritten").unwrap();
    assert!(matches!(
        copy_exclusive(&mut source, &path, &dest, size, &hash),
        Err(Error::Occupied)
    ));
    assert_eq!(fs::read(path).unwrap(), b"verified");
}
