//! EPUB, KEPUB and Kindle (via the sandboxed decoder) validation.
use super::{
    Report, Result,
    markup::{self, Page},
    text::{check_text, decode, valid_image},
};
use crate::catalog::{Error, decoder::Decoder};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
};
use zip::ZipArchive;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Epub,
    Kepub,
    /// An EPUB produced by the Kindle decoder: package plumbing is not ours.
    Kindle,
}

pub(super) struct Pack<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    names: HashMap<String, usize>,
}
impl<'a> Pack<'a> {
    pub(super) fn open(data: &'a [u8]) -> Option<Self> {
        Self::bounded(data, 256 << 20, 10_000)
    }
    pub(super) fn bounded(data: &'a [u8], unpacked: u64, entries: usize) -> Option<Self> {
        let mut zip = ZipArchive::new(Cursor::new(data)).ok()?;
        if zip.len() > entries {
            return None;
        }
        let mut names = HashMap::new();
        let mut total = 0u64;
        for i in 0..zip.len() {
            let entry = zip.by_index_raw(i).ok()?;
            total = total.saturating_add(entry.size());
            if total > unpacked {
                return None;
            }
            if !entry.is_dir() {
                names.insert(entry.name().ok()?.into_owned(), i);
            }
        }
        Some(Self { zip, names })
    }
    pub(super) fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.names.keys().cloned().collect();
        v.sort();
        v
    }
    pub(super) fn has(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }
    /// `None` when missing, damaged or over 64 MiB.
    pub(super) fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        let i = *self.names.get(name)?;
        let entry = self.zip.by_index(i).ok()?;
        if entry.size() > 64 << 20 {
            return None;
        }
        let mut out = Vec::new();
        entry.take((64 << 20) + 1).read_to_end(&mut out).ok()?;
        (out.len() <= 64 << 20).then_some(out)
    }
}

pub(super) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |k: usize| b.get(i + k).and_then(|c| (*c as char).to_digit(16));
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (hex(1), hex(2))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(super) fn external(href: &str) -> bool {
    let h = href.trim();
    match h.find([':', '/', '?', '#']) {
        Some(i) => h.as_bytes()[i] == b':',
        None => false,
    }
}

/// Resolve `href` against the directory of `base` (a package path). Returns
/// the path and the fragment; `None` for external or root-escaping links.
pub(super) fn resolve(base: &str, href: &str) -> Option<(String, String)> {
    let href = href.trim();
    if external(href) || href.starts_with('/') {
        return None;
    }
    let (path, fragment) = href.split_once('#').unwrap_or((href, ""));
    let path = path.split('?').next().unwrap_or_default();
    let mut parts: Vec<&str> = match base.rfind('/') {
        Some(i) => base[..i].split('/').collect(),
        None => Vec::new(),
    };
    let path = percent_decode(path);
    if path.is_empty() {
        return Some((base.to_owned(), percent_decode(fragment)));
    }
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    let joined = parts.join("/");
    Some((joined, percent_decode(fragment)))
}

fn check_link(
    pack: &Pack,
    r: &mut Report,
    from: &str,
    label: &str,
    href: &str,
    pages: &HashMap<&str, &Page>,
) {
    let h = href.trim();
    if h.is_empty() || external(h) {
        return;
    }
    match resolve(from, h) {
        None => r.warn(format!("{label} has a link that leaves the book: {h}")),
        Some((target, fragment)) => {
            if !pack.has(&target) {
                r.warn(format!("{label} links to the missing file {target}."));
            } else if !fragment.is_empty()
                && let Some(page) = pages.get(target.as_str())
                && !page.ids.contains(&fragment)
            {
                r.warn(format!(
                    "{label} links to the missing anchor {target}#{fragment}."
                ));
            }
        }
    }
}

struct Item {
    href: String,
    media: String,
    properties: String,
}

fn local<'a>(
    n: roxmltree::Node<'a, 'a>,
    name: &str,
) -> impl Iterator<Item = roxmltree::Node<'a, 'a>> {
    let name = name.to_owned();
    n.descendants()
        .filter(move |d| d.is_element() && d.tag_name().name() == name)
}

pub(super) fn inspect(data: &[u8], kind: Kind) -> Result<Report> {
    let mut pack = Pack::open(data).ok_or(Error::Reader)?;
    inspect_pack(&mut pack, kind).ok_or(Error::Reader)
}

fn inspect_pack(pack: &mut Pack, kind: Kind) -> Option<Report> {
    let mut r = Report::default();
    let structural = kind != Kind::Kindle;
    if structural {
        match pack.read("mimetype") {
            None => r.warn("The mimetype file is missing."),
            Some(m) if m.trim_ascii() != b"application/epub+zip" => {
                r.warn("The mimetype file does not say application/epub+zip.")
            }
            _ => {}
        }
    }
    let mut opf_path = None;
    if let Some(container) = pack.read("META-INF/container.xml") {
        let text = decode(&container, "container.xml", &mut r);
        match roxmltree::Document::parse(&text) {
            Ok(doc) => {
                opf_path = local(doc.root(), "rootfile")
                    .find_map(|n| n.attribute("full-path").map(str::to_owned))
            }
            Err(_) => r.warn("META-INF/container.xml is not well-formed XML."),
        }
    } else if structural {
        r.warn("META-INF/container.xml is missing.");
    }
    if opf_path.as_ref().is_none_or(|p| !pack.has(p)) {
        if let Some(p) = &opf_path {
            r.warn(format!(
                "The package file {p} named in container.xml is missing."
            ));
        }
        opf_path = pack.names().into_iter().find(|n| n.ends_with(".opf"));
    }
    let opf_path = opf_path?;
    let opf_bytes = pack.read(&opf_path)?;
    let opf_text = decode(&opf_bytes, "The package file", &mut r);
    let opf = match roxmltree::Document::parse(&opf_text) {
        Ok(d) => d,
        Err(e) => {
            r.warn(format!("The package file is not well-formed XML ({e})."));
            return Some(r);
        }
    };
    let package = opf.root_element();
    let version = package.attribute("version").unwrap_or_default().to_owned();
    let first = |name: &str| {
        local(opf.root(), name)
            .filter_map(|n| n.text())
            .map(|t| t.trim().to_owned())
            .find(|t| !t.is_empty())
    };
    r.title = first("title").unwrap_or_default();
    if r.title.is_empty() {
        r.warn("The title metadata is missing or empty.");
    }
    if first("creator").is_none() {
        r.warn("The author metadata is missing.");
    }
    if first("language").is_none() {
        r.warn("The language metadata is missing.");
    }
    if first("identifier").is_none() {
        r.warn("The unique identifier metadata is missing.");
    }
    check_text(&mut r, "The metadata", &opf_text);

    let mut items: HashMap<String, Item> = HashMap::new();
    for n in local(opf.root(), "item") {
        let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) else {
            r.warn("A manifest item has no id or href.");
            continue;
        };
        let item = Item {
            href: resolve(&opf_path, href).map(|p| p.0).unwrap_or_default(),
            media: n.attribute("media-type").unwrap_or_default().to_lowercase(),
            properties: n.attribute("properties").unwrap_or_default().to_owned(),
        };
        if items.insert(id.to_owned(), item).is_some() {
            r.warn(format!("The manifest id \"{id}\" is used more than once."));
        }
    }
    let mut ids: Vec<&String> = items.keys().collect();
    ids.sort();
    for id in &ids {
        let item = &items[*id];
        if item.href.is_empty() {
            if structural {
                r.warn(format!(
                    "The manifest item \"{id}\" points outside the book."
                ));
            }
        } else if !pack.has(&item.href) {
            r.warn(format!(
                "The manifest item {} is missing from the file.",
                item.href
            ));
        }
    }
    let spine: Vec<String> = local(opf.root(), "itemref")
        .filter_map(|n| n.attribute("idref").map(str::to_owned))
        .collect();
    if spine.is_empty() {
        r.warn("The reading order (spine) is empty.");
    }
    let nav_id = ids
        .iter()
        .find(|id| {
            items[id.as_str()]
                .properties
                .split_whitespace()
                .any(|p| p == "nav")
        })
        .map(|s| (*s).clone());
    let ncx_id = local(opf.root(), "spine")
        .find_map(|n| n.attribute("toc").map(str::to_owned))
        .filter(|id| items.contains_key(id))
        .or_else(|| {
            ids.iter()
                .find(|id| items[id.as_str()].media == "application/x-dtbncx+xml")
                .map(|s| (*s).clone())
        });
    if structural {
        if version.starts_with('3') && nav_id.is_none() {
            r.warn("The EPUB 3 navigation document (nav) is missing.");
        } else if nav_id.is_none() && ncx_id.is_none() {
            r.warn("The book has no table of contents (neither nav nor NCX).");
        }
        let cover = local(opf.root(), "meta").any(|n| n.attribute("name") == Some("cover"))
            || ids.iter().any(|id| {
                items[*id]
                    .properties
                    .split_whitespace()
                    .any(|p| p == "cover-image")
            });
        if !cover {
            r.warn("No cover image is declared.");
        }
    }

    // Content documents.
    let mut pages: Vec<(String, Page)> = Vec::new();
    let mut chapter_paths = Vec::new();
    let nav_path = nav_id.as_ref().map(|id| items[id].href.clone());
    for idref in &spine {
        let Some(item) = items.get(idref) else {
            r.warn(format!(
                "The reading order refers to the unknown item \"{idref}\"."
            ));
            continue;
        };
        if item.href.is_empty() || Some(&item.href) == nav_path.as_ref() {
            continue;
        }
        if !(item.media.contains("html") || item.media == "image/svg+xml") {
            r.warn(format!(
                "The reading order contains {} ({}), which is not a content document.",
                item.href, item.media
            ));
            continue;
        }
        chapter_paths.push(item.href.clone());
    }
    r.chapters = chapter_paths.len();
    let mut kobo = 0;
    for (n, path) in chapter_paths.iter().enumerate() {
        let Some(bytes) = pack.read(path) else {
            continue;
        };
        let label = format!("Chapter {} ({path})", n + 1);
        let text = decode(&bytes, &label, &mut r);
        if roxmltree::Document::parse_with_options(
            &text,
            roxmltree::ParsingOptions {
                allow_dtd: true,
                ..Default::default()
            },
        )
        .is_err()
        {
            r.warn(format!("{label} is not well-formed XHTML."));
        }
        check_text(&mut r, &label, &text);
        let page = markup::parse(&text);
        kobo += page.spans;
        if page.text.trim().is_empty() && page.media == 0 {
            r.warn(format!("{label} is empty."));
        }
        pages.push((path.clone(), page));
    }
    if kind == Kind::Kepub && kobo == 0 && !pages.is_empty() {
        r.warn("The KEPUB has no koboSpan markers, so Kobo readers cannot track position or highlights.");
    }
    let by_path: HashMap<&str, &Page> = pages.iter().map(|(p, v)| (p.as_str(), v)).collect();
    let mut referenced = HashSet::new();
    for (n, (path, page)) in pages.iter().enumerate() {
        let label = format!("Chapter {} ({path})", n + 1);
        for href in &page.links {
            check_link(pack, &mut r, path, &label, href, &by_path);
        }
        for src in &page.images {
            if src.is_empty() {
                r.warn(format!("{label} has an image without a source."));
            } else if src.to_ascii_lowercase().starts_with("data:") {
                if markup::data_uri(src).is_none() {
                    r.warn(format!("{label} has a corrupt embedded image."));
                }
            } else if external(src) {
                r.warn(format!(
                    "{label} loads a remote image ({src}); it is missing offline."
                ));
            } else if let Some((target, _)) = resolve(path, src) {
                if !pack.has(&target) {
                    r.warn(format!("{label} refers to the missing image {target}."));
                } else {
                    referenced.insert(target.clone());
                    if !items.values().any(|i| i.href == target) {
                        r.warn(format!(
                            "{label} uses {target}, which is not in the manifest."
                        ));
                    }
                }
            }
        }
        for href in &page.styles {
            if !external(href)
                && let Some((target, _)) = resolve(path, href)
                && !pack.has(&target)
            {
                r.warn(format!(
                    "{label} refers to the missing stylesheet {target}."
                ));
            }
        }
        if page.scripts > 0 && structural {
            r.warn(format!(
                "{label} contains scripts, which many readers ignore."
            ));
        }
    }
    // Navigation.
    if structural {
        let mut entries = 0;
        if let Some(path) = nav_path.as_ref().filter(|p| pack.has(p))
            && let Some(bytes) = pack.read(path)
        {
            let text = decode(&bytes, "The navigation document", &mut r);
            let nav = markup::parse(&text);
            entries = nav.links.len();
            for href in &nav.links {
                check_link(
                    pack,
                    &mut r,
                    path,
                    "The navigation document",
                    href,
                    &by_path,
                );
            }
        } else if let Some(path) = ncx_id.as_ref().map(|id| items[id].href.clone())
            && let Some(bytes) = pack.read(&path)
        {
            let text = decode(&bytes, "The NCX", &mut r);
            match roxmltree::Document::parse(&text) {
                Ok(doc) => {
                    for n in local(doc.root(), "content") {
                        if let Some(src) = n.attribute("src") {
                            entries += 1;
                            check_link(pack, &mut r, &path, "The NCX", src, &by_path);
                        }
                    }
                }
                Err(_) => r.warn("The NCX table of contents is not well-formed XML."),
            }
        }
        // A single spine item can contain several chapters linked by anchors.
        if entries > 0 {
            r.chapters = entries;
        }
        if entries == 0 && (nav_path.is_some() || ncx_id.is_some()) {
            r.warn("The table of contents has no entries.");
        }
    }
    // Images in the manifest.
    let mut budget = 128u64 << 20;
    let mut images: Vec<&Item> = items
        .values()
        .filter(|i| i.media.starts_with("image/"))
        .collect();
    images.sort_by(|a, b| a.href.cmp(&b.href));
    r.images = images.len();
    for item in images {
        if !pack.has(&item.href) || budget == 0 {
            continue;
        }
        match pack.read(&item.href) {
            Some(bytes) => {
                budget = budget.saturating_sub(bytes.len() as u64);
                if !valid_image(&bytes) {
                    r.warn(format!("The image {} is empty or corrupt.", item.href));
                }
            }
            None => r.warn(format!("The image {} could not be read.", item.href)),
        }
    }
    for (_, page) in &pages {
        r.add_text(&page.text);
    }
    if r.words == 0 && r.images == 0 && !pages.is_empty() {
        r.warn("The book has no readable text.");
    }
    Some(r)
}

/// MOBI, AZW and AZW3 are converted back to EPUB by the sandboxed decoder
/// and then checked like any EPUB.
pub(super) fn kindle(data: &[u8]) -> Result<Report> {
    let magic = data.get(60..68).unwrap_or_default();
    if magic != b"BOOKMOBI" && magic != b"TEXtREAd" {
        return Err(Error::Mobipocket);
    }
    let first = data
        .get(78..82)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_be_bytes)
        .unwrap_or(0) as usize;
    let encryption = data
        .get(first.saturating_add(12)..first.saturating_add(14))
        .map(|b| u16::from_be_bytes([b[0], b[1]]))
        .unwrap_or(0);
    if encryption != 0 {
        return Err(Error::Mobipocket);
    }
    let epub = Decoder::Kindle.decode(data, "epub", &[], 64 << 20)?;
    let mut pack = Pack::open(&epub).ok_or(Error::Mobipocket)?;
    inspect_pack(&mut pack, Kind::Kindle).ok_or(Error::Mobipocket)
}
