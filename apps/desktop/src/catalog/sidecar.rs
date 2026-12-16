use super::{Catalog, Error, Result, component, directory};
use serde_json::{Value, json};
use std::io::Write;
use tempfile::NamedTempFile;

impl Catalog {
    pub(super) fn refresh(&self, id: &str) -> Result<()> {
        self.write_sidecar(id)
            .map_err(|e| Error::Sidecar(Box::new(e)))
    }

    fn write_sidecar(&self, id: &str) -> Result<()> {
        let (folder, title, favorite): (String, String, bool) = self.db.query_row(
            "SELECT folder,title,favorite FROM book WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        component(&folder)?;
        directory(&self.books)?;
        let dir = self.books.join(folder);
        directory(&dir)?;
        let path = dir.join("metadata.json");
        if path.is_symlink() {
            return Err(Error::Conflict);
        }
        let replace = path.try_exists()?;
        if replace {
            if !path.is_file() {
                return Err(Error::Conflict);
            }
            let old: Value = serde_json::from_reader(std::fs::File::open(&path)?)
                .map_err(|_| Error::Conflict)?;
            if old["book_id"] != id || old["schema_version"] != 1 {
                return Err(Error::Conflict);
            }
        }
        let mut credits = self.db.prepare(
            "SELECT p.id,p.display_name,c.role,c.position FROM contribution c
             JOIN contributor p ON p.id=c.contributor_id WHERE c.book_id=?1 ORDER BY c.position",
        )?;
        let contributors = credits
            .query_map([id], |r| {
                Ok(json!({
                    "contributor_id":r.get::<_,String>(0)?, "display_name":r.get::<_,String>(1)?,
                    "role":r.get::<_,String>(2)?, "position":r.get::<_,i64>(3)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<Value>>>()?;
        let mut assets = self.db.prepare(
            "SELECT id,filename,format,size_bytes,sha256,conversion FROM asset WHERE book_id=?1 ORDER BY id",
        )?;
        let files = assets
            .query_map([id], |r| {
                Ok(json!({
                    "asset_id":r.get::<_,String>(0)?, "filename":r.get::<_,String>(1)?,
                    "format":r.get::<_,String>(2)?, "size_bytes":r.get::<_,i64>(3)?,
                    "sha256":r.get::<_,String>(4)?,
                    "conversion": r.get::<_,Option<String>>(5)?.and_then(|v| serde_json::from_str::<Value>(&v).ok()),
                }))
            })?
            .collect::<rusqlite::Result<Vec<Value>>>()?;
        let data = json!({
            "schema_version":1, "book_id":id, "title":title,
            "details":self.details(id)?, "favorite":favorite, "contributors":contributors, "files":files,
        });
        let mut temp = NamedTempFile::new_in(&dir)?;
        writeln!(temp, "{data:#}")?;
        temp.as_file().sync_all()?;
        if replace {
            temp.persist(path).map_err(|e| e.error)?;
        } else {
            temp.persist_noclobber(path).map_err(|e| e.error)?;
        }
        self.db
            .execute("UPDATE book SET sidecar_stale=0 WHERE id=?1", [id])?;
        Ok(())
    }
}
