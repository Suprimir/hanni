//! Every stored file of an edition: the original and its generated derivatives.
use super::{Catalog, Error, Result, directory};
use rusqlite::{OptionalExtension, params};
use std::{fs, io};
use uuid::Uuid;

/// One managed file of a book.
#[derive(Clone, Debug)]
pub struct Asset {
    pub id: String,
    pub format: String,
    pub size: u64,
    /// True only for the imported file. Derivatives are generated and removable.
    pub original: bool,
    /// Converter metadata recorded when a derivative was generated.
    pub info: Option<serde_json::Value>,
}

impl Catalog {
    /// The original first, then derivatives from oldest to newest.
    pub fn formats(&self, id: &str) -> Result<Vec<Asset>> {
        if !self
            .db
            .query_row("SELECT EXISTS(SELECT 1 FROM book WHERE id=?1)", [id], |r| {
                r.get::<_, bool>(0)
            })?
        {
            return Err(Error::Invalid);
        }
        let mut stmt = self.db.prepare(
            "SELECT id,format,size_bytes,conversion IS NULL,conversion FROM asset
             WHERE book_id=?1 ORDER BY conversion IS NOT NULL,added_at,rowid",
        )?;
        let rows = stmt.query_map([id], |r| {
            let info: Option<String> = r.get(4)?;
            Ok(Asset {
                id: r.get(0)?,
                format: r.get(1)?,
                size: r.get(2)?,
                original: r.get(3)?,
                info: info.and_then(|v| serde_json::from_str(&v).ok()),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The file to send to a Kindle: an AZW3 original, otherwise the newest AZW3 derivative.
    pub fn kindle_asset(&self, id: &str) -> Result<Option<Asset>> {
        let mut found = self
            .formats(id)?
            .into_iter()
            .filter(|a| a.format == "azw3")
            .collect::<Vec<_>>();
        Ok(if found.first().is_some_and(|a| a.original) {
            Some(found.swap_remove(0))
        } else {
            found.pop()
        })
    }

    /// Delete one generated file. The original can never be removed here.
    /// The file is moved aside inside the database transaction, so a failed
    /// commit restores it and a crash never leaves a record without its file.
    pub fn remove_format(&mut self, id: &str, asset: &str) -> Result<()> {
        let derivative: Option<bool> = self
            .db
            .query_row(
                "SELECT conversion IS NOT NULL FROM asset WHERE book_id=?1 AND id=?2",
                params![id, asset],
                |r| r.get(0),
            )
            .optional()?;
        if derivative != Some(true) {
            return Err(Error::Invalid);
        }
        let path = self.destination(id, Some(asset))?;
        let dir = path.parent().ok_or(Error::Invalid)?.to_owned();
        directory(&dir)?;
        let present = match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => true,
            Ok(_) => return Err(Error::Conflict),
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(e.into()),
        };
        let backup = dir.join(format!(".removed-{}", Uuid::new_v4()));
        let tx = self.db.transaction()?;
        if tx.execute(
            "DELETE FROM asset WHERE book_id=?1 AND id=?2 AND conversion IS NOT NULL",
            params![id, asset],
        )? != 1
        {
            return Err(Error::Invalid);
        }
        tx.execute(
            "UPDATE book SET sidecar_stale=1,updated_at=unixepoch() WHERE id=?1",
            [id],
        )?;
        if present {
            fs::rename(&path, &backup)?;
        }
        if let Err(e) = tx.commit() {
            if present {
                fs::rename(&backup, &path)?;
            }
            return Err(e.into());
        }
        if present {
            // The record is gone; a leftover hidden file is harmless.
            let _ = fs::remove_file(&backup);
        }
        self.refresh(id)
    }
}
