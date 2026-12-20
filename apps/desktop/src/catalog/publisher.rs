//! The layout service shares the verified EPUB with the native fallback.
use super::reading::Images;
use super::{Catalog, Error, Result, reading::Publication};
use rusqlite::OptionalExtension;
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{Read, Write},
};

/// A preview returns only the selection boxes. Other replies include one
/// RGBA viewport, sized by the request rather than by the decoder.
pub fn read_frame(out: &mut dyn Read, msg: &Value) -> Result<(Value, Vec<u8>)> {
    let mut size = [0; 4];
    out.read_exact(&mut size)?;
    let len = u32::from_be_bytes(size) as usize;
    if len > 1 << 20 {
        return Err(Error::Reader);
    }
    let mut header = vec![0; len];
    out.read_exact(&mut header)?;
    let info = serde_json::from_slice(&header).map_err(|_| Error::Reader)?;
    let mut pixels = Vec::new();
    if msg["op"] != "preview" {
        let [w, h] = ["w", "h"].map(|key| msg[key].as_u64().unwrap_or_default());
        if !(120..=4096).contains(&w) || !(100..=4096).contains(&h) {
            return Err(Error::Invalid);
        }
        pixels.resize((w * h * 4) as usize, 0);
        out.read_exact(&mut pixels)?;
    }
    Ok((info, pixels))
}

pub type Location = [i32; 10]; // section, text offset, then eight style options
pub type Destination = (String, String, String); // path, fragment, title
pub struct Publisher {
    pub notebook: super::notebook::Notebook,
    pub key: String,
    pub book: Images,
    pub sections: Vec<Destination>,
    pub location: Location,
    pub legacy: i32,
    pub quote: String,
}
impl Catalog {
    pub fn layout(&self, publication: &Publication) -> Result<Publisher> {
        use super::reading::Block;
        let book = publication.images.clone();
        let sections = match &book {
            Images::Epub(b) => destinations(b)?,
            Images::Fixed(_) => publication
                .sections
                .iter()
                .map(|s| (s.start.to_string(), String::new(), s.title.clone()))
                .collect(),
        };
        let key = publication.key.replacen("reader:v1:", "layout:v1:", 1);
        let read = |key: &str| {
            self.db
                .query_row("SELECT value FROM catalog_meta WHERE key=?1", [key], |r| {
                    r.get::<_, String>(0)
                })
                .optional()
        };
        if let Images::Fixed(doc) = &book {
            let mut location = read(&key)?
                .and_then(|v| serde_json::from_str::<Location>(&v).ok())
                .unwrap_or([0, 0, 1, 1, 100, 0, i32::from(doc.rtl), 0, 0, 0]);
            location[0] = location[0].clamp(0, sections.len() as i32 - 1);
            location[1] = location[1].clamp(0, 1_001_000_000);
            location[3] = location[3].clamp(0, 1);
            location[4] = location[4].clamp(10, 300);
            location[5] = location[5].clamp(if doc.comic { -12288 } else { 0 }, 12288);
            location[6] = location[6].clamp(0, 1);
            location[7] = location[7].clamp(0, 1);
            return Ok(Publisher {
                notebook: self.notebook(&key)?,
                key,
                book,
                sections,
                location,
                legacy: 0,
                quote: String::new(),
            });
        }
        let p = publication.position;
        let mut legacy = 0;
        let mut quote = String::new();
        let mut location = if let Some(saved) =
            read(&key)?.and_then(|v| serde_json::from_str::<Location>(&v).ok())
        {
            saved
        } else if let Some([section, _, y, zoom]) =
            read(&key.replace("layout:v1:", "publisher:v1:"))?
                .and_then(|v| serde_json::from_str::<[i32; 4]>(&v).ok())
        {
            legacy = (y as f64 * 100. / zoom.clamp(50, 300) as f64) as i32;
            [section, -1, 1, 0, 20, 0, 1, 0, 1, 0]
        } else {
            let section = publication
                .sections
                .partition_point(|s| s.start <= p.passage)
                .saturating_sub(1);
            quote = publication.passages[p.passage]
                .blocks
                .iter()
                .find_map(|b| match b {
                    Block::Heading(t) | Block::Paragraph(t) => Some(t.chars().take(48).collect()),
                    _ => None,
                })
                .unwrap_or_default();
            [
                section as i32,
                -1,
                0, // New reflowable books use Personal; saved designs take precedence.
                1,
                p.size.into(),
                p.sans.into(),
                p.margin.into(),
                p.theme.into(),
                1,
                0,
            ]
        };
        for (value, (min, max)) in location.iter_mut().zip([
            (0, sections.len() as i32 - 1),
            (-1, i32::MAX),
            (0, 1),
            (0, 1),
            (14, 36),
            (0, 1),
            (0, 2),
            (0, super::reading::AUTO_THEME.into()),
            (0, 2),
            (0, 2),
        ]) {
            *value = (*value).clamp(min, max);
        }
        Ok(Publisher {
            notebook: self.notebook(&key)?,
            key,
            book,
            sections,
            location,
            legacy,
            quote,
        })
    }
    pub fn save_layout(&self, key: &str, location: Location) -> Result<()> {
        if !key.starts_with("layout:v1:") {
            return Err(Error::Invalid);
        }
        self.db.execute("INSERT INTO catalog_meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",rusqlite::params![key,serde_json::json!(location).to_string()])?;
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
fn destinations(book: &boko::Book) -> Result<Vec<Destination>> {
    let mut labels: HashMap<&str, Vec<(&str, &str)>> = HashMap::new();
    let mut stack: Vec<_> = book.toc().iter().rev().collect();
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
    for item in book.spine() {
        let path = book.source_id(item.id).ok_or(Error::Reader)?;
        if previous == Some(path) {
            continue;
        }
        previous = Some(path);
        if let Some(entries) = labels.get(path) {
            for &(anchor, name) in entries {
                sections.push((path.to_owned(), anchor.to_owned(), name.to_owned()));
            }
        } else {
            sections.push((
                path.to_owned(),
                String::new(),
                format!("Section {}", sections.len() + 1),
            ));
        }
        if sections.len() > 10000 {
            return Err(Error::Reader);
        }
    }
    if sections.is_empty() {
        return Err(Error::Reader);
    }

    Ok(sections)
}
impl Publisher {
    pub fn stream(&self, out: &mut impl Write) -> Result<()> {
        let book = match &self.book {
            Images::Epub(book) => book,
            Images::Fixed(doc) => {
                let bytes = doc.bytes()?;
                return frame(out, bytes, super::fixed::frame_limit(bytes));
            }
        };
        let files = book.list_assets();
        let header = serde_json::json!({"sections":self.sections,"count":files.len()});
        frame(out, header.to_string().as_bytes(), 16 << 20)?;
        let mut remaining = 256 << 20;
        for path in files {
            let bytes = book.load_asset(path).map_err(|_| Error::Reader)?;
            frame(out, path.as_bytes(), 65535)?;
            frame(out, &bytes, remaining.min(64 << 20))?;
            remaining -= bytes.len();
        }
        out.flush()?;
        Ok(())
    }
}
