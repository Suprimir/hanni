//! EPUB to a small passive document model. Only structure, text, raster images
//! and (for PDF) links within the book survive.
use super::{Block, Error, MAX_INPUT, Result, Run, check, line, valid};
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
    sync::atomic::AtomicBool,
};
use zip::ZipArchive;

mod contents;

const MAX_ENTRY: u64 = 16 << 20;
const MAX_IMAGE: u64 = 32 << 20;
const MAX_UNPACKED: u64 = 256 << 20;
const MAX_IMAGES_TOTAL: u64 = 160 << 20;
const MAX_TEXT: usize = 64 << 20;
const MAX_PIXELS: u64 = 100_000_000;
const MAX_TRANSCODE_PIXELS: u64 = 40_000_000;

pub struct Image {
    pub data: Vec<u8>,
    pub mime: &'static str,
    pub w: u32,
    pub h: u32,
}
impl Image {
    pub fn usable(&self, allowed: &[&str]) -> Option<super::Img<'_>> {
        if allowed.contains(&self.mime) {
            return Some(super::Img {
                data: Cow::Borrowed(&self.data),
                mime: self.mime,
                w: self.w,
                h: self.h,
            });
        }
        if u64::from(self.w) * u64::from(self.h) > MAX_TRANSCODE_PIXELS
            || !allowed.contains(&"image/png")
        {
            return None;
        }
        let mut reader = image::ImageReader::new(Cursor::new(&self.data));
        reader.set_format(image::ImageFormat::WebP);
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(512 << 20);
        reader.limits(limits);
        let decoded = reader.decode().ok()?;
        let mut out = Cursor::new(Vec::new());
        decoded.write_to(&mut out, image::ImageFormat::Png).ok()?;
        Some(super::Img {
            data: Cow::Owned(out.into_inner()),
            mime: "image/png",
            w: self.w,
            h: self.h,
        })
    }
}

#[derive(Default)]
pub struct Meta {
    pub title: String,
    pub authors: Vec<String>,
    pub language: String,
    pub identifier: String,
    pub publisher: String,
    pub date: String,
    pub description: String,
}

/// An entry of the table of contents and the block where it starts.
pub struct Entry {
    pub level: u8,
    pub title: String,
    pub chapter: usize,
    pub block: usize,
}

pub struct Book {
    pub meta: Meta,
    pub chapters: Vec<Vec<Block>>,
    pub images: Vec<Image>,
    pub cover: Option<usize>,
    pub contents: Vec<Entry>,
    pub targets: Vec<Option<(usize, usize)>>,
}

struct Pkg<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    names: HashMap<String, usize>,
    read: u64,
    images: Vec<Image>,
    seen: HashMap<String, Option<usize>>,
    image_bytes: u64,
}

impl<'a> Pkg<'a> {
    fn open(data: &'a [u8]) -> Result<Self> {
        let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|_| Error::Reader)?;
        if zip.len() > 10_000 {
            return Err(Error::KindleLimit);
        }
        let mut names = HashMap::new();
        let mut total = 0u64;
        for i in 0..zip.len() {
            let f = zip.by_index_raw(i).map_err(|_| Error::Reader)?;
            total = total.saturating_add(f.size());
            if total > MAX_UNPACKED {
                return Err(Error::KindleLimit);
            }
            if !f.is_dir() {
                names.insert(f.name().map_err(|_| Error::Reader)?.into_owned(), i);
            }
        }
        Ok(Self {
            zip,
            names,
            read: 0,
            images: Vec::new(),
            seen: HashMap::new(),
            image_bytes: 0,
        })
    }

    fn bytes(&mut self, name: &str, limit: u64) -> Result<Option<Vec<u8>>> {
        let Some(&i) = self.names.get(name) else {
            return Ok(None);
        };
        let file = self.zip.by_index(i).map_err(|_| Error::Reader)?;
        if file.size() > limit {
            return Err(Error::KindleLimit);
        }
        let mut out = Vec::new();
        file.take(limit + 1)
            .read_to_end(&mut out)
            .map_err(|_| Error::Reader)?;
        if out.len() as u64 > limit {
            return Err(Error::KindleLimit);
        }
        self.read += out.len() as u64;
        if self.read > MAX_UNPACKED {
            return Err(Error::KindleLimit);
        }
        Ok(Some(out))
    }

    fn text(&mut self, name: &str, limit: u64) -> Result<Option<String>> {
        Ok(self.bytes(name, limit)?.map(|b| decode(&b)))
    }

    /// Load and validate a raster image by archive path.
    fn image(&mut self, path: &str) -> Result<Option<usize>> {
        if let Some(r) = self.seen.get(path) {
            return Ok(*r);
        }
        let found = match self.bytes(path, MAX_IMAGE)? {
            Some(data) if self.images.len() < 5000 => {
                self.image_bytes += data.len() as u64;
                if self.image_bytes > MAX_IMAGES_TOTAL {
                    return Err(Error::KindleLimit);
                }
                sniff(data).map(|img| {
                    self.images.push(img);
                    self.images.len() - 1
                })
            }
            _ => None,
        };
        self.seen.insert(path.to_owned(), found);
        Ok(found)
    }
}

fn decode(b: &[u8]) -> String {
    if let Some((enc, skip)) = encoding_rs::Encoding::for_bom(b) {
        return enc.decode_without_bom_handling(&b[skip..]).0.into_owned();
    }
    match std::str::from_utf8(b) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252
            .decode_without_bom_handling(b)
            .0
            .into_owned(),
    }
}

fn sniff(data: Vec<u8>) -> Option<Image> {
    let mime = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        "image/gif"
    } else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        "image/webp"
    } else {
        return None;
    };
    let (w, h) = dimensions(&data, mime)?;
    (w > 0 && h > 0 && w <= 40_000 && h <= 40_000 && u64::from(w) * u64::from(h) <= MAX_PIXELS)
        .then_some(Image { data, mime, w, h })
}

fn dimensions(d: &[u8], mime: &str) -> Option<(u32, u32)> {
    let be =
        |i: usize| -> Option<u32> { Some(u32::from_be_bytes(d.get(i..i + 4)?.try_into().ok()?)) };
    match mime {
        "image/png" => {
            if d.get(12..16)? != b"IHDR" {
                return None;
            }
            Some((be(16)?, be(20)?))
        }
        "image/gif" => Some((
            u32::from(u16::from_le_bytes(d.get(6..8)?.try_into().ok()?)),
            u32::from(u16::from_le_bytes(d.get(8..10)?.try_into().ok()?)),
        )),
        "image/jpeg" => {
            let mut i = 2;
            while i + 9 < d.len() {
                if d[i] != 0xff {
                    i += 1;
                    continue;
                }
                let m = d[i + 1];
                if m == 0xff {
                    i += 1;
                    continue;
                }
                if matches!(m, 0x01 | 0xd0..=0xd8) {
                    i += 2;
                    continue;
                }
                let len = usize::from(u16::from_be_bytes([d[i + 2], d[i + 3]]));
                if matches!(m, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
                    let h = u32::from(u16::from_be_bytes([d[i + 5], d[i + 6]]));
                    let w = u32::from(u16::from_be_bytes([d[i + 7], d[i + 8]]));
                    return Some((w, h));
                }
                if len < 2 {
                    return None;
                }
                i += 2 + len;
            }
            None
        }
        _ => image::ImageReader::new(Cursor::new(d))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok(),
    }
}

/// Resolve `href` against the archive directory `dir`, dropping the query and
/// fragment and refusing to leave the archive.
fn resolve(dir: &str, href: &str) -> Option<String> {
    let href = href.split(['#', '?']).next()?;
    if href.is_empty() {
        return None;
    }
    if let Some(colon) = href.find(':')
        && href.find('/').is_none_or(|slash| colon < slash)
    {
        return None;
    }
    let decoded = percent(href);
    let mut parts: Vec<&str> = if decoded.starts_with('/') {
        Vec::new()
    } else {
        dir.split('/').filter(|p| !p.is_empty()).collect()
    };
    for p in decoded.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}
fn percent(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn dirname(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

fn chapter(source: String, xhtml: bool) -> RcDom {
    // HTML treats <pre/> as an opening tag and swallows the headings and links
    // that follow. Respect XML empty elements in well-formed XHTML.
    if xhtml && source.contains("/>") {
        let dom = xml5ever::driver::parse_document(RcDom::default(), Default::default())
            .one(source.as_str());
        if dom.errors.borrow().is_empty() {
            return dom;
        }
    }
    html5ever::parse_document(RcDom::default(), Default::default()).one(source)
}

pub fn parse(data: &[u8], cancel: &AtomicBool, pdf: bool) -> Result<Book> {
    if data.len() > MAX_INPUT {
        return Err(Error::KindleLimit);
    }
    let mut pkg = Pkg::open(data)?;
    let xml_options = || roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let container = pkg
        .text("META-INF/container.xml", 1 << 20)?
        .ok_or(Error::Reader)?;
    let container = roxmltree::Document::parse_with_options(&container, xml_options())
        .map_err(|_| Error::Reader)?;
    let opf_path = container
        .descendants()
        .find(|n| n.has_tag_name("rootfile"))
        .and_then(|n| n.attribute("full-path"))
        .and_then(|p| resolve("", p))
        .ok_or(Error::Reader)?;
    let opf_text = pkg.text(&opf_path, 4 << 20)?.ok_or(Error::Reader)?;
    let opf = roxmltree::Document::parse_with_options(&opf_text, xml_options())
        .map_err(|_| Error::Reader)?;
    let opf_dir = dirname(&opf_path).to_owned();

    let mut meta = Meta::default();
    let text_of = |n: roxmltree::Node| {
        line(
            &n.descendants()
                .filter(|d| d.is_text())
                .filter_map(|d| d.text())
                .collect::<Vec<_>>()
                .join(" "),
        )
    };
    for n in opf.descendants().filter(|n| n.is_element()) {
        let under_metadata = n.parent().is_some_and(|p| p.has_tag_name("metadata"));
        if !under_metadata {
            continue;
        }
        let value = text_of(n);
        if value.is_empty() {
            continue;
        }
        match n.tag_name().name() {
            "title" if meta.title.is_empty() => meta.title = value,
            "creator" if meta.authors.len() < 32 => meta.authors.push(value),
            "language" if meta.language.is_empty() => meta.language = value,
            "identifier" if meta.identifier.is_empty() => meta.identifier = value,
            "publisher" if meta.publisher.is_empty() => meta.publisher = value,
            "date" if meta.date.is_empty() => meta.date = value,
            "description" if meta.description.is_empty() => {
                meta.description = n
                    .descendants()
                    .filter(|d| d.is_text())
                    .filter_map(|d| d.text())
                    .collect::<Vec<_>>()
                    .join(" ")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .filter(|c| valid(*c) && !c.is_control())
                    .take(4000)
                    .collect()
            }
            _ => {}
        }
    }
    if meta.title.is_empty() {
        meta.title = "Untitled".into();
    }

    struct Item {
        href: String,
        media: String,
        props: String,
    }
    let mut manifest: HashMap<&str, Item> = HashMap::new();
    for n in opf.descendants().filter(|n| n.has_tag_name("item")) {
        if let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) {
            manifest.insert(
                id,
                Item {
                    href: href.to_owned(),
                    media: n
                        .attribute("media-type")
                        .unwrap_or_default()
                        .to_ascii_lowercase(),
                    props: n.attribute("properties").unwrap_or_default().to_owned(),
                },
            );
        }
    }
    let cover_item = opf
        .descendants()
        .find(|n| n.has_tag_name("meta") && n.attribute("name") == Some("cover"))
        .and_then(|n| n.attribute("content"))
        .and_then(|id| manifest.get(id))
        .or_else(|| {
            manifest
                .values()
                .find(|i| i.props.split_whitespace().any(|p| p == "cover-image"))
        })
        .map(|i| i.href.clone());

    let path = |item: &Item| resolve(&opf_dir, &item.href);
    let nav = manifest
        .values()
        .find(|i| i.props.split_whitespace().any(|p| p == "nav"))
        .and_then(path);
    let ncx = opf
        .descendants()
        .find(|n| n.has_tag_name("spine"))
        .and_then(|n| manifest.get(n.attribute("toc")?))
        .or_else(|| {
            manifest
                .values()
                .find(|i| i.media == "application/x-dtbncx+xml")
        })
        .and_then(path);
    let links = contents::read(&mut pkg, nav.as_deref(), ncx.as_deref())?;
    // Links can point both forwards and backwards in the spine.
    let mut targets = Vec::new();
    let mut files = HashMap::new();
    let wanted: HashSet<&str> = links
        .iter()
        .filter_map(|l| l.target.as_ref()?.1.as_deref())
        .collect();

    let mut chapters = Vec::new();
    let mut total_text = 0usize;
    for n in opf.descendants().filter(|n| n.has_tag_name("itemref")) {
        check(cancel)?;
        if n.attribute("linear") == Some("no") {
            continue;
        }
        let Some(item) = n.attribute("idref").and_then(|id| manifest.get(id)) else {
            continue;
        };
        let lower = item.href.to_ascii_lowercase();
        let page = matches!(item.media.as_str(), "application/xhtml+xml" | "text/html")
            || lower.ends_with(".xhtml")
            || lower.ends_with(".html")
            || lower.ends_with(".htm");
        if !page || item.props.split_whitespace().any(|p| p == "nav") {
            continue;
        }
        let Some(path) = resolve(&opf_dir, &item.href) else {
            continue;
        };
        let Some(source) = pkg.text(&path, MAX_ENTRY)? else {
            continue;
        };
        let dom = chapter(source, item.media == "application/xhtml+xml");
        let mut walk = Walk {
            pkg: &mut pkg,
            path: &path,
            targets: pdf.then_some(&mut targets),
            link: None,
            in_contents: false,
            dir: dirname(&path).to_owned(),
            blocks: Vec::new(),
            cur: Vec::new(),
            space: true,
            indent: 0,
            quote: false,
            style: (false, false, false),
            lists: Vec::new(),
            marker: None,
            nodes: 0,
            text: total_text,
            wanted: &wanted,
            places: HashMap::new(),
        };
        walk.node(&dom.document, 0)?;
        walk.flush();
        total_text = walk.text;
        let (blocks, places) = (walk.blocks, walk.places);
        files.entry(path).or_insert((chapters.len(), places));
        if !blocks.is_empty() {
            chapters.push(blocks);
        }
    }
    if chapters.is_empty() {
        return Err(Error::Reader);
    }
    // An empty page break at the end of a file introduces the next printed
    // page. Ordinary end anchors stay on the last block in their own file.
    let destination = |chapter: usize, anchor: Anchor| {
        let blocks = chapters.get(chapter)?;
        if pdf && anchor.page_break && anchor.block == blocks.len() && chapter + 1 < chapters.len()
        {
            Some((chapter + 1, 0))
        } else {
            Some((chapter, anchor.block.min(blocks.len() - 1)))
        }
    };
    let mut entries: Vec<Entry> = Vec::new();
    // Backwards, as an entry that only groups others starts where the next one does.
    for link in links.into_iter().rev() {
        let place = match &link.target {
            Some((path, id)) => files.get(path).and_then(|(chapter, places)| {
                let anchor = id.as_ref().and_then(|id| places.get(id));
                destination(*chapter, anchor.copied().unwrap_or_default())
            }),
            None => entries.last().map(|e| (e.chapter, e.block)),
        };
        if let Some((chapter, block)) = place
            && !link.title.is_empty()
        {
            entries.push(Entry {
                level: link.level,
                title: link.title,
                chapter,
                block,
            });
        }
    }
    entries.reverse();
    let targets = targets
        .into_iter()
        .map(|(path, fragment)| {
            let &(chapter, ref places) = files.get(&path)?;
            let anchor = match fragment {
                Some(id) => *places.get(&id)?,
                None => Anchor::default(),
            };
            destination(chapter, anchor)
        })
        .collect();
    let cover = match cover_item.and_then(|h| resolve(&opf_dir, &h)) {
        Some(p) => pkg.image(&p)?,
        None => None,
    };
    Ok(Book {
        meta,
        chapters,
        images: pkg.images,
        cover,
        contents: entries,
        targets,
    })
}

#[derive(Clone, Copy, Default)]
struct Anchor {
    block: usize,
    page_break: bool,
}

struct Walk<'p, 'a> {
    pkg: &'p mut Pkg<'a>,
    path: &'p str,
    targets: Option<&'p mut Vec<(String, Option<String>)>>,
    link: Option<usize>,
    in_contents: bool,
    dir: String,
    blocks: Vec<Block>,
    cur: Vec<Run>,
    space: bool,
    indent: u8,
    quote: bool,
    style: (bool, bool, bool),
    lists: Vec<Option<u32>>,
    marker: Option<String>,
    nodes: usize,
    text: usize,
    wanted: &'p HashSet<&'p str>,
    /// The block of each named place needed by the contents or internal links.
    places: HashMap<String, Anchor>,
}

const BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "body",
    "caption",
    "center",
    "dd",
    "details",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "header",
    "hgroup",
    "html",
    "main",
    "nav",
    "ol",
    "p",
    "section",
    "summary",
    "table",
    "tbody",
    "tfoot",
    "thead",
    "tr",
    "ul",
    "li",
    "legend",
    "menu",
    "tbody",
];
const SKIPPED: &[&str] = &[
    "script", "style", "head", "title", "template", "noscript", "audio", "video", "iframe",
    "object", "embed", "canvas", "button", "input", "select", "textarea", "math", "rt", "rp",
    "link", "meta",
];

fn heading(tag: &str) -> bool {
    matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

fn attr(attrs: &[html5ever::Attribute], key: &str) -> Option<String> {
    attrs
        .iter()
        .find(|a| &*a.name.local == key)
        .map(|a| a.value.to_string())
}

fn trimmed(mut runs: Vec<Run>) -> Vec<Run> {
    let strip = |s: &str| s.trim_matches([' ', '\n']).len();
    let _ = strip;
    while let Some(first) = runs.first_mut() {
        first.text = first.text.trim_start_matches([' ', '\n']).to_owned();
        if first.text.is_empty() {
            runs.remove(0);
        } else {
            break;
        }
    }
    while let Some(last) = runs.last_mut() {
        last.text = last.text.trim_end_matches([' ', '\n']).to_owned();
        if last.text.is_empty() {
            runs.pop();
        } else {
            break;
        }
    }
    runs
}

impl Walk<'_, '_> {
    fn add(&mut self, c: char) {
        let (bold, italic, mono) = self.style;
        match self.cur.last_mut() {
            Some(r) if (r.bold, r.italic, r.mono) == self.style && r.link == self.link => {
                r.text.push(c)
            }
            _ => self.cur.push(Run {
                text: c.to_string(),
                bold,
                italic,
                mono,
                link: self.link,
            }),
        }
        self.text += c.len_utf8();
    }

    fn push_text(&mut self, s: &str) {
        for c in s.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                if !self.space {
                    self.add(' ');
                }
                self.space = true;
            } else if valid(c) && !c.is_control() {
                self.add(c);
                self.space = false;
            }
        }
    }

    fn flush(&mut self) {
        let runs = trimmed(std::mem::take(&mut self.cur));
        self.space = true;
        if runs.is_empty() {
            return;
        }
        let mut runs = runs;
        if let Some(m) = self.marker.take() {
            runs.insert(
                0,
                Run {
                    text: m,
                    ..Run::default()
                },
            );
        }
        self.blocks.push(Block::Para {
            runs,
            indent: self.indent,
            quote: self.quote,
        });
    }

    fn children(&mut self, n: &Handle, depth: usize) -> Result<()> {
        let kids = n.children.borrow().clone();
        for k in &kids {
            self.node(k, depth + 1)?;
        }
        Ok(())
    }

    fn image(&mut self, href: &str, alt: &str) -> Result<()> {
        if let Some(path) = resolve(&self.dir, href)
            && let Some(id) = self.pkg.image(&path)?
        {
            self.blocks.push(Block::Image { id, alt: line(alt) });
        }
        Ok(())
    }

    fn collect(n: &Handle, out: &mut String, depth: usize) {
        if depth > 200 || out.len() > MAX_TEXT {
            return;
        }
        match &n.data {
            NodeData::Text { contents } => out.extend(
                contents
                    .borrow()
                    .chars()
                    .filter(|c| valid(*c) && (*c == '\n' || *c == '\t' || !c.is_control())),
            ),
            NodeData::Element { name, .. } => {
                let tag = name.local.as_ref();
                if tag == "br" {
                    out.push('\n');
                } else if !SKIPPED.contains(&tag) {
                    for k in n.children.borrow().iter() {
                        Self::collect(k, out, depth + 1);
                    }
                }
            }
            _ => {
                for k in n.children.borrow().iter() {
                    Self::collect(k, out, depth + 1);
                }
            }
        }
    }

    fn node(&mut self, n: &Handle, depth: usize) -> Result<()> {
        self.nodes += 1;
        if self.nodes > 2_000_000 || self.text > MAX_TEXT {
            return Err(Error::KindleLimit);
        }
        if depth > 200 {
            return Ok(());
        }
        let (name, attrs) = match &n.data {
            NodeData::Text { contents } => {
                self.push_text(&contents.borrow());
                return Ok(());
            }
            NodeData::Element { name, attrs, .. } => (name, attrs.borrow()),
            NodeData::Document => return self.children(n, depth),
            _ => return Ok(()),
        };
        let tag = name.local.as_ref();
        let css = attr(&attrs, "style")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .replace(' ', "");
        if attr(&attrs, "hidden").is_some()
            || css.contains("display:none")
            || SKIPPED.contains(&tag)
        {
            return Ok(());
        }
        // Finish pending text before recording a block destination. A lone
        // line break is discarded by flush, while text before an image counts.
        if BLOCKS.contains(&tag) || heading(tag) || matches!(tag, "pre" | "hr" | "img" | "image") {
            self.flush();
        }
        if let Some(id) = attr(&attrs, "id").or_else(|| attr(&attrs, "name"))
            && (self.targets.is_some() || self.wanted.contains(id.as_str()))
        {
            // XML exposes the local name of epub:type. HTML keeps its prefix.
            let page_break = id
                .strip_prefix("Page_")
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                || attrs.iter().any(|attr| {
                    let token = match attr.name.local.as_ref() {
                        "type" | "epub:type" => "pagebreak",
                        "role" => "doc-pagebreak",
                        _ => return false,
                    };
                    attr.value.split_ascii_whitespace().any(|t| t == token)
                });
            self.places.entry(id).or_insert(Anchor {
                block: self.blocks.len(),
                page_break,
            });
        }
        let saved = (self.style, self.indent, self.quote, self.in_contents);
        if matches!(tag, "nav" | "table") {
            self.in_contents |= ["type", "epub:type", "role", "summary", "data-summary"]
                .iter()
                .filter_map(|name| attr(&attrs, name))
                .any(|value| {
                    matches!(
                        value.trim().to_ascii_lowercase().as_str(),
                        "toc" | "doc-toc" | "contents" | "table of contents"
                    )
                });
        }
        let style = &mut self.style;
        match tag {
            "b" | "strong" | "th" => style.0 = true,
            "i" | "em" | "cite" | "dfn" | "var" => style.1 = true,
            "code" | "tt" | "kbd" | "samp" => style.2 = true,
            _ => {}
        }
        if css.contains("font-weight:bold") || css.contains("font-weight:700") {
            style.0 = true;
        }
        if css.contains("font-style:italic") {
            style.1 = true;
        }
        match tag {
            "a" if self.targets.is_some() => {
                let previous = self.link;
                self.link = attr(&attrs, "href").and_then(|href| self.link_to(href.trim()));
                drop(attrs);
                self.children(n, depth)?;
                self.link = previous;
            }
            "br" => {
                self.add('\n');
                self.space = true;
            }
            "hr" => {
                self.blocks.push(Block::Rule);
            }
            "img" => {
                let src = attr(&attrs, "src").unwrap_or_default();
                let alt = attr(&attrs, "alt").unwrap_or_default();
                drop(attrs);
                self.image(&src, &alt)?;
            }
            "image" => {
                let src = attr(&attrs, "href").unwrap_or_default();
                drop(attrs);
                self.image(&src, "")?;
            }
            _ if heading(tag) => {
                drop(attrs);
                self.marker = None;
                self.children(n, depth)?;
                let runs = trimmed(std::mem::take(&mut self.cur));
                self.space = true;
                if !runs.is_empty() {
                    let level = tag.as_bytes()[1] - b'0';
                    self.blocks.push(Block::Heading(level, runs));
                }
            }
            "pre" => {
                drop(attrs);
                let mut text = String::new();
                Self::collect(n, &mut text, 0);
                self.text += text.len();
                let text = text.replace("\r\n", "\n");
                let text = text.trim_matches('\n').trim_end().to_owned();
                if !text.trim().is_empty() {
                    self.blocks.push(Block::Pre(text));
                }
            }
            "ul" | "ol" => {
                drop(attrs);
                self.lists.push((tag == "ol").then_some(0));
                self.indent = self.indent.saturating_add(1).min(8);
                self.children(n, depth)?;
                self.flush();
                self.lists.pop();
            }
            "li" => {
                drop(attrs);
                self.marker = Some(match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{n}. ")
                    }
                    _ => "\u{2022} ".to_owned(),
                });
                self.children(n, depth)?;
                self.flush();
                self.marker = None;
            }
            "blockquote" => {
                drop(attrs);
                self.indent = self.indent.saturating_add(1).min(8);
                self.quote = true;
                self.children(n, depth)?;
                self.flush();
            }
            "dd" => {
                drop(attrs);
                self.indent = self.indent.saturating_add(1).min(8);
                self.children(n, depth)?;
                self.flush();
            }
            "td" | "th" => {
                drop(attrs);
                if !self.cur.is_empty() {
                    self.push_text(" | ");
                }
                self.children(n, depth)?;
            }
            t if BLOCKS.contains(&t) => {
                drop(attrs);
                self.children(n, depth)?;
                if t == "tr" && self.in_contents {
                    self.link_page_number();
                }
                self.flush();
            }
            _ => {
                drop(attrs);
                self.children(n, depth)?;
            }
        }
        self.style = saved.0;
        self.indent = saved.1;
        self.quote = saved.2;
        self.in_contents = saved.3;
        Ok(())
    }

    fn link_to(&mut self, href: &str) -> Option<usize> {
        let targets = self.targets.as_mut()?;
        if href.starts_with("//") {
            return None;
        }
        let target = if let Some(id) = href.strip_prefix('#') {
            (self.path.to_owned(), Some(percent(id)))
        } else {
            contents::target(&self.dir, href)?
        };
        targets.push(target);
        Some(targets.len() - 1)
    }

    // In printed tables of contents the only link in a row is often its page
    // number. Make the title in the same row lead to the same place.
    fn link_page_number(&mut self) {
        let Some(last) = self.cur.iter().rfind(|r| !r.text.trim().is_empty()) else {
            return;
        };
        let Some(link) = last.link else { return };
        if last.text.trim().chars().all(|c| c.is_ascii_digit())
            && self.cur.iter().all(|r| r.link.is_none_or(|i| i == link))
        {
            for run in &mut self.cur {
                run.link = Some(link);
            }
        }
    }
}
