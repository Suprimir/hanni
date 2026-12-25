//! Take a book out of the library, with everything Hanni keeps about it.
use super::{Catalog, Error, Result, component, directory, organizer};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// What a removal would delete, to show before it happens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemovalPreview {
    /// The file the book was added from, if it is still there and unchanged.
    pub original: Option<PathBuf>,
    pub converted: usize,
    /// Bookmarks, highlights and notes.
    pub marks: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Removed {
    /// The folder of the book, when it also has files that Hanni did not create.
    pub kept: Option<PathBuf>,
    /// Hanni could not delete its files yet and will try again.
    pub pending: bool,
}

/// Files that are still to be deleted. It is saved together with the removal of the record, so
/// a crash or a locked file never leaves them forgotten.
#[derive(Serialize, Deserialize)]
struct Leftover {
    folder: String,
    files: Vec<String>,
}

/// Names that only Hanni gives to files in the folder of a book.
fn ours(name: &str) -> bool {
    let id = name
        .strip_prefix("changed-")
        .and_then(|v| v.strip_suffix(".bak"))
        .or_else(|| name.strip_prefix(".removed-"));
    name == "metadata.json" || id.is_some_and(|v| Uuid::parse_str(v).is_ok())
}

impl Catalog {
    pub fn preview_removal(&self, id: &str) -> Result<RemovalPreview> {
        let assets = self.formats(id)?;
        let original = self.original_path(id).ok().filter(|path| {
            // A copy inside the library is not a copy that will stay.
            path.canonicalize()
                .is_ok_and(|p| !p.starts_with(&self.books))
        });
        let mut notebooks = self.db.prepare(
            "SELECT value FROM catalog_meta WHERE key GLOB 'notes:v1:*' AND instr(key,?1)>0",
        )?;
        let mut marks = 0;
        for raw in notebooks.query_map([id], |r| r.get::<_, String>(0))? {
            marks += serde_json::from_str::<super::notebook::Notebook>(&raw?)
                .map_or(0, |n| n.marks.len());
        }
        Ok(RemovalPreview {
            original,
            converted: assets.iter().filter(|a| !a.original).count(),
            marks,
        })
    }

    /// Remove the record first and the files after it. The file the book was added from, copies
    /// on other devices and files that Hanni did not create are never touched.
    pub fn remove_book(&mut self, id: &str) -> Result<Removed> {
        // Also creates the table of the queue in a library that never used it.
        self.jobs()?;
        let tx = self.db.transaction()?;
        let folder: String = tx
            .query_row("SELECT folder FROM book WHERE id=?1", [id], |r| r.get(0))
            .optional()?
            .ok_or(Error::Invalid)?;
        component(&folder)?;
        directory(&self.books)?;
        if self.books.join(&folder).is_symlink() {
            return Err(Error::Conflict);
        }
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM queue_job WHERE book=?1 AND state='running')",
            [id],
            |r| r.get(0),
        )? {
            return Err(Error::Converting);
        }
        let files = tx
            .prepare("SELECT filename FROM asset WHERE book_id=?1")?
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        for name in &files {
            component(name)?;
        }
        let collections = {
            let raw: String =
                tx.query_row("SELECT details FROM book WHERE id=?1", [id], |r| r.get(0))?;
            organizer::decode(raw)?.collections
        };
        tx.execute("DELETE FROM queue_job WHERE book=?1", [id])?;
        // Reading positions, notes, the cover and the conversions carry the ID of the book.
        tx.execute(
            "DELETE FROM catalog_meta WHERE instr(key,?1)>0
             OR CASE WHEN key LIKE 'conversion:%' THEN json_extract(value,'$.book') END=?1",
            [id],
        )?;
        // Credits and assets go with the book.
        tx.execute("DELETE FROM book WHERE id=?1", [id])?;
        // Earlier edits may hold details of the book and can no longer be undone as a whole.
        tx.execute("DELETE FROM edit_history", [])?;
        tx.execute(
            "DELETE FROM contributor WHERE id NOT IN (SELECT contributor_id FROM contribution)",
            [],
        )?;
        organizer::drop_empty_profiles(&tx, &collections)?;
        let leftover = Leftover { folder, files };
        tx.execute(
            "INSERT INTO catalog_meta(key,value) VALUES(?1,?2)",
            params![
                format!("removing:v1:{id}"),
                serde_json::to_string(&leftover).map_err(|_| Error::Invalid)?
            ],
        )?;
        tx.commit()?;
        Ok(match self.delete_leftover(id, &leftover) {
            Ok(kept) => Removed {
                kept,
                pending: false,
            },
            Err(_) => Removed {
                kept: None,
                pending: true,
            },
        })
    }

    /// Finish removals that a crash or a locked file interrupted.
    pub(super) fn finish_removals(&mut self) -> Result<()> {
        let list = self
            .db
            .prepare(
                "SELECT substr(key,13),value FROM catalog_meta WHERE key GLOB 'removing:v1:*'",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
        for (id, raw) in list {
            let leftover: Leftover = serde_json::from_str(&raw).map_err(|_| Error::Invalid)?;
            if let Err(e) = self.delete_leftover(&id, &leftover) {
                self.recovery_issues.push(format!(
                    "Files of a removed book: books/{}. {e}",
                    leftover.folder
                ))
            }
        }
        Ok(())
    }

    /// Returns the folder if something else is in it.
    fn delete_leftover(&self, id: &str, leftover: &Leftover) -> Result<Option<PathBuf>> {
        let kept = clear(&self.books, leftover)?;
        self.db.execute(
            "DELETE FROM catalog_meta WHERE key='removing:v1:'||?1",
            [id],
        )?;
        Ok(kept)
    }
}

fn clear(books: &Path, leftover: &Leftover) -> Result<Option<PathBuf>> {
    component(&leftover.folder)?;
    directory(books)?;
    let dir = books.join(&leftover.folder);
    match dir.symlink_metadata() {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(Error::Conflict),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let mut empty = true;
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let known = name
            .to_str()
            .is_some_and(|n| ours(n) || leftover.files.iter().any(|f| f == n));
        if known && entry.file_type()?.is_file() {
            fs::remove_file(entry.path())?;
        } else {
            empty = false;
        }
    }
    if !empty {
        return Ok(Some(dir));
    }
    fs::remove_dir(&dir)?;
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(db: &Catalog, sql: &str) -> i64 {
        db.db.query_row(sql, [], |r| r.get(0)).unwrap()
    }
    fn setup() -> (tempfile::TempDir, Catalog, [String; 2]) {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Catalog::open(&dir.path().join("library")).unwrap();
        for name in ["Alpha", "Beta"] {
            let path = dir.path().join(format!("{name}.txt"));
            fs::write(&path, name).unwrap();
            let plan = db.plan_import(&path).unwrap();
            db.commit_import(plan).unwrap();
        }
        let ids = ["Alpha", "Beta"].map(|n| db.search(n).unwrap()[0].id.clone());
        (dir, db, ids)
    }

    #[test]
    fn a_removed_book_leaves_nothing_behind() {
        let (dir, mut db, [a, b]) = setup();
        let kept_meta = count(&db, "SELECT count(*) FROM catalog_meta");
        for (id, author) in [(&a, "Ann"), (&b, "Bob")] {
            db.edit_details(id, "Same title", author).unwrap();
        }
        let patch = [("collections".to_owned(), "Mine".to_owned())].into();
        let style = organizer::CollectionStyle {
            icon: "Flower".into(),
            color: "Pink".into(),
        };
        let plan = db
            .plan_collection(&[(a.clone(), patch)], "Mine", "Mine", Some(style))
            .unwrap();
        db.commit_edits(plan).unwrap();
        db.mark_opened(&a).unwrap();
        let mark = r#"{"marks":[{"start":0,"end":1,"quote":"q","note":"n","color":1}],"seconds":1,"turns":1}"#;
        for (key, value) in [
            (format!("reader:v1:{a}:hash"), "[]"),
            (format!("layout:v1:{a}:hash"), "[]"),
            (format!("notes:v1:layout:v1:{a}:hash"), mark),
            (format!("cover:v1:{a}"), "x"),
            ("conversion:other".into(), &*format!(r#"{{"book":"{a}"}}"#)),
        ] {
            db.db
                .execute(
                    "INSERT INTO catalog_meta(key,value) VALUES(?1,?2)",
                    [&key, value],
                )
                .unwrap();
        }
        db.enqueue(&[crate::catalog::advanced::Request {
            book: a.clone(),
            target: "epub".into(),
            ..Default::default()
        }])
        .unwrap();
        let folder = db.asset_path(&a).unwrap().parent().unwrap().to_owned();
        let other = db.asset_path(&b).unwrap();

        let source = dir.path().join("Alpha.txt");
        let preview = db.preview_removal(&a).unwrap();
        assert_eq!(preview.original.as_deref(), Some(&*source));

        assert_eq!(db.remove_book(&a).unwrap(), Removed::default());
        assert!(!folder.exists());
        assert_eq!(fs::read_to_string(&source).unwrap(), "Alpha");
        assert!(other.is_file());
        assert_eq!(db.library_books().unwrap().len(), 1);
        assert_eq!(count(&db, "SELECT count(*) FROM asset"), 1);
        assert_eq!(count(&db, "SELECT count(*) FROM contributor"), 1);
        assert_eq!(count(&db, "SELECT count(*) FROM queue_job"), 0);
        assert_eq!(count(&db, "SELECT count(*) FROM edit_history"), 0);
        assert_eq!(count(&db, "SELECT count(*) FROM catalog_meta"), kept_meta);
        assert!(matches!(db.remove_book(&a), Err(Error::Invalid)));
        // The same file can be added again.
        let plan = db.plan_import(&source).unwrap();
        assert!(plan.duplicate_id().is_none());
        db.commit_import(plan).unwrap();
        assert_eq!(db.library_books().unwrap().len(), 2);
    }

    #[test]
    fn files_that_are_not_ours_stay() {
        let (dir, mut db, [a, _]) = setup();
        let file = db.asset_path(&a).unwrap();
        let folder = file.parent().unwrap().to_owned();
        fs::write(folder.join("my notes.txt"), "mine").unwrap();
        fs::remove_file(dir.path().join("Alpha.txt")).unwrap();
        assert_eq!(db.preview_removal(&a).unwrap().original, None);
        let removed = db.remove_book(&a).unwrap();
        assert_eq!(removed.kept.as_deref(), Some(&*folder));
        assert!(!file.exists() && !folder.join("metadata.json").exists());
        assert_eq!(
            fs::read_to_string(folder.join("my notes.txt")).unwrap(),
            "mine"
        );
    }

    #[test]
    fn an_interrupted_removal_finishes_later() {
        let (dir, db, [a, _]) = setup();
        let file = db.asset_path(&a).unwrap();
        let folder = file.parent().unwrap().to_owned();
        // As if Hanni had closed after the record went and before its files did.
        let leftover = Leftover {
            folder: folder.file_name().unwrap().to_str().unwrap().into(),
            files: vec!["Alpha.txt".into()],
        };
        db.db.execute("DELETE FROM book WHERE id=?1", [&a]).unwrap();
        db.db
            .execute(
                "INSERT INTO catalog_meta(key,value) VALUES('removing:v1:'||?1,?2)",
                params![a, serde_json::to_string(&leftover).unwrap()],
            )
            .unwrap();
        assert!(file.is_file());
        drop(db);
        let db = Catalog::open(&dir.path().join("library")).unwrap();
        assert!(!folder.exists());
        assert!(db.recovery_issues.is_empty());
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM catalog_meta WHERE key GLOB 'removing:*'"
            ),
            0
        );
    }

    #[test]
    fn a_book_that_is_being_converted_stays() {
        let (_dir, mut db, [a, _]) = setup();
        db.enqueue(&[crate::catalog::advanced::Request {
            book: a.clone(),
            target: "epub".into(),
            ..Default::default()
        }])
        .unwrap();
        db.db
            .execute("UPDATE queue_job SET state='running'", [])
            .unwrap();
        assert!(matches!(db.remove_book(&a), Err(Error::Converting)));
        assert!(db.verified_path(&a).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_folder_is_not_followed() {
        let (dir, mut db, [a, _]) = setup();
        let file = db.asset_path(&a).unwrap();
        let folder = file.parent().unwrap();
        let moved = dir.path().join("elsewhere");
        fs::rename(folder, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, folder).unwrap();
        assert!(matches!(db.remove_book(&a), Err(Error::Conflict)));
        assert!(moved.join("Alpha.txt").is_file());
        assert_eq!(db.library_books().unwrap().len(), 2);
    }
}
