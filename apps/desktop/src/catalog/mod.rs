//! Blocking SQLite adapter for a local, single-writer managed library.
mod import;
mod schema;
mod sidecar;

use crate::layout::key;
use rusqlite::{Connection, params};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Cannot access the library or source file.")]
    Io(#[from] io::Error),
    #[error("The catalog is unavailable or incompatible.")]
    Database(#[from] rusqlite::Error),
    #[error("The library is already in use.")]
    Busy,
    #[error("The book is missing or the supplied metadata is invalid.")]
    Invalid,
    #[error("Cannot preview this EPUB: {0:?}.")]
    Preview(hanni_core::PreviewError),
    #[error("The managed path or file contents differ from the import plan.")]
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

#[derive(Debug, PartialEq, Eq)]
pub enum ImportOutcome {
    Imported(String),
    Duplicate(String),
}

pub struct Catalog {
    db: Connection,
    books: PathBuf,
    _lock: File,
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
        let lock = File::options()
            .create(true)
            .append(true)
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
            _lock: lock,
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

    pub fn rename(&mut self, id: &str, title: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() || self.db.execute(
            "UPDATE book SET title=?2,sort_title=?3,updated_at=unixepoch(),sidecar_stale=1 WHERE id=?1",
            params![id, title, key(title)])? == 0 {
            return Err(Error::Invalid);
        }
        self.refresh(id)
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
