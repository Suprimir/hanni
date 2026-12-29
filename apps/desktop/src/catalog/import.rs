use super::{Catalog, Error, ImportOutcome, Result, append_credit, component, directory};
use crate::layout::{BookFormat, ManagedLayout, key};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

pub(super) fn fingerprint(file: &mut File) -> Result<(u64, String)> {
    file.rewind()?;
    fingerprint_to(file, io::sink())
}

/// Hash exactly the bytes delivered to the destination.
pub(super) fn fingerprint_to(
    mut file: impl Read,
    mut out: impl io::Write,
) -> Result<(u64, String)> {
    let mut hasher = Sha256::new();
    let mut buf = [0; 65536];
    let mut size = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        size += n as u64;
    }
    Ok((
        size,
        hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    ))
}

/// A read-only proposal. Consuming it commits exactly the reviewed path and bytes.
pub struct ImportPlan {
    source: PathBuf,
    root: PathBuf,
    size: u64,
    hash: String,
    layout: ManagedLayout,
    filename: String,
    duplicate: Option<String>,
    cover: Option<image::RgbaImage>,
    pub available_bytes: u64,
}
impl ImportPlan {
    /// The first page already decoded during comic validation, for the library grid.
    pub fn take_cover(&mut self) -> Option<image::RgbaImage> {
        self.cover.take()
    }
    pub fn metadata(&self) -> &hanni_core::Preview {
        self.layout.preview()
    }
    pub fn destination(&self) -> Option<PathBuf> {
        self.duplicate
            .is_none()
            .then(|| self.root.join(self.layout.folder()).join(&self.filename))
    }
    pub fn size_bytes(&self) -> u64 {
        self.size
    }
    pub fn duplicate_id(&self) -> Option<&str> {
        self.duplicate.as_deref()
    }
}

impl Catalog {
    fn duplicate(&self, hash: &str, size: u64) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT book_id FROM asset WHERE sha256=?1 AND size_bytes=?2 LIMIT 1",
                params![hash, size],
                |r| r.get(0),
            )
            .optional()?)
    }

    // Only reuse metadata from a validated comic of the same format. Renaming another file
    // must not bypass archive validation.
    fn known_comic(
        &self,
        hash: &str,
        size: u64,
        format: &str,
    ) -> Result<Option<hanni_core::Preview>> {
        Ok(self
            .db
            .query_row(
                "SELECT b.title, (SELECT p.display_name FROM contribution c
                    JOIN contributor p ON p.id=c.contributor_id
                    WHERE c.book_id=b.id AND c.role='author' ORDER BY c.position LIMIT 1)
                 FROM asset a JOIN book b ON a.book_id=b.id
                 WHERE a.sha256=?1 AND a.size_bytes=?2 AND a.format=?3 LIMIT 1",
                params![hash, size, format],
                |row| {
                    Ok(hanni_core::Preview {
                        title: row.get(0)?,
                        author: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn import_epub(&mut self, path: &Path) -> Result<ImportOutcome> {
        let proposal = self.plan_epub(path)?;
        self.commit_epub(proposal)
    }

    pub fn plan_epub(&self, path: &Path) -> Result<ImportPlan> {
        self.plan(path, BookFormat::Epub)
    }
    pub fn plan_import(&self, path: &Path) -> Result<ImportPlan> {
        let ext = path.extension().unwrap_or_default();
        self.plan(
            path,
            if let Some(kind) = super::literature::format(path) {
                kind
            } else if ext.eq_ignore_ascii_case("zip") {
                // Only .fb2.zip, recognized above, is a supported ZIP suffix.
                return Err(Error::Literature);
            } else if ext.eq_ignore_ascii_case("txt") {
                BookFormat::Txt
            } else if ext.eq_ignore_ascii_case("mobi") {
                BookFormat::Mobi
            } else if ext.eq_ignore_ascii_case("azw3") {
                BookFormat::Azw3
            } else if ext.eq_ignore_ascii_case("cbz") {
                BookFormat::Cbz
            } else if ext.eq_ignore_ascii_case("cbr") {
                BookFormat::Cbr
            } else if ext.eq_ignore_ascii_case("pdf") {
                BookFormat::Pdf
            } else {
                BookFormat::Epub
            },
        )
    }
    fn plan(&self, path: &Path, format: BookFormat) -> Result<ImportPlan> {
        let path = std::path::absolute(path)?;
        if !path.metadata()?.is_file() {
            return Err(Error::Invalid);
        }
        let mut source = File::open(&path)?;
        if !source.metadata()?.is_file() {
            return Err(Error::Invalid);
        }
        let name = path.file_name().ok_or(Error::Invalid)?.to_string_lossy();
        let mut checked = None;
        let mut cover = None;
        let mut book = if matches!(format, BookFormat::Cbz | BookFormat::Cbr) {
            let size = source.metadata()?.len();
            if size > super::fixed::limit(&path) {
                return Err(Error::Comic);
            }
            let (actual, hash) = fingerprint(&mut source)?;
            if actual != size {
                return Err(Error::Conflict);
            }
            let existing = self.known_comic(&hash, size, format.extension())?;
            checked = Some((size, hash));
            if let Some(book) = existing {
                book
            } else {
                let (book, image) = super::fixed::comic_preview(&mut source, &path)?;
                cover = Some(image);
                book
            }
        } else if matches!(
            format,
            BookFormat::FictionBook
                | BookFormat::FictionZip
                | BookFormat::Kepub
                | BookFormat::Html
                | BookFormat::Htm
                | BookFormat::Rtf
                | BookFormat::Docx
        ) {
            self.literature_preview(&mut source, &path)?
        } else if matches!(format, BookFormat::Mobi | BookFormat::Azw3) {
            super::mobipocket::preview(&mut source, &path)?
        } else if matches!(format, BookFormat::Pdf) {
            super::fixed::pdf_preview(&mut source, &path)?
        } else if matches!(format, BookFormat::Txt) {
            match super::conversion::read_text(&mut source) {
                Ok(_) => {}
                Err(Error::Text) => {
                    // Legacy input stays byte-identical. Only the reading copy is decoded.
                    source.rewind()?;
                    let mut raw = Vec::new();
                    (&mut source).take((8 << 20) + 1).read_to_end(&mut raw)?;
                    if raw.len() < 4 || raw.len() > 8 << 20 {
                        return Err(Error::Text);
                    }
                    let (enc, skip) = encoding_rs::Encoding::for_bom(&raw)
                        .unwrap_or((encoding_rs::WINDOWS_1252, 0));
                    let decoded = enc
                        .decode_without_bom_handling_and_without_replacement(&raw[skip..])
                        .ok_or(Error::Text)?;
                    if decoded.trim().is_empty()
                        || decoded
                            .chars()
                            .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
                    {
                        return Err(Error::Text);
                    }
                }
                Err(e) => return Err(e),
            }
            hanni_core::Preview {
                title: path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .trim()
                    .to_owned(),
                author: None,
            }
        } else {
            hanni_core::preview(&crate::metadata_reader(), &mut source, &name)
                .map_err(Error::Preview)?
        };
        if book.title.is_empty()
            && matches!(format, BookFormat::Pdf | BookFormat::Cbz | BookFormat::Cbr)
        {
            book.title = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .trim()
                .to_owned();
        }
        if book.title.is_empty() {
            return Err(Error::Invalid);
        }
        let (size, hash) = match checked {
            Some(pair) => pair,
            None => fingerprint(&mut source)?,
        };
        let duplicate = self.duplicate(&hash, size)?;
        directory(&self.books)?;
        let mut plan = ManagedLayout::new(book);
        let mut occupied = Vec::new();
        loop {
            let folder = plan.folder();
            let used: bool = self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM book WHERE folder_key=?1
                 UNION ALL SELECT 1 FROM import_job WHERE folder_key=?1)",
                [key(folder)],
                |r| r.get(0),
            )?;
            if !used && !self.books.join(folder).try_exists()? {
                break;
            }
            occupied.push(folder.to_owned());
            if !plan
                .avoid_folder_conflicts(&occupied.iter().map(String::as_str).collect::<Vec<_>>())
            {
                return Err(Error::Conflict);
            }
        }
        let filename = plan.add_file(format, None).to_owned();
        let available_bytes = if duplicate.is_none() {
            super::storage::preflight(
                &self.books,
                &self.books.join(plan.folder()).join(&filename),
                size,
            )?
        } else {
            0
        };
        Ok(ImportPlan {
            available_bytes,
            cover,
            source: path,
            root: self.books.clone(),
            size,
            hash,
            layout: plan,
            filename,
            duplicate,
        })
    }

    pub fn commit_epub(&mut self, proposal: ImportPlan) -> Result<ImportOutcome> {
        self.commit_import(proposal)
    }
    pub fn commit_import(&mut self, proposal: ImportPlan) -> Result<ImportOutcome> {
        let ImportPlan {
            source: path,
            root,
            size,
            hash,
            layout: plan,
            filename,
            ..
        } = proposal;
        if root != self.books {
            return Err(Error::Conflict);
        }
        if let Some(id) = self.duplicate(&hash, size)? {
            return Ok(ImportOutcome::Duplicate(id));
        }
        directory(&self.books)?;
        if !path.metadata()?.is_file() || self.books.join(plan.folder()).try_exists()? {
            return Err(Error::Conflict);
        }
        super::storage::preflight(
            &self.books,
            &self.books.join(plan.folder()).join(&filename),
            size,
        )?;
        let source = File::open(&path)?;
        if !source.metadata()?.is_file() || source.metadata()?.len() != size {
            return Err(Error::Conflict);
        }
        let id = plan.id().to_string();
        let asset = plan.first_asset_id().ok_or(Error::Invalid)?.to_string();
        let folder = plan.folder();
        let job = Uuid::new_v4().to_string();
        let title = &plan.preview().title;
        let author = &plan.preview().author;
        // Stage on the destination filesystem. A failed copy never appears as a book.
        let mut tmp = NamedTempFile::new_in(&self.books)?;
        // Expose both file descriptors to std::io::copy for kernel-assisted
        // copies (including copy-on-write where available). Verify below.
        io::copy(&mut source.take(size.saturating_add(1)), tmp.as_file_mut())?;
        tmp.as_file().sync_all()?;
        if fingerprint(tmp.as_file_mut())? != (size, hash.clone()) {
            return Err(Error::Conflict);
        }
        self.db.execute(
            "INSERT INTO import_job(id,book_id,asset_id,folder,folder_key,filename,size_bytes,sha256,title,author,state,source_path)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'planned',?11)",
            params![job,id,asset,folder,key(folder),filename,size,hash,title,author,path.to_str()])?;
        let dir = self.books.join(folder);
        if let Err(e) = fs::create_dir(&dir) {
            self.db
                .execute("DELETE FROM import_job WHERE id=?1", [&job])?;
            return Err(e.into());
        }
        tmp.persist_noclobber(dir.join(filename))
            .map_err(|e| e.error)?;
        self.db.execute(
            "UPDATE import_job SET state='published' WHERE id=?1",
            [&job],
        )?;
        self.finish(&job)?;
        self.refresh(&id)?;
        Ok(ImportOutcome::Imported(id))
    }

    // The asset, book, initial credit and removal of the job commit together.
    fn finish(&mut self, job: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        let (book, title, author, filename): (String, String, Option<String>, String) = tx
            .query_row(
                "SELECT book_id,title,author,filename FROM import_job WHERE id=?1",
                [job],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        tx.execute(
            "INSERT INTO book(id,title,sort_title,folder,folder_key,sidecar_stale)
                    SELECT book_id,title,?2,folder,folder_key,1 FROM import_job WHERE id=?1",
            params![job, key(&title)],
        )?;
        tx.execute("INSERT INTO asset(id,book_id,filename,filename_key,format,size_bytes,sha256,source_path)
                    SELECT asset_id,book_id,filename,?2,CASE
                    WHEN lower(substr(filename,-8))='.fb2.zip' THEN 'fb2.zip'
                    WHEN lower(substr(filename,-4))='.fb2' THEN 'fb2'
                    WHEN lower(substr(filename,-6))='.kepub' THEN 'kepub'
                    WHEN lower(substr(filename,-5))='.html' THEN 'html'
                    WHEN lower(substr(filename,-4))='.htm' THEN 'htm'
                    WHEN lower(substr(filename,-4))='.rtf' THEN 'rtf'
                    WHEN lower(substr(filename,-5))='.docx' THEN 'docx'
                    WHEN lower(substr(filename,-4))='.txt' THEN 'txt'
                    WHEN lower(substr(filename,-4))='.cbz' THEN 'cbz'
                    WHEN lower(substr(filename,-4))='.cbr' THEN 'cbr'
                    WHEN lower(substr(filename,-4))='.pdf' THEN 'pdf'
                    WHEN lower(substr(filename,-5))='.mobi' THEN 'mobi'
                    WHEN lower(substr(filename,-5))='.azw3' THEN 'azw3'
                    ELSE 'epub' END,size_bytes,sha256,source_path FROM import_job WHERE id=?1",
                   params![job,key(&filename)])?;
        if let Some(author) = author {
            append_credit(
                &tx,
                &book,
                &Uuid::new_v4().to_string(),
                Some(&author),
                "author",
            )?;
        }
        let folder: String =
            tx.query_row("SELECT folder FROM book WHERE id=?1", [&book], |r| r.get(0))?;
        component(&folder)?;
        component(&filename)?;
        let dir = self.books.join(folder);
        directory(&dir)?;
        if let Some(details) = super::organizer::embedded::initial(&dir.join(&filename)) {
            tx.execute(
                "UPDATE book SET details=?2 WHERE id=?1",
                params![
                    book,
                    serde_json::to_string(&details).map_err(|_| Error::Invalid)?
                ],
            )?;
        }
        tx.execute("DELETE FROM import_job WHERE id=?1", [job])?;
        tx.commit()?;
        Ok(())
    }

    /// A crash can occur between publishing the file and recording its state.
    /// Verify the bytes even if SQLite says the file was already published.
    pub fn resume(&mut self) -> Result<()> {
        directory(&self.books)?;
        self.recovery_issues.clear();
        let jobs = self
            .db
            .prepare("SELECT id,folder,filename,size_bytes,sha256,state FROM import_job")?
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, u64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (job, folder, filename, size, hash, state) in jobs {
            let recover = || -> Result<()> {
                component(&folder)?;
                component(&filename)?;
                let dir = self.books.join(&folder);
                if dir.is_symlink()
                    || ![
                        ".epub", ".txt", ".pdf", ".cbz", ".cbr", ".mobi", ".azw3", ".fb2",
                        ".fb2.zip", ".kepub", ".html", ".htm", ".rtf", ".docx",
                    ]
                    .iter()
                    .any(|ext| filename.to_ascii_lowercase().ends_with(ext))
                {
                    return Err(Error::Conflict);
                }
                let file = dir.join(&filename);
                if dir.try_exists()? {
                    directory(&dir)?;
                }
                if state == "planned" && !file.try_exists()? {
                    self.db
                        .execute("DELETE FROM import_job WHERE id=?1", [&job])?;
                    return Ok(());
                }
                if !file.symlink_metadata()?.is_file()
                    || dir.join("metadata.json").try_exists()?
                    || fingerprint(&mut File::open(file)?)? != (size, hash)
                {
                    return Err(Error::Conflict);
                }
                self.finish(&job)
            };
            if let Err(e) = recover() {
                self.recovery_issues
                    .push(format!("Interrupted import: {folder}/{filename}. {e}"))
            }
        }
        let stale = self
            .db
            .prepare("SELECT id FROM book WHERE sidecar_stale=1")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in stale {
            if let Err(e) = self.refresh(&id) {
                let folder: String =
                    self.db
                        .query_row("SELECT folder FROM book WHERE id=?1", [id], |r| r.get(0))?;
                self.recovery_issues
                    .push(format!("{folder}/metadata.json: {e}"))
            }
        }
        self.finish_removals()
    }
}
