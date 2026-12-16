//! The publisher window receives only the verified archive and its own position.
use super::{Catalog, Error, Result};
use rusqlite::OptionalExtension;
use std::{collections::HashMap, io::Write};

pub struct Publisher {
    pub key: String,
    book: boko::Book,
    position: [i32; 4],
}
impl Catalog {
    pub fn publisher(&self, id: &str, asset: Option<&str>) -> Result<Publisher> {
        let (book, hash) = self.reader_source(id, asset)?;
        let key = format!("publisher:v1:{id}:{hash}");
        let raw: Option<String> = self
            .db
            .query_row("SELECT value FROM catalog_meta WHERE key=?1", [&key], |r| {
                r.get(0)
            })
            .optional()?;
        let position = raw
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or([0, 0, 0, 100]);
        Ok(Publisher {
            key,
            book,
            position,
        })
    }
    pub fn save_publisher(&self, key: &str, position: [i32; 4]) -> Result<()> {
        if !key.starts_with("publisher:v1:")
            || position[0] < 0
            || !(50..=300).contains(&position[3])
        {
            return Err(Error::Invalid);
        }
        self.db.execute("INSERT INTO catalog_meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",rusqlite::params![key,serde_json::json!(position).to_string()])?;
        Ok(())
    }
}
fn frame(out: &mut impl Write, bytes: &[u8], limit: usize) -> Result<()> {
    if bytes.len() > limit {
        return Err(Error::Reader);
    }
    out.write_all(&(bytes.len() as u32).to_be_bytes())?;
    out.write_all(bytes)?;
    Ok(())
}
impl Publisher {
    pub fn stream(&self, title: &str, out: &mut impl Write) -> Result<()> {
        let mut labels: HashMap<&str, Vec<(&str, &str)>> = HashMap::new();
        let mut stack: Vec<_> = self.book.toc().iter().rev().collect();
        while let Some(t) = stack.pop() {
            let (path, anchor) = t.href.split_once('#').unwrap_or((&t.href, ""));
            if !t.title.trim().is_empty() {
                labels
                    .entry(path)
                    .or_default()
                    .push((anchor, t.title.trim()));
            }
            stack.extend(t.children.iter().rev());
        }
        let mut sections = Vec::new();
        let mut previous = None;
        for item in self.book.spine() {
            let path = self.book.source_id(item.id).ok_or(Error::Reader)?;
            if previous == Some(path) {
                continue;
            }
            previous = Some(path);
            if let Some(entries) = labels.get(path) {
                for &(anchor, name) in entries {
                    sections.push((path, anchor, name.to_owned()));
                }
            } else {
                sections.push((path, "", format!("Section {}", sections.len() + 1)));
            }
            if sections.len() > 10000 {
                return Err(Error::Reader);
            }
        }
        if sections.is_empty() {
            return Err(Error::Reader);
        }
        let files = self.book.list_assets();
        let header = serde_json::json!({"title":title,"position":self.position,"sections":sections,"count":files.len()});
        frame(out, header.to_string().as_bytes(), 16 << 20)?;
        let mut remaining = 256 << 20;
        for path in files {
            let bytes = self.book.load_asset(path).map_err(|_| Error::Reader)?;
            frame(out, path.as_bytes(), 65535)?;
            frame(out, &bytes, remaining.min(64 << 20))?;
            remaining -= bytes.len();
        }
        out.flush()?;
        Ok(())
    }
}
