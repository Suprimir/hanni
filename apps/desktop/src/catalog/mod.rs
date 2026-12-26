//! Blocking SQLite adapter for a local, single-writer managed library.
pub mod advanced;
mod azw3;
mod decoder;
mod fiction;
pub mod literature;
pub mod mobipocket;
pub mod organizer;
pub mod plates;
pub mod proof;
pub mod quality;
pub mod queue;
pub mod rebuild;
pub mod removal;
pub mod restyle;
pub mod volumes;
pub mod writers;
pub use azw3::kindle_cover;
pub mod conversion;
mod destination;
pub use destination::Destination;
pub mod export;
pub mod formats;
mod import;
mod lettering;
pub use import::ImportPlan;
pub mod fixed;
pub mod helpers;
pub mod notebook;
pub mod publisher;
pub mod reading;
mod schema;
mod sidecar;
mod storage;

use crate::layout::key;
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// Whether this build has the helpers that open PDFs and comics and create PDFs.
/// They need Qt, which the macOS build does not include.
pub const HELPERS: bool = !cfg!(target_os = "macos");

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("This source and output combination is not supported. Choose a compatible format.")]
    Route,
    #[error("OCR unavailable: {0}")]
    Ocr(String),
    #[cfg_attr(
        target_os = "macos",
        error("Hanni cannot create PDFs on macOS yet. Choose another format.")
    )]
    #[cfg_attr(
        not(target_os = "macos"),
        error("PDF output requires hanni-print and Qt 6.")
    )]
    PrintEngine,
    #[error("This PDF has no readable text. Enable OCR or keep fixed pages.")]
    Scan,
    #[error("The destination changed or disconnected. Reconnect it and select the folder again.")]
    DestinationChanged,
    #[error(
        "The copy was published, but the folder could not be confirmed. Check the destination before retrying."
    )]
    ExportSync,
    #[error("This drive is read-only. Choose a writable destination.")]
    ReadOnly,
    #[error("Choose an existing writable folder outside this library.")]
    ExportFolder,
    #[error("Enter a short, portable name without an extension, path or reserved characters.")]
    ExportName,
    #[error("That filename is taken. Change the name or choose another folder.")]
    Occupied,
    #[error("Export cancelled. No final copy was created.")]
    ExportCancelled,
    #[error(
        "This format or protection is unsupported. Choose an unprotected EPUB, PDF, CBZ, CBR, MOBI, AZW3, FB2, FB2.ZIP, KEPUB, HTML, HTM, RTF, DOCX or TXT."
    )]
    UnsupportedExport,
    #[error("Cannot open PDF. Choose an unprotected PDF up to 256 MiB and 10,000 pages.")]
    Pdf,
    #[cfg_attr(target_os = "macos", error("Hanni cannot open PDFs on macOS yet."))]
    #[cfg_attr(
        not(target_os = "macos"),
        error("PDF support requires hanni-pdf and Poppler Qt 6.")
    )]
    PdfEngine,
    #[error(
        "Choose a readable, unencrypted CBZ (up to 1 GiB) or CBR (up to 256 MiB) with JPEG, PNG, WebP or GIF pages."
    )]
    Comic,
    #[cfg_attr(target_os = "macos", error("Hanni cannot open comics on macOS yet."))]
    #[cfg_attr(
        not(target_os = "macos"),
        error("Comics require hanni-comic, Qt 6 image codecs and libarchive.")
    )]
    ComicEngine,
    #[error(
        "Choose non-empty text up to 8 MiB. For older encodings, use Convert books and select the encoding."
    )]
    Text,
    #[error("Could not preserve this EPUB as a Kindle book. Check its contents and cover.")]
    KindleFormat,
    #[error("Cannot read this Kindle book. Choose a valid DRM-free MOBI or AZW3 up to 64 MiB.")]
    Mobipocket,
    #[error("Choose a valid DRM-free FB2, single-book FB2.ZIP or KEPUB up to 64 MiB.")]
    Literature,
    #[error(
        "Cannot read this document. Choose an unprotected HTML or HTM up to 16 MiB, or RTF or DOCX up to 64 MiB."
    )]
    Document,
    #[error("Document support requires hanni-document beside hanni-desktop.")]
    DocumentEngine,
    #[error("Kindle book support requires hanni-kindle-book beside hanni-desktop.")]
    Decoder,
    #[error(
        "Could not read this EPUB. Choose a reflowable, unprotected EPUB up to 64 MiB or use an external reader."
    )]
    Reader,
    #[error(
        "Use an EPUB up to 64 MiB, 256 MiB unpacked and 10,000 entries. AZW3 output is limited to 64 MiB."
    )]
    KindleLimit,
    #[error("This book is being converted. Wait for it or cancel the conversion first.")]
    Converting,
    #[error("Conversion cancelled. The original is unchanged.")]
    Cancelled,
    #[error("More than 10,000 headings. Select title-only contents and try again.")]
    TooManyHeadings,
    #[error("Could not create the EPUB. Check available space and retry.")]
    Zip(#[from] zip::result::ZipError),
    #[error("This path is too long. Choose a library closer to the drive root.")]
    TooLong,
    #[error(
        "Not enough disk space. Free space and try again. Need {needed} bytes including reserve; {available} available."
    )]
    Space { needed: u64, available: u64 },
    #[error("The library copy has changed. Restore it from the original or a backup.")]
    Damaged,
    #[error("Select an unchanged copy of this edition. The file did not match.")]
    WrongCopy,
    #[error("The original is unavailable, moved or changed. The library copy is independent.")]
    Original,
    #[error("Cannot access the library or source file. Check the path and permissions.")]
    Io(#[from] io::Error),
    #[error("The catalog is unavailable or incompatible.")]
    Database(#[from] rusqlite::Error),
    #[error("The library is already in use.")]
    Busy,
    #[error("The book is missing or the supplied metadata is invalid.")]
    Invalid,
    #[error("{0}")]
    Organization(String),
    #[error("Cannot read this file ({0:?}). Choose a TXT or unprotected EPUB or skip it.")]
    Preview(hanni_core::PreviewError),
    #[error("The destination is occupied or the file changed. Check the library copy and retry.")]
    Conflict,
    #[error("The catalog was saved, but the recovery file needs attention.")]
    Sidecar(#[source] Box<Error>),
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub struct Book {
    pub id: String,
    pub title: String,
}

/// One row of the library view.
#[derive(Clone, Debug)]
pub struct LibraryBook {
    pub details: organizer::Details,
    pub search_text: String,
    pub id: String,
    pub title: String,
    /// Authors in credit order, joined by ", "; empty when none are credited.
    pub author: String,
    pub primary_author: String,
    pub favorite: bool,
    /// Unix seconds when the first asset was added (book creation time if it has none).
    pub added_at: i64,
    /// Unix seconds when the book was last opened in the reader; 0 when never.
    pub opened_at: i64,
    /// Format of the first asset (original file); empty when none.
    pub format: String,
    pub generated: Option<String>,
    pub source_size: u64,
    pub generated_size: Option<u64>,
    /// Asset to send to a Kindle: an AZW3 original, else the newest AZW3 derivative.
    pub azw3: Option<String>,
    pub azw3_size: Option<u64>,
    /// Distinct stored formats, original first, in lowercase.
    pub stored: Vec<String>,
}

impl LibraryBook {
    /// A book that has been opened counts as being read until it is given a status.
    pub fn set_opened(&mut self, at: i64) {
        self.opened_at = at;
        if at > 0 && self.details.status.is_empty() {
            self.details.status = "reading".into();
        }
    }
    pub fn output_format(&self) -> &'static str {
        if self.format == "epub" {
            "azw3"
        } else {
            "epub"
        }
    }
    pub fn formats(&self) -> String {
        if !self.stored.is_empty() {
            return self.stored.join(" + ").to_uppercase();
        }
        if self.generated.is_some() {
            format!("{} + {}", self.format, self.output_format()).to_uppercase()
        } else {
            self.format.to_uppercase()
        }
    }
    /// AZW3 whenever any is stored (original or generated); otherwise TXT originals.
    pub fn kindle_format(&self) -> Option<&'static str> {
        if self.azw3.is_some() {
            Some("azw3")
        } else if self.format == "txt" {
            Some("txt")
        } else {
            None
        }
    }
    /// Size of the file that would be sent to the Kindle.
    pub fn kindle_size(&self) -> u64 {
        match self.kindle_format() {
            Some("azw3") => self.azw3_size.unwrap_or_default(),
            _ => self.source_size,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ImportOutcome {
    Imported(String),
    Duplicate(String),
}

// Drop after the connection. A helper forked concurrently may still hold
// a duplicate file descriptor until exec; closing our descriptor alone
// would then briefly leave this library locked after a clean shutdown.
struct LibraryLock(File);
impl Drop for LibraryLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub struct Catalog {
    db: Connection,
    books: PathBuf,
    _lock: LibraryLock,
    pub recovery_issues: Vec<String>,
}

fn directory(path: &Path) -> Result<()> {
    if !path.symlink_metadata()?.is_dir() {
        return Err(Error::Conflict);
    }
    Ok(())
}

fn component(name: &str) -> Result<()> {
    if matches!(name, "" | "." | "..") || name.contains(['/', '\\', ':', '\0']) {
        return Err(Error::Conflict);
    }
    Ok(())
}

impl Catalog {
    pub fn open(root: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        let root = root.canonicalize()?;
        if root.join(".hanni.lock").is_symlink() {
            return Err(Error::Conflict);
        }
        let lock = File::options()
            .create(true)
            // Windows cannot lock a file opened only for append.
            .read(true)
            .write(true)
            .truncate(false)
            .open(root.join(".hanni.lock"))?;
        lock.try_lock().map_err(|e| match e {
            fs::TryLockError::WouldBlock => Error::Busy,
            fs::TryLockError::Error(e) => Error::Io(e),
        })?;
        let path = root.join("library.db");
        let books = root.join("books");
        if books.try_exists()? {
            directory(&books)?;
            if !path.try_exists()? && fs::read_dir(&books)?.next().is_some() {
                return Err(Error::Conflict);
            }
        }
        if path.is_symlink() {
            return Err(Error::Conflict);
        }
        let mut db = Connection::open(path)?;
        schema::initialize(&mut db)?;
        fs::create_dir_all(&books)?;
        let mut catalog = Self {
            db,
            books,
            _lock: LibraryLock(lock),
            recovery_issues: Vec::new(),
        };
        catalog.resume()?;
        Ok(catalog)
    }

    /// Literal substring search. An empty query lists the entire catalog.
    pub fn search(&self, query: &str) -> Result<Vec<Book>> {
        let mut stmt = self.db.prepare(
            "SELECT id, title FROM book WHERE instr(sort_title, ?1) > 0
             OR EXISTS (SELECT 1 FROM contribution c JOIN contributor p ON p.id=c.contributor_id
                        WHERE c.book_id=book.id AND instr(p.sort_name, ?1)>0)
             ORDER BY sort_title, id",
        )?;
        let rows = stmt.query_map([key(query.trim())], |row| {
            Ok(Book {
                id: row.get(0)?,
                title: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every book, sorted by title, with the fields the library view needs.
    pub fn library_books(&self) -> Result<Vec<LibraryBook>> {
        let mut books = self.db.prepare(
            "SELECT b.id,b.title,b.favorite,
                    coalesce((SELECT a.added_at FROM asset a WHERE a.book_id=b.id
                              ORDER BY a.conversion IS NOT NULL,a.added_at,a.id LIMIT 1), b.created_at),
                    coalesce((SELECT a.format FROM asset a WHERE a.book_id=b.id
                              ORDER BY a.conversion IS NOT NULL,a.added_at,a.id LIMIT 1), ''),
                    coalesce((SELECT size_bytes FROM asset WHERE book_id=b.id AND conversion IS NULL ORDER BY added_at,id LIMIT 1),0)
             , b.details,
                    coalesce((SELECT CAST(value AS INTEGER) FROM catalog_meta WHERE key='opened:v1:'||b.id),0)
             FROM book b ORDER BY b.sort_title,b.id",
        )?;
        // The legacy counterpart of the original (EPUB <-> AZW3), newest first, never the original.
        let mut kindle = self.db.prepare(
            "SELECT id,size_bytes FROM asset WHERE book_id=?1 AND format='azw3'
             ORDER BY conversion IS NOT NULL,added_at DESC,rowid DESC LIMIT 1",
        )?;
        let mut stored = self.db.prepare(
            "SELECT format FROM asset WHERE book_id=?1 ORDER BY conversion IS NOT NULL,added_at,rowid",
        )?;
        let mut generated = self.db.prepare(
            "SELECT id,size_bytes FROM asset WHERE book_id=?1 AND conversion IS NOT NULL AND format=?2
             ORDER BY added_at DESC,rowid DESC LIMIT 1",
        )?;
        let mut authors = self.db.prepare(
            "SELECT p.display_name FROM contribution c JOIN contributor p ON p.id=c.contributor_id
             WHERE c.book_id=?1 AND c.role='author' ORDER BY c.position",
        )?;
        let rows = books.query_map([], |r| {
            Ok(LibraryBook {
                search_text: String::new(),
                details: organizer::decode(r.get::<_, String>(6)?)?,
                id: r.get(0)?,
                title: r.get(1)?,
                author: String::new(),
                primary_author: String::new(),
                favorite: r.get(2)?,
                added_at: r.get(3)?,
                opened_at: r.get(7)?,
                format: r.get(4)?,
                generated: None,
                source_size: r.get(5)?,
                generated_size: None,
                azw3: None,
                azw3_size: None,
                stored: Vec::new(),
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            let mut book = row?;
            book.set_opened(book.opened_at);
            if let Some((asset, size)) = kindle
                .query_row([&book.id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, u64>(1)?))
                })
                .optional()?
            {
                book.azw3 = Some(asset);
                book.azw3_size = Some(size);
            }
            for format in stored
                .query_map([&book.id], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
            {
                if !book.stored.contains(&format) {
                    book.stored.push(format);
                }
            }
            let wanted = book.output_format();
            if let Some((asset, size)) = generated
                .query_row(params![book.id, wanted], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, u64>(1)?))
                })
                .optional()?
            {
                book.generated = Some(asset);
                book.generated_size = Some(size);
            }
            let names = authors
                .query_map([&book.id], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            book.primary_author = names.first().cloned().unwrap_or_default();
            book.author = names.join(", ");
            book.search_text = organizer::index(&book);
            out.push(book);
        }
        Ok(out)
    }

    /// Remember that a book was opened now. The record of the book itself does not change.
    pub fn mark_opened(&self, id: &str) -> Result<i64> {
        Ok(self.db.query_row(
            "INSERT INTO catalog_meta(key,value) VALUES('opened:v1:'||?1,CAST(unixepoch() AS TEXT))
             ON CONFLICT(key) DO UPDATE SET value=excluded.value
             RETURNING CAST(value AS INTEGER)",
            [id],
            |r| r.get(0),
        )?)
    }

    /// Persist the favorite flag and refresh the recovery sidecar.
    pub fn set_favorite(&mut self, id: &str, value: bool) -> Result<()> {
        if self.db.execute(
            "UPDATE book SET favorite=?2,updated_at=unixepoch(),sidecar_stale=1 WHERE id=?1",
            params![id, value],
        )? == 0
        {
            return Err(Error::Invalid);
        }
        self.refresh(id)
    }

    /// Path of the book's first asset, only if it is a regular file inside the managed library.
    /// Rejects unsafe stored components, symlinks (the books directory, the book folder and
    /// the file itself), non-regular files and an extension that disagrees with the format.
    pub fn asset_path(&self, id: &str) -> Result<PathBuf> {
        self.file_for(id, None)
    }
    fn file_for(&self, id: &str, asset: Option<&str>) -> Result<PathBuf> {
        let file = self.destination(id, asset)?;
        directory(file.parent().ok_or(Error::Invalid)?)?;
        if !file.symlink_metadata()?.is_file() {
            return Err(Error::Conflict);
        }
        Ok(file)
    }
    fn destination(&self, id: &str, asset: Option<&str>) -> Result<PathBuf> {
        let (folder, filename, format): (String, String, String) = self
            .db
            .query_row(
                "SELECT b.folder,a.filename,a.format FROM asset a JOIN book b ON b.id=a.book_id
                 WHERE a.book_id=?1 AND (?2 IS NULL OR a.id=?2) ORDER BY a.conversion IS NOT NULL,a.added_at,a.id LIMIT 1",
                params![id,asset],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Error::Invalid,
                e => e.into(),
            })?;
        component(&folder)?;
        component(&filename)?;
        if !matches!(
            format.as_str(),
            "epub"
                | "cbz"
                | "cbr"
                | "pdf"
                | "txt"
                | "azw3"
                | "mobi"
                | "fb2"
                | "fb2.zip"
                | "kepub"
                | "html"
                | "htm"
                | "rtf"
                | "docx"
        ) || !filename
            .to_ascii_lowercase()
            .ends_with(&format!(".{format}"))
        {
            return Err(Error::Conflict);
        }
        directory(&self.books)?;
        Ok(self.books.join(folder).join(filename))
    }

    pub fn rename(&mut self, id: &str, title: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() || self.db.execute(
            "UPDATE book SET title=?2,sort_title=?3,updated_at=unixepoch(),sidecar_stale=1 WHERE id=?1",
            params![id, title, key(title)])? == 0 {
            return Err(Error::Invalid);
        }
        self.refresh(id)
    }

    /// Editing an edition must not rename a person on other editions.
    /// A changed primary credit gets a new identity, keeping other roles and positions.
    pub fn edit_details(&mut self, id: &str, title: &str, author: &str) -> Result<()> {
        let title = title.trim();
        let author = author.trim();
        let tx = self.db.transaction()?;
        if title.is_empty() || tx.execute(
            "UPDATE book SET title=?2,sort_title=?3,updated_at=unixepoch(),sidecar_stale=1 WHERE id=?1",
            params![id,title,key(title)])?==0{return Err(Error::Invalid)}
        Self::change_author(&tx, id, author)?;
        tx.commit()?;
        self.refresh(id)
    }
    fn change_author(tx: &Connection, id: &str, author: &str) -> Result<()> {
        let first: Option<(i64, String)> = tx
            .query_row(
                "SELECT c.position,p.display_name FROM contribution c JOIN contributor p
             ON c.contributor_id=p.id WHERE c.book_id=?1 AND c.role='author'
             ORDER BY c.position LIMIT 1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((pos, name)) = first {
            if author.is_empty() {
                tx.execute(
                    "DELETE FROM contribution WHERE book_id=?1 AND position=?2",
                    params![id, pos],
                )?;
            } else if name != author {
                let person = Uuid::new_v4().to_string();
                tx.execute(
                    "INSERT INTO contributor(id,display_name,sort_name) VALUES(?1,?2,?3)",
                    params![person, author, key(author)],
                )?;
                tx.execute(
                    "UPDATE contribution SET contributor_id=?3 WHERE book_id=?1 AND position=?2",
                    params![id, pos, person],
                )?;
            }
        } else if !author.is_empty() {
            append_credit(tx, id, &Uuid::new_v4().to_string(), Some(author), "author")?;
        }
        Ok(())
    }
    /// Create a separate identity, even when a namesake is already credited.
    pub fn add_contributor(&mut self, book: &str, name: &str, role: &str) -> Result<String> {
        let id = Uuid::new_v4().to_string();
        self.credit(book, &id, Some(name), role)?;
        Ok(id)
    }

    /// Reuse a known identity only on explicit request.
    pub fn credit_existing(&mut self, book: &str, person: &str, role: &str) -> Result<()> {
        self.credit(book, person, None, role)
    }

    fn credit(&mut self, book: &str, person: &str, name: Option<&str>, role: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        append_credit(&tx, book, person, name, role)?;
        tx.execute(
            "UPDATE book SET sidecar_stale=1,updated_at=unixepoch() WHERE id=?1",
            [book],
        )?;
        tx.commit()?;
        self.refresh(book)
    }
}

fn append_credit(
    db: &Connection,
    book: &str,
    person: &str,
    name: Option<&str>,
    role: &str,
) -> Result<()> {
    if let Some(name) = name.map(str::trim) {
        if name.is_empty() {
            return Err(Error::Invalid);
        }
        db.execute(
            "INSERT INTO contributor(id,display_name,sort_name) VALUES(?1,?2,?3)",
            params![person, name, key(name)],
        )?;
    }
    db.execute(
        "INSERT INTO contribution(book_id,contributor_id,role,position)
                SELECT ?1,?2,?3,coalesce(max(position)+1,0) FROM contribution WHERE book_id=?1",
        params![book, person, role],
    )?;
    Ok(())
}
