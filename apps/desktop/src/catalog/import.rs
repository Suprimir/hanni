use super::{Catalog, Error, ImportOutcome, Result, append_credit, component, directory};
use crate::layout::{BookFormat, ManagedLayout, key};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek},
    path::Path,
};
use tempfile::NamedTempFile;
use uuid::Uuid;

fn fingerprint(file: &mut File) -> Result<(u64, String)> {
    file.rewind()?;
    let mut hasher = Sha256::new();
    let mut buf = [0; 65536];
    let mut size = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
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

impl Catalog {
    /// Stop on an exact match so the caller can show the existing record.
    pub fn import_epub(&mut self, path: &Path) -> Result<ImportOutcome> {
        let mut source = File::open(path)?;
        if !source.metadata()?.is_file() {
            return Err(Error::Invalid);
        }
        let name = path.file_name().ok_or(Error::Invalid)?.to_string_lossy();
        let book = hanni_core::preview(&crate::metadata_reader(), &mut source, &name)
            .map_err(Error::Preview)?;
        let (size, hash) = fingerprint(&mut source)?;
        if let Some(id) = self
            .db
            .query_row(
                "SELECT book_id FROM asset WHERE sha256=?1 AND size_bytes=?2 LIMIT 1",
                params![hash, size],
                |r| r.get(0),
            )
            .optional()?
        {
            return Ok(ImportOutcome::Duplicate(id));
        }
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
        let filename = plan.add_file(BookFormat::Epub, None).to_owned();
        let id = plan.id().to_string();
        let asset = plan.first_asset_id().ok_or(Error::Invalid)?.to_string();
        let folder = plan.folder();
        let job = Uuid::new_v4().to_string();
        let title = &plan.preview().title;
        let author = &plan.preview().author;
        // Stage on the destination filesystem. A failed copy never appears as a book.
        let mut tmp = NamedTempFile::new_in(&self.books)?;
        source.rewind()?;
        io::copy(&mut source, &mut tmp)?;
        tmp.as_file().sync_all()?;
        if fingerprint(tmp.as_file_mut())? != (size, hash.clone()) {
            return Err(Error::Conflict);
        }
        self.db.execute(
            "INSERT INTO import_job(id,book_id,asset_id,folder,folder_key,filename,size_bytes,sha256,title,author,state)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'planned')",
            params![job,id,asset,folder,key(folder),filename,size,hash,title,author])?;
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
        tx.execute("INSERT INTO asset(id,book_id,filename,filename_key,format,size_bytes,sha256)
                    SELECT asset_id,book_id,filename,?2,'epub',size_bytes,sha256 FROM import_job WHERE id=?1",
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
        tx.execute("DELETE FROM import_job WHERE id=?1", [job])?;
        tx.commit()?;
        Ok(())
    }

    /// A crash can occur between publishing the file and recording its state.
    /// Verify the bytes even if SQLite says the file was already published.
    pub(super) fn resume(&mut self) -> Result<()> {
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
            component(&folder)?;
            component(&filename)?;
            let dir = self.books.join(folder);
            let file = dir.join(filename);
            if dir.try_exists()? {
                directory(&dir)?;
            }
            if state == "planned" && !file.try_exists()? {
                self.db
                    .execute("DELETE FROM import_job WHERE id=?1", [job])?;
                continue;
            }
            if !file.symlink_metadata()?.is_file()
                || dir.join("metadata.json").try_exists()?
                || fingerprint(&mut File::open(file)?)? != (size, hash)
            {
                return Err(Error::Conflict);
            }
            self.finish(&job)?;
        }
        let stale = self
            .db
            .prepare("SELECT id FROM book WHERE sidecar_stale=1")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in stale {
            self.refresh(&id)?;
        }
        Ok(())
    }
}
