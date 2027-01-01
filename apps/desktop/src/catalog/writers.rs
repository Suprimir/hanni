//! Bounded, offline EPUB output writers.
//!
//! `convert` parses a reflowable EPUB once into a small passive document model
//! (headings, styled paragraphs, preformatted text, images and metadata) and
//! renders it as TXT, standalone HTML, DOCX, RTF, FB2, KEPUB, legacy MOBI or a
//! printable PDF. Nothing is fetched and no file outside the supplied bytes is
//! opened. Scripts, event handlers, styles, links and fonts from the source are
//! never carried over. PDF layout runs in the isolated `hanni-print` helper.
use super::{Error, Result};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
};

mod block;
mod docx;
mod epub;
mod fb2;
mod html;
mod mobi;
mod model;
mod pdf;
mod rtf;
mod text;

use block::{Block, Run};
use model::Book;

/// Largest accepted EPUB.
pub const MAX_INPUT: usize = 64 << 20;
/// Largest produced file.
pub const MAX_OUTPUT: usize = 256 << 20;
/// Output extensions accepted by [`convert`].
pub const FORMATS: [&str; 9] = [
    "txt", "html", "htm", "docx", "rtf", "fb2", "kepub", "mobi", "pdf",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Paper {
    A4,
    Letter,
    A5,
}
impl Paper {
    /// Width and height in millimetres.
    fn mm(self) -> (f64, f64) {
        match self {
            Self::A4 => (210.0, 297.0),
            Self::Letter => (215.9, 279.4),
            Self::A5 => (148.0, 210.0),
        }
    }
    fn twips(self, mm: f64) -> i64 {
        (mm * 1440.0 / 25.4).round() as i64
    }
}

struct Options {
    paper: Paper,
    /// Page margin in millimetres.
    margin: f64,
    /// Body font size in points.
    font: f64,
    title: Option<String>,
    author: Option<String>,
}
impl Options {
    fn parse(value: &serde_json::Value) -> Result<Self> {
        let mut o = Self {
            paper: Paper::A4,
            margin: 20.0,
            font: 12.0,
            title: None,
            author: None,
        };
        let map = match value {
            serde_json::Value::Null => return Ok(o),
            serde_json::Value::Object(m) => m,
            _ => return Err(Error::Invalid),
        };
        let number = |v: &serde_json::Value, lo: f64, hi: f64| {
            v.as_f64()
                .filter(|n| n.is_finite() && (lo..=hi).contains(n))
                .ok_or(Error::Invalid)
        };
        let string = |v: &serde_json::Value| match v {
            serde_json::Value::Null => Ok(None),
            serde_json::Value::String(s) => {
                let s = line(s);
                Ok((!s.is_empty()).then_some(s))
            }
            _ => Err(Error::Invalid),
        };
        for (key, v) in map {
            match key.as_str() {
                "paper" | "paper_size" => {
                    o.paper = match v.as_str().map(str::to_ascii_lowercase).as_deref() {
                        Some("a4") => Paper::A4,
                        Some("letter") => Paper::Letter,
                        Some("a5") => Paper::A5,
                        _ => return Err(Error::Invalid),
                    }
                }
                "margins" | "margin" => o.margin = number(v, 0.0, 50.0)?,
                "font_size" => o.font = number(v, 6.0, 36.0)?,
                "title" => o.title = string(v)?,
                "author" => o.author = string(v)?,
                _ => {}
            }
        }
        Ok(o)
    }
}

/// Convert EPUB bytes into the file format named by `to` (a lowercase
/// extension: txt, html, htm, docx, rtf, fb2, kepub, mobi or pdf).
pub fn convert(
    data: &[u8],
    to: &str,
    options: &serde_json::Value,
    cancel: &AtomicBool,
) -> Result<Vec<u8>> {
    let to = to.trim().trim_start_matches('.').to_ascii_lowercase();
    let to = if to == "kepub.epub" {
        "kepub".into()
    } else {
        to
    };
    if !FORMATS.contains(&to.as_str()) {
        return Err(Error::Invalid);
    }
    let opts = Options::parse(options)?;
    check(cancel)?;
    let mut book = model::parse(data, cancel, to == "pdf")?;
    if let Some(t) = &opts.title {
        book.meta.title = t.clone();
    }
    if let Some(a) = &opts.author {
        book.meta.authors = vec![a.clone()];
    }
    check(cancel)?;
    let out = match to.as_str() {
        "txt" => text::write(&book),
        "html" | "htm" => html::write(&book, &opts),
        "docx" => docx::write(&book, &opts)?,
        "rtf" => rtf::write(&book, &opts),
        "fb2" => fb2::write(&book)?,
        "kepub" => epub::write(&book)?,
        "mobi" => mobi::write(&book)?,
        _ => pdf::write(&book, &opts, cancel)?,
    };
    check(cancel)?;
    if out.is_empty() || out.len() > MAX_OUTPUT {
        return Err(Error::KindleLimit);
    }
    Ok(out)
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

/// Characters allowed in XML 1.0 documents.
fn valid(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// A single trimmed line of at most 512 characters without control characters.
fn line(s: &str) -> String {
    let mut out = String::new();
    for word in s.split(|c: char| c.is_whitespace() && c != '\u{a0}') {
        let word: String = word
            .chars()
            .filter(|c| valid(*c) && !c.is_control())
            .collect();
        if word.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&word);
    }
    out.chars().take(512).collect()
}

/// Escape for XML/HTML text and double-quoted attributes. Invalid characters
/// are dropped and carriage returns removed.
fn xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if valid(c) => out.push(c),
            _ => {}
        }
    }
    out
}

/// A conservative BCP 47 like tag, or None.
fn language(tag: &str) -> Option<String> {
    let t = tag.trim();
    (!t.is_empty()
        && t.len() <= 35
        && t.split('-')
            .all(|p| !p.is_empty() && p.len() <= 8 && p.chars().all(|c| c.is_ascii_alphanumeric())))
    .then(|| t.to_owned())
}

fn plain(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

/// Keep the source block and its formatting when it already supplies the title.
fn starts_with_title(book: &Book) -> bool {
    match book.chapters.iter().flatten().next() {
        Some(
            Block::Heading(_, runs)
            | Block::Para {
                runs,
                indent: 0,
                quote: false,
            },
        ) => plain(runs)
            .split_whitespace()
            .eq(book.meta.title.split_whitespace()),
        _ => false,
    }
}

/// First heading of a chapter, flattened.
fn chapter_title(blocks: &[Block]) -> Option<String> {
    blocks.iter().find_map(|b| match b {
        Block::Heading(_, runs) => Some(line(&plain(runs))).filter(|s| !s.is_empty()),
        _ => None,
    })
}

/// Inline markup. `tags` are the bold, italic and monospace element names.
/// Newlines become `br` (an empty `br` leaves them as separate pieces).
fn inline(
    runs: &[Run],
    tags: (&str, &str, &str),
    br: &str,
    mut text: impl FnMut(&str) -> String,
) -> String {
    let mut out = String::new();
    for run in runs {
        let mut piece = String::new();
        for (i, part) in run.text.split('\n').enumerate() {
            if i > 0 {
                piece.push_str(br);
            }
            if !part.is_empty() {
                piece.push_str(&text(part));
            }
        }
        for (on, tag) in [(run.mono, tags.2), (run.italic, tags.1), (run.bold, tags.0)] {
            if on && !piece.is_empty() {
                piece = format!("<{tag}>{piece}</{tag}>");
            }
        }
        out.push_str(&piece);
    }
    out
}

/// An image the target format can embed, transcoded when necessary.
struct Img<'a> {
    data: Cow<'a, [u8]>,
    mime: &'static str,
    w: u32,
    h: u32,
}
impl Img<'_> {
    fn ext(&self) -> &'static str {
        match self.mime {
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            "image/webp" => "webp",
            _ => "png",
        }
    }
}

/// Images referenced by the chapters (and cover) in a form the target accepts.
fn used_images<'a>(book: &'a Book, allowed: &[&str]) -> BTreeMap<usize, Img<'a>> {
    let mut ids: Vec<usize> = book.cover.into_iter().collect();
    for b in book.chapters.iter().flatten() {
        if let Block::Image { id, .. } = b {
            ids.push(*id);
        }
    }
    let mut out = BTreeMap::new();
    for id in ids {
        if let std::collections::btree_map::Entry::Vacant(slot) = out.entry(id)
            && let Some(img) = book.images.get(id).and_then(|i| i.usable(allowed))
        {
            slot.insert(img);
        }
    }
    out
}

fn contents(book: &Book) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (i, ch) in book.chapters.iter().enumerate() {
        let title = chapter_title(ch).unwrap_or_else(|| {
            if i == 0 {
                book.meta.title.clone()
            } else {
                format!("Section {}", i + 1)
            }
        });
        out.push((i, title));
    }
    out
}

/// UTC calendar fields of a Unix time.
fn civil(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (
        y,
        m,
        d,
        (rem / 3600) as u32,
        (rem % 3600 / 60) as u32,
        (rem % 60) as u32,
    )
}
fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
/// Current UTC time as `YYYY-MM-DDTHH:MM:SSZ`.
fn iso_now() -> String {
    let (y, m, d, h, mi, s) = civil(unix_now());
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}
