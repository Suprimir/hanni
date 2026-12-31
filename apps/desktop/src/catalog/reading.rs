//! Reflowable reading order and per-edition positions. The UI receives
//! stable passages rather than parser nodes or screen-dependent page numbers.
use super::{Catalog, Error, Result};
use boko::{Book, Role};
use rusqlite::{OptionalExtension, params};
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Debug)]
pub enum Block {
    Heading(String),
    Paragraph(String),
    Image { path: String, alt: String },
}
#[derive(Default)]
pub struct Passage {
    pub blocks: Vec<Block>,
    cost: usize,
}
pub struct Section {
    pub title: String,
    pub start: usize,
}
pub struct Publication {
    pub key: String,
    pub sections: Vec<Section>,
    pub passages: Vec<Passage>,
    pub position: Position,
    pub images: Images,
}

#[derive(Clone)]
pub enum Images {
    Epub(Arc<Book>),
    Fixed(super::fixed::Document),
}
impl Images {
    pub fn load(&self, path: &str) -> Option<Vec<u8>> {
        if path.contains(':') || path.starts_with('/') || path.split('/').any(|x| x == "..") {
            return None;
        }
        let Self::Epub(book) = self else { return None };
        book.load_asset(path)
            .ok()
            .filter(|b| b.len() <= 16 * 1024 * 1024)
    }
}

// Persist the choice, not the current desktop colors. Values 0–2 predate Auto.
pub const AUTO_THEME: u8 = 3;

pub fn page_theme(theme: u8, app_dark: bool) -> u8 {
    match theme {
        0..=2 => theme,
        _ if app_dark => 2,
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub passage: usize,
    pub offset: u32,
    pub size: u8,
    pub sans: bool,
    pub theme: u8,
    pub margin: u8,
}
impl Default for Position {
    fn default() -> Self {
        Self {
            passage: 0,
            offset: 0,
            size: 20,
            sans: false,
            theme: AUTO_THEME,
            margin: 1,
        }
    }
}
impl Position {
    fn parse(raw: &str) -> Option<Self> {
        let (passage, offset, size, sans, theme, margin) =
            serde_json::from_str::<(usize, u32, u8, bool, u8, u8)>(raw).ok()?;
        Some(Self {
            passage,
            offset: offset.min(100_000),
            size: size.clamp(14, 36),
            sans,
            theme: theme.min(AUTO_THEME),
            margin: margin.min(2),
        })
    }
}

impl Catalog {
    pub(super) fn verified_binary(
        &self,
        id: &str,
        asset: Option<&str>,
        limit: u64,
        too_large: Error,
    ) -> Result<(Vec<u8>, String)> {
        use sha2::{Digest, Sha256};
        use std::{fs::File, io::Read};
        let (size, hash) = self.expected(id, asset)?;
        if size > limit {
            return Err(too_large);
        }
        let mut bytes = Vec::with_capacity(size as usize + 1);
        File::open(self.file_for(id, asset)?)?
            .take(size + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size
            || Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
                != hash
        {
            return Err(Error::Damaged);
        }
        Ok((bytes, hash))
    }

    pub(super) fn reader_source(&self, id: &str, asset: Option<&str>) -> Result<(Book, String)> {
        let path = self.file_for(id, asset)?;
        if path.extension().is_some_and(|ext| ext == "txt") {
            let (bytes, hash) = self.verified_binary(id, asset, 8 << 20, Error::Text)?;
            // Plain text has no embedded title. Use the edition name for the
            // fallback section without replacing headings found in the text.
            let title: String =
                self.db
                    .query_row("SELECT title FROM book WHERE id=?1", [id], |row| row.get(0))?;
            let title: String = title
                .chars()
                .filter(|c| !c.is_control())
                .take(500)
                .collect();
            let epub = super::rebuild::text(
                &bytes,
                &serde_json::json!({"keep_lines":true, "title": title}),
                &std::sync::atomic::AtomicBool::new(false),
            )?;
            return Ok((super::azw3::parse_epub(&epub)?, hash));
        }
        if super::literature::format(&path).is_some() {
            return self.literature_reader(id, asset);
        }
        if super::mobipocket::supported(&path) {
            return self.kindle_reader(id, asset);
        }
        if path.extension().is_none_or(|x| x != "epub") {
            return Err(Error::Reader);
        }
        self.epub_source(id, asset).map_err(|e| match e {
            Error::KindleFormat | Error::KindleLimit | Error::Zip(_) => Error::Reader,
            other => other,
        })
    }
    pub fn open_reader(&self, id: &str, asset: Option<&str>) -> Result<Publication> {
        let path = self.file_for(id, asset)?;
        let comic = super::fixed::comic(&path);
        if comic || path.extension().is_some_and(|x| x == "pdf") {
            let (doc, hash) = if comic {
                let (size, hash) = self.expected(id, asset)?;
                (
                    super::fixed::Document::reader(
                        &path,
                        size,
                        &hash,
                        self.books.parent().ok_or(Error::Invalid)?,
                    )?,
                    hash,
                )
            } else {
                let (bytes, hash) =
                    self.verified_binary(id, asset, super::fixed::MAX, Error::Pdf)?;
                (super::fixed::Document::open(bytes)?, hash)
            };
            let sections = (0..doc.pages)
                .map(|start| Section {
                    start,
                    title: format!("Page {}", start + 1),
                })
                .collect();
            let passages = (0..doc.pages).map(|_| Passage::default()).collect();
            return Ok(Publication {
                key: format!("reader:v1:{id}:{hash}"),
                sections,
                passages,
                position: Position::default(),
                images: Images::Fixed(doc),
            });
        }
        let (book, hash) = self.reader_source(id, asset)?;
        let key = format!("reader:v1:{id}:{hash}");
        let raw: Option<String> = self
            .db
            .query_row("SELECT value FROM catalog_meta WHERE key=?1", [&key], |r| {
                r.get(0)
            })
            .optional()?;
        let mut position = raw.as_deref().and_then(Position::parse).unwrap_or_default();
        let (sections, passages) = flow(&book)?;
        if position.passage >= passages.len() {
            position.passage = 0;
            position.offset = 0
        }
        Ok(Publication {
            key,
            sections,
            passages,
            position,
            images: Images::Epub(Arc::new(book)),
        })
    }
    pub fn save_position(&self, key: &str, p: Position) -> Result<()> {
        if !key.starts_with("reader:v1:") {
            return Err(Error::Invalid);
        }
        let value =
            serde_json::json!([p.passage, p.offset, p.size, p.sans, p.theme, p.margin]).to_string();
        self.db.execute(
            "INSERT INTO catalog_meta(key,value) VALUES(?1,?2)
            ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

#[derive(Default)]
struct Flow {
    sections: Vec<Section>,
    pages: Vec<Passage>,
    page: Passage,
    pending: String,
    heading: bool,
}
impl Flow {
    fn finish(&mut self) {
        if !self.page.blocks.is_empty() {
            self.pages.push(std::mem::take(&mut self.page))
        }
    }
    fn section(&mut self, title: String) {
        self.flush();
        self.finish();
        if self
            .sections
            .last()
            .is_some_and(|s| s.start == self.pages.len())
        {
            self.sections.pop();
        }
        self.sections.push(Section {
            title,
            start: self.pages.len(),
        });
    }
    fn flush(&mut self) {
        // Split unusually long paragraphs at Unicode-safe word boundaries.
        let mut part = String::new();
        let mut count = 0;
        for word in std::mem::take(&mut self.pending).split_whitespace() {
            if count > 0 && count + 1 + word.chars().take(901).count() > 900 {
                self.push_text(std::mem::take(&mut part), count);
                count = 0;
            }
            if count != 0 {
                part.push(' ');
                count += 1
            }
            for ch in word.chars() {
                if count == 900 {
                    self.push_text(std::mem::take(&mut part), count);
                    count = 0
                }
                part.push(ch);
                count += 1;
            }
        }
        if count != 0 {
            self.push_text(part, count)
        }
        self.heading = false;
    }
    fn push_text(&mut self, text: String, count: usize) {
        let cost = count + 35;
        if self.page.cost + cost > 1100 {
            self.finish()
        }
        self.page.cost += cost;
        self.page.blocks.push(if self.heading {
            Block::Heading(text)
        } else {
            Block::Paragraph(text)
        });
    }
}

fn flow(book: &Book) -> Result<(Vec<Section>, Vec<Passage>)> {
    let mut toc: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    let mut stack: Vec<_> = book.toc().iter().rev().collect();
    while let Some(t) = stack.pop() {
        let (path, anchor) = t.href.split_once('#').unwrap_or((&t.href, ""));
        if !t.title.trim().is_empty() {
            toc.entry(path)
                .or_default()
                .entry(anchor)
                .or_insert(t.title.trim());
        }
        stack.extend(t.children.iter().rev());
    }
    let mut flow = Flow::default();
    let mut total = 0usize;
    let mut previous = None;
    for entry in book.spine() {
        let path = book.source_id(entry.id).ok_or(Error::Reader)?;
        if previous == Some(path) {
            continue;
        }
        previous = Some(path);
        let chapter = book.load_chapter(entry.id).map_err(|_| Error::Reader)?;
        total = total.saturating_add(chapter.text_buffer().len() + chapter.node_count() * 16);
        if total > 96 * 1024 * 1024 {
            return Err(Error::Reader);
        }
        let labels = toc.get(path);
        let start = flow.pages.len();
        let mut first_heading = None;
        if let Some(title) = labels.and_then(|m| m.get("")) {
            flow.section(title.to_string());
        }
        for id in chapter.iter_dfs() {
            let node = chapter.node(id).ok_or(Error::Reader)?;
            if let Some(label) = chapter.semantics.id(id).and_then(|a| labels?.get(a)) {
                flow.section(label.to_string());
            }
            match node.role {
                Role::Text => flow.pending.push_str(chapter.text(node.text)),
                Role::Inline | Role::Link => {}
                role => {
                    if flow.heading && first_heading.is_none() && !flow.pending.trim().is_empty() {
                        first_heading =
                            Some(flow.pending.trim().chars().take(96).collect::<String>());
                    }
                    flow.flush();
                    match role {
                        Role::Heading(_) => flow.heading = true,
                        Role::ListItem => flow.pending.push_str("• "),
                        Role::Image => {
                            let path = chapter.semantics.src(id).unwrap_or_default().to_string();
                            let alt = chapter.semantics.alt(id).unwrap_or_default().to_string();
                            flow.finish();
                            flow.page.blocks.push(Block::Image { path, alt });
                            flow.finish();
                        }
                        Role::Rule => flow.pending.push('⁂'),
                        _ => {}
                    }
                }
            }
        }
        flow.flush();
        flow.finish();
        if flow.pages.len() > start
            && !flow
                .sections
                .iter()
                .rev()
                .take_while(|s| s.start >= start)
                .any(|s| s.start == start)
        {
            let title = labels
                .and_then(|m| {
                    if m.len() == 1 {
                        m.values().next()
                    } else {
                        None
                    }
                })
                .map(|s| s.to_string())
                .or(first_heading)
                .unwrap_or_else(|| format!("Section {}", flow.sections.len() + 1));
            let at = flow.sections.partition_point(|s| s.start < start);
            flow.sections.insert(at, Section { title, start });
        }
        if flow.pages.len() > 100_000 {
            return Err(Error::Reader);
        }
    }
    flow.sections.retain(|s| s.start < flow.pages.len());
    if flow.pages.is_empty() {
        return Err(Error::Reader);
    }
    Ok((flow.sections, flow.pages))
}
