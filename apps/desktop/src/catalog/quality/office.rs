//! DOCX, FictionBook and RTF validation.
use super::{
    Report, Result,
    epub::{Pack, resolve},
    markup::data_uri,
    text::{check_text, decode, decode_as, valid_image},
};
use crate::catalog::Error;
use roxmltree::{Document, Node};
use std::collections::{HashMap, HashSet};

fn named<'a>(n: Node<'a, 'a>, name: &'a str) -> impl Iterator<Item = Node<'a, 'a>> {
    n.descendants()
        .filter(move |d| d.is_element() && d.tag_name().name() == name)
}
fn attr<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}
fn text_of(n: Node) -> String {
    n.descendants()
        .filter(|d| d.is_text())
        .filter_map(|d| d.text())
        .collect()
}

pub(super) fn docx(data: &[u8]) -> Result<Report> {
    let mut pack = Pack::open(data).ok_or(Error::Document)?;
    if !pack.has("[Content_Types].xml") || !pack.has("word/document.xml") {
        return Err(Error::Document);
    }
    let mut r = Report::default();
    let body = pack.read("word/document.xml").ok_or(Error::Document)?;
    let body = decode(&body, "The document body", &mut r);
    let doc = match Document::parse(&body) {
        Ok(d) => d,
        Err(e) => {
            r.warn(format!("word/document.xml is not well-formed XML ({e})."));
            return Ok(r);
        }
    };
    // Relationships: id -> (target, is external)
    let mut rels: HashMap<String, (String, bool)> = HashMap::new();
    match pack.read("word/_rels/document.xml.rels") {
        Some(bytes) => {
            let text = decode(&bytes, "The relationships part", &mut r);
            if let Ok(rd) = Document::parse(&text) {
                for n in named(rd.root(), "Relationship") {
                    if let (Some(id), Some(target)) = (n.attribute("Id"), n.attribute("Target")) {
                        let ext = n.attribute("TargetMode") == Some("External");
                        rels.insert(id.to_owned(), (target.to_owned(), ext));
                    }
                }
            } else {
                r.warn("The relationships part is not well-formed XML.");
            }
        }
        None => r.warn("The document has no relationships part."),
    }
    let bookmarks: HashSet<&str> = named(doc.root(), "bookmarkStart")
        .filter_map(|n| attr(n, "name"))
        .collect();
    let (mut h1, mut any_heading) = (0, 0);
    let mut media = HashSet::new();
    let mut text_all = String::new();
    for p in named(doc.root(), "p") {
        if p.ancestors()
            .any(|a| matches!(a.tag_name().name(), "del" | "moveFrom"))
        {
            continue;
        }
        let style = named(p, "pStyle")
            .find_map(|s| attr(s, "val"))
            .unwrap_or_default()
            .to_lowercase();
        let mut line = String::new();
        for n in p.descendants().filter(|d| d.is_element()) {
            if n.ancestors()
                .any(|a| matches!(a.tag_name().name(), "del" | "moveFrom"))
            {
                continue;
            }
            match n.tag_name().name() {
                "t" => line.push_str(&text_of(n)),
                "tab" => line.push('\t'),
                "br" | "cr" => line.push('\n'),
                "noBreakHyphen" => line.push('-'),
                _ => {}
            }
        }
        if style.starts_with("heading") || style == "title" {
            any_heading += 1;
            if style == "heading1" || style == "title" {
                h1 += 1;
            }
        }
        if !line.trim().is_empty() {
            text_all.push_str(line.trim());
            text_all.push('\n');
        }
    }
    for n in doc.descendants().filter(|d| d.is_element()) {
        match n.tag_name().name() {
            "blip" | "imagedata" => {
                let id = attr(n, "embed")
                    .or_else(|| attr(n, "id"))
                    .or_else(|| attr(n, "link"));
                match id.and_then(|id| rels.get(id)) {
                    None => r.warn("An image refers to a missing relationship."),
                    Some((target, true)) => r.warn(format!(
                        "An image is linked externally ({target}) and will be missing."
                    )),
                    Some((target, false)) => match resolve("word/document.xml", target) {
                        Some((path, _)) if pack.has(&path) => {
                            if media.insert(path.clone()) {
                                match pack.read(&path) {
                                    Some(bytes) if valid_image(&bytes) => {}
                                    _ => r.warn(format!("The image {path} is empty or corrupt.")),
                                }
                            }
                        }
                        _ => r.warn(format!("The image {target} is missing from the file.")),
                    },
                }
            }
            "hyperlink" => {
                if let Some(anchor) = attr(n, "anchor")
                    && !bookmarks.contains(anchor)
                {
                    r.warn(format!(
                        "A link points to the missing bookmark \"{anchor}\"."
                    ));
                }
                if let Some(id) = attr(n, "id")
                    && !rels.contains_key(id)
                {
                    r.warn("A hyperlink refers to a missing relationship.");
                }
            }
            _ => {}
        }
    }
    r.images = media.len();
    r.chapters = if h1 > 0 { h1 } else { any_heading };
    check_text(&mut r, "The document text", &text_all);
    r.add_text(&text_all);
    match pack.read("docProps/core.xml") {
        Some(bytes) => {
            let text = decode(&bytes, "The document properties", &mut r);
            if let Ok(core) = Document::parse(&text) {
                r.title = named(core.root(), "title")
                    .map(text_of)
                    .next()
                    .unwrap_or_default();
            }
            if r.title.trim().is_empty() {
                r.warn("The title property is empty.");
            }
        }
        None => r.warn("The document has no properties part, so title metadata is missing."),
    }
    if r.words == 0 && r.images == 0 {
        r.warn("The document has no readable content.");
    }
    if r.chapters == 0 && (r.words > 0 || r.images > 0) {
        r.chapters = 1;
    }
    Ok(r)
}

pub(super) fn fb2(data: &[u8], zipped: bool) -> Result<Report> {
    let mut r = Report::default();
    let xml = if zipped {
        let mut pack = Pack::open(data).ok_or(Error::Literature)?;
        let books: Vec<String> = pack
            .names()
            .into_iter()
            .filter(|n| n.to_lowercase().ends_with(".fb2"))
            .collect();
        if books.len() != 1 {
            return Err(Error::Literature);
        }
        pack.read(&books[0]).ok_or(Error::Literature)?
    } else {
        data.to_vec()
    };
    let head = String::from_utf8_lossy(&xml[..xml.len().min(200)]).to_lowercase();
    let declared = head
        .split_once("encoding=")
        .and_then(|(_, v)| {
            v.trim_start_matches(['"', '\''])
                .split(['"', '\''])
                .next()
                .map(str::to_owned)
        })
        .and_then(|l| encoding_rs::Encoding::for_label(l.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    let text = decode_as(&xml, "The book", &mut r, declared);
    let doc = Document::parse_with_options(
        &text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(|_| Error::Literature)?;
    let root = doc.root_element();
    if root.tag_name().name() != "FictionBook" {
        return Err(Error::Literature);
    }
    check_text(&mut r, "The book", &text);
    let info = named(root, "title-info").next();
    let find = |n: &str| info.and_then(|i| named(i, n).next()).map(text_of);
    r.title = find("book-title").unwrap_or_default();
    if r.title.trim().is_empty() {
        r.warn("The book title is missing.");
    }
    let author = info
        .into_iter()
        .flat_map(|i| named(i, "author"))
        .any(|a| !text_of(a).trim().is_empty());
    if !author {
        r.warn("The author is missing.");
    }
    if find("lang").is_none_or(|l| l.trim().is_empty()) {
        r.warn("The language is missing.");
    }
    let mut binaries: HashMap<String, usize> = HashMap::new();
    for b in named(root, "binary") {
        let Some(id) = attr(b, "id") else {
            r.warn("A binary object has no id.");
            continue;
        };
        if attr(b, "content-type").is_none_or(|t| !t.starts_with("image/")) {
            r.warn(format!("The binary \"{id}\" has no image content type."));
        }
        match data_uri(&format!(";base64,{}", text_of(b))) {
            Some(bytes) if valid_image(&bytes) => {}
            _ => r.warn(format!(
                "The binary \"{id}\" is empty or not a valid image."
            )),
        }
        binaries.insert(id.to_owned(), 0);
    }
    r.images = binaries.len();
    let ids: HashSet<&str> = doc
        .descendants()
        .filter(|d| d.is_element())
        .filter_map(|n| attr(n, "id"))
        .collect();
    for n in doc.descendants().filter(|d| d.is_element()) {
        let Some(href) = attr(n, "href") else {
            continue;
        };
        match (n.tag_name().name(), href.strip_prefix('#')) {
            ("image", Some(id)) if !binaries.contains_key(id) => {
                r.warn(format!("The image #{id} has no binary data."));
            }
            ("image", None) => r.warn(format!("The image reference {href} is not internal.")),
            ("a", Some(id)) if !ids.contains(id) => {
                r.warn(format!("The link #{id} points to a missing target."));
            }
            _ => {}
        }
    }
    let bodies: Vec<Node> = root
        .children()
        .filter(|c| c.tag_name().name() == "body")
        .collect();
    let mut chapters = 0;
    let main = bodies
        .iter()
        .position(|b| attr(*b, "name") != Some("notes"));
    for (i, body) in bodies.iter().enumerate() {
        for section in named(*body, "section") {
            let nested = section.children().any(|c| c.tag_name().name() == "section");
            let has_text = named(section, "p")
                .chain(named(section, "v"))
                .filter(|p| !p.ancestors().any(|a| a.tag_name().name() == "title"))
                .any(|p| !text_of(p).trim().is_empty());
            let has_image = named(section, "image").next().is_some();
            if !nested && !has_text && !has_image {
                r.warn(format!(
                    "Section {} is empty.",
                    named(section, "title")
                        .next()
                        .map(|t| format!("\"{}\"", text_of(t).trim()))
                        .unwrap_or_else(|| "without a title".into())
                ));
            }
            if Some(i) == main && section.parent() == Some(*body) {
                chapters += 1;
            }
        }
        for p in body.descendants().filter(|d| {
            d.is_element()
                && matches!(
                    d.tag_name().name(),
                    "p" | "v" | "subtitle" | "text-author" | "td" | "th"
                )
        }) {
            r.add_text(&text_of(p));
        }
    }
    if bodies.is_empty() {
        r.warn("The book has no body.");
    }
    r.chapters = if chapters == 0 && r.words > 0 {
        1
    } else {
        chapters
    };
    if r.words == 0 {
        r.warn("The book has no readable text.");
    }
    Ok(r)
}

#[derive(Clone, Default)]
struct Group {
    skip: bool,
    title: bool,
    nocount: bool,
}

fn codepage(n: i32) -> &'static encoding_rs::Encoding {
    let label = match n {
        932 => "shift_jis".to_owned(),
        936 => "gbk".into(),
        949 => "euc-kr".into(),
        950 => "big5".into(),
        10000 => "macintosh".into(),
        65001 => "utf-8".into(),
        n => format!("windows-{n}"),
    };
    encoding_rs::Encoding::for_label(label.as_bytes()).unwrap_or(encoding_rs::WINDOWS_1252)
}

const SKIPPED: &[&str] = &[
    "fonttbl",
    "colortbl",
    "stylesheet",
    "pict",
    "header",
    "footer",
    "headerl",
    "headerr",
    "footerl",
    "footerr",
    "generator",
    "listtable",
    "listoverridetable",
    "rsidtbl",
    "themedata",
    "colorschememapping",
    "datastore",
    "latentstyles",
    "xmlnstbl",
    "fldinst",
    "author",
    "operator",
    "company",
    "creatim",
    "revtim",
    "printim",
    "buptim",
    "subject",
    "keywords",
    "doccomm",
    "comment",
    "manager",
    "category",
    "hlinkbase",
    "nonshppict",
    "bkmkstart",
    "bkmkend",
    "fchars",
    "lchars",
    "info_",
];

pub(super) fn rtf(data: &[u8]) -> Result<Report> {
    if !data.starts_with(b"{\\rtf") {
        return Err(Error::Document);
    }
    let mut r = Report::default();
    let mut stack: Vec<Group> = Vec::new();
    let mut cur = Group::default();
    let (mut body, mut title) = (String::new(), String::new());
    let mut pending: Vec<u8> = Vec::new();
    let mut units: Vec<u16> = Vec::new();
    let (mut enc, mut uc, mut skip_next) = (encoding_rs::WINDOWS_1252, 1usize, 0usize);
    let (mut images, mut headings, mut heading_seen, mut bad_hex, mut stray) = (0, 0, false, 0, 0);
    let mut i = 0;
    let mut first = false;
    let flush = |pending: &mut Vec<u8>,
                 units: &mut Vec<u16>,
                 enc: &'static encoding_rs::Encoding,
                 out: &mut String| {
        if !pending.is_empty() {
            out.push_str(&enc.decode_without_bom_handling(pending).0);
            pending.clear();
        }
        if !units.is_empty() {
            out.push_str(&String::from_utf16_lossy(units));
            units.clear();
        }
    };
    macro_rules! out {
        () => {
            if cur.title { &mut title } else { &mut body }
        };
    }
    while i < data.len() {
        let b = data[i];
        match b {
            b'{' => {
                flush(&mut pending, &mut units, enc, out!());
                if stack.len() >= 200 {
                    r.warn("The RTF nesting is too deep to inspect.");
                    break;
                }
                stack.push(cur.clone());
                first = true;
                i += 1;
            }
            b'}' => {
                flush(&mut pending, &mut units, enc, out!());
                match stack.pop() {
                    Some(g) => cur = g,
                    None => stray += 1,
                }
                first = false;
                i += 1;
            }
            b'\n' | b'\r' => i += 1,
            b'\\' => {
                i += 1;
                let Some(&c) = data.get(i) else { break };
                if c.is_ascii_alphabetic() {
                    let start = i;
                    while data.get(i).is_some_and(|c| c.is_ascii_alphabetic()) {
                        i += 1;
                    }
                    let word = std::str::from_utf8(&data[start..i]).unwrap_or_default();
                    let neg = data.get(i) == Some(&b'-');
                    if neg {
                        i += 1;
                    }
                    let ds = i;
                    while data.get(i).is_some_and(|c| c.is_ascii_digit()) {
                        i += 1;
                    }
                    let param = std::str::from_utf8(&data[ds..i])
                        .ok()
                        .and_then(|s| s.parse::<i32>().ok())
                        .map(|v| if neg { -v } else { v });
                    if data.get(i) == Some(&b' ') {
                        i += 1;
                    }
                    let was_first = std::mem::take(&mut first);
                    if word == "pict" && !cur.nocount {
                        images += 1;
                    }
                    if SKIPPED.contains(&word) && was_first {
                        flush(&mut pending, &mut units, enc, out!());
                        cur.skip = true;
                        if word == "nonshppict" {
                            cur.nocount = true;
                        }
                        continue;
                    }
                    if word == "title" && was_first {
                        cur.title = true;
                        continue;
                    }
                    if cur.skip {
                        if word == "bin" {
                            i = i.saturating_add(param.unwrap_or(0).max(0) as usize);
                        }
                        continue;
                    }
                    match (word, param) {
                        ("ansicpg", Some(n)) => enc = codepage(n),
                        ("uc", Some(n)) => uc = n.max(0) as usize,
                        ("u", Some(n)) => {
                            let u = if n < 0 { (n + 65536) as u16 } else { n as u16 };
                            pending_flush(&mut pending, enc, out!());
                            units.push(u);
                            skip_next = uc;
                        }
                        ("bin", Some(n)) => i = i.saturating_add(n.max(0) as usize),
                        ("s", Some(1)) | ("outlinelevel", Some(0)) if !heading_seen => {
                            heading_seen = true;
                            headings += 1;
                        }
                        ("par" | "line" | "sect" | "page" | "row", _) => {
                            flush(&mut pending, &mut units, enc, out!());
                            out!().push('\n');
                            heading_seen = false;
                        }
                        ("pard", _) => heading_seen = false,
                        ("tab", _) | ("cell", _) => {
                            flush(&mut pending, &mut units, enc, out!());
                            out!().push(if word == "tab" { '\t' } else { ' ' });
                        }
                        _ => {
                            let sym = match word {
                                "emdash" => Some('—'),
                                "endash" => Some('–'),
                                "lquote" => Some('‘'),
                                "rquote" => Some('’'),
                                "ldblquote" => Some('“'),
                                "rdblquote" => Some('”'),
                                "bullet" => Some('•'),
                                _ => None,
                            };
                            if let Some(c) = sym {
                                flush(&mut pending, &mut units, enc, out!());
                                out!().push(c);
                            }
                        }
                    }
                } else {
                    i += 1;
                    let was_first = std::mem::take(&mut first);
                    if c == b'*' && was_first {
                        cur.skip = true;
                        continue;
                    }
                    if cur.skip {
                        continue;
                    }
                    match c {
                        b'\'' => {
                            let hex = data.get(i..i + 2).and_then(|h| {
                                std::str::from_utf8(h)
                                    .ok()
                                    .and_then(|s| u8::from_str_radix(s, 16).ok())
                            });
                            i += 2;
                            match hex {
                                Some(v) if skip_next > 0 => {
                                    let _ = v;
                                    skip_next -= 1;
                                }
                                Some(v) => {
                                    flush_units(&mut units, out!());
                                    pending.push(v)
                                }
                                None => bad_hex += 1,
                            }
                        }
                        b'{' | b'}' | b'\\' => {
                            if skip_next > 0 {
                                skip_next -= 1;
                            } else {
                                flush(&mut pending, &mut units, enc, out!());
                                out!().push(c as char);
                            }
                        }
                        b'~' => {
                            flush(&mut pending, &mut units, enc, out!());
                            out!().push('\u{A0}');
                        }
                        b'_' => out!().push('\u{2011}'),
                        _ => {}
                    }
                }
            }
            _ => {
                i += 1;
                first = false;
                if cur.skip {
                    continue;
                }
                if skip_next > 0 {
                    skip_next -= 1;
                    continue;
                }
                flush_units(&mut units, out!());
                pending.push(b);
            }
        }
    }
    flush(&mut pending, &mut units, enc, out!());
    if !stack.is_empty() {
        r.warn("The RTF is truncated: some groups are never closed.");
    }
    if stray > 0 {
        r.warn("The RTF has unbalanced closing braces.");
    }
    if bad_hex > 0 {
        r.warn(format!(
            "The RTF has {bad_hex} damaged character escape(s)."
        ));
    }
    check_text(&mut r, "The RTF text", &body);
    r.title = title;
    if r.title.trim().is_empty() {
        r.warn("The title metadata is missing.");
    }
    r.images = images;
    r.chapters = headings;
    r.add_text(&body);
    if r.words == 0 && images == 0 {
        r.warn("The RTF has no readable content.");
    }
    if r.chapters == 0 && (r.words > 0 || images > 0) {
        r.chapters = 1;
    }
    Ok(r)
}

fn pending_flush(pending: &mut Vec<u8>, enc: &'static encoding_rs::Encoding, out: &mut String) {
    if !pending.is_empty() {
        out.push_str(&enc.decode_without_bom_handling(pending).0);
        pending.clear();
    }
}
fn flush_units(units: &mut Vec<u16>, out: &mut String) {
    if !units.is_empty() {
        out.push_str(&String::from_utf16_lossy(units));
        units.clear();
    }
}
