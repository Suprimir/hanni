//! EPUB to EPUB. Unchanged entries are copied compressed; changed XHTML is
//! produced by splicing the original source, so links, images, styles, notes
//! and ids survive. Nothing is fetched and nothing leaves the archive.
use super::{
    Error, HEADING_LIMIT, OUTPUT_LIMIT, Result,
    archive::Archive,
    chapters::{Edit, Op, Target},
    check, clean, escape,
    opf::{self, Splice},
    options::Options,
    outline::{self, Flat},
    package::now,
    paths, xhtml,
};
use roxmltree::Document;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Write},
    sync::atomic::AtomicBool,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const DC: &str = "http://purl.org/dc/elements/1.1/";
const DOC_LIMIT: usize = 32 << 20;
const TOTAL_LIMIT: usize = 128 << 20;

pub(super) struct Outcome {
    pub bytes: Vec<u8>,
    pub report: Value,
}

struct Doc {
    path: String,
    src: String,
    changed: bool,
}
struct Block {
    doc: usize,
    ordinal: usize,
    start: usize,
    text: String,
    class: String,
}
struct Cand {
    doc: usize,
    insert: usize,
    id: Option<String>,
    label: String,
    level: u8,
    source: &'static str,
    listed: bool,
}

fn is_html(item: &opf::Item) -> bool {
    item.media == "application/xhtml+xml" || item.path.ends_with(".xhtml")
}
/// A document declaring another encoding cannot take UTF-8 splices.
fn foreign_declaration(src: &str) -> bool {
    src.starts_with("<?xml")
        && src.split("?>").next().is_some_and(|d| {
            d.split("encoding")
                .nth(1)
                .and_then(|r| r.split(['"', '\'']).nth(1))
                .is_some_and(|e| !e.eq_ignore_ascii_case("utf-8"))
        })
        && !src.is_ascii()
}
fn references(path: &str, src: &str, refs: &mut HashSet<(String, String)>) {
    let Ok(doc) = xhtml::parse(src) else { return };
    for n in doc.descendants().filter(|n| n.is_element()) {
        for a in n
            .attributes()
            .filter(|a| matches!(a.name(), "href" | "src"))
        {
            if let Some((p, f)) = a.value().split_once('#') {
                let target = if p.is_empty() {
                    Some(path.to_owned())
                } else {
                    paths::resolve(paths::dir(path), p)
                };
                if let Some(t) = target {
                    refs.insert((t, f.to_owned()));
                }
            }
        }
    }
}

pub(super) fn run(data: &[u8], o: &Options, cancel: &AtomicBool, write: bool) -> Result<Outcome> {
    let mut ar = Archive::open(data)?;
    check(cancel)?;
    let container = ar.text("META-INF/container.xml", 1 << 20)?;
    let opf_path = Document::parse(&container)
        .map_err(|_| Error::Reader)?
        .descendants()
        .find(|n| n.is_element() && xhtml::name(*n) == "rootfile")
        .and_then(|n| n.attribute("full-path").map(str::to_owned))
        .filter(|p| ar.has(p))
        .ok_or(Error::Reader)?;
    let opf_src = ar.text(&opf_path, 8 << 20)?;
    let (opf_doc, pkg) = opf::parse(&opf_src, &opf_path)?;
    let nav_path = pkg
        .items
        .iter()
        .find(|i| i.properties.split_whitespace().any(|p| p == "nav") && ar.has(&i.path))
        .map(|i| i.path.clone());
    let ncx_path = pkg
        .items
        .iter()
        .find(|i| {
            (i.media == "application/x-dtbncx+xml" || Some(&i.id) == pkg.toc_id.as_ref())
                && ar.has(&i.path)
        })
        .map(|i| i.path.clone());

    let toc = o.rebuild_toc();
    let removing = o.remove_headers || o.remove_numbers;
    let mut docs: Vec<Doc> = Vec::new();
    let mut skipped = Vec::new();
    let mut total = 0usize;
    if o.text_edits() || removing || toc {
        for &s in &pkg.spine {
            let item = &pkg.items[s];
            if !is_html(item)
                || Some(&item.path) == nav_path.as_ref()
                || !ar.has(&item.path)
                || docs.iter().any(|d| d.path == item.path)
            {
                continue;
            }
            check(cancel)?;
            let bytes = ar.read(&item.path, DOC_LIMIT)?;
            total += bytes.len();
            if total > TOTAL_LIMIT {
                return Err(Error::KindleLimit);
            }
            match String::from_utf8(bytes) {
                Ok(src)
                    if !src.starts_with('\u{feff}')
                        && !foreign_declaration(&src)
                        && xhtml::parse(&src).is_ok() =>
                {
                    docs.push(Doc {
                        path: item.path.clone(),
                        src,
                        changed: false,
                    })
                }
                _ => skipped.push(item.path.clone()),
            }
        }
    }

    // Pass 1: running heads and page numbers across the whole book.
    let mut doomed: HashSet<(usize, usize)> = HashSet::new();
    let (mut headers, mut numbers) = (0, 0);
    if removing {
        let mut refs = HashSet::new();
        for d in &docs {
            references(&d.path, &d.src, &mut refs);
        }
        for p in nav_path.iter().chain(&ncx_path) {
            if let Ok(src) = ar.text(p, 8 << 20) {
                references(p, &src, &mut refs);
            }
        }
        let mut blocks = Vec::new();
        let mut ordinal = 0;
        for (di, d) in docs.iter().enumerate() {
            let x = xhtml::parse(&d.src)?;
            for n in x
                .descendants()
                .filter(|n| n.is_element() && matches!(xhtml::name(*n), "p" | "div"))
            {
                ordinal += 1;
                let Some(text) = xhtml::lone_text(n) else {
                    continue;
                };
                let text = text.trim();
                let referenced = n
                    .attribute("id")
                    .is_some_and(|id| refs.contains(&(d.path.clone(), id.to_owned())));
                if text.chars().count() <= 70
                    && !referenced
                    && !xhtml::protected(n)
                    && !n
                        .ancestors()
                        .any(|a| a.is_element() && xhtml::heading_level(xhtml::name(a)).is_some())
                    && n.attributes().all(|a| {
                        !(a.name() == "type" && a.namespace() == Some(xhtml::OPS))
                            && a.name() != "role"
                    })
                {
                    blocks.push(Block {
                        doc: di,
                        ordinal,
                        start: n.range().start,
                        text: text.to_owned(),
                        class: format!("{}.{}", xhtml::name(n), n.attribute("class").unwrap_or("")),
                    });
                }
            }
        }
        if o.remove_numbers {
            let bare: Vec<(usize, u64)> = blocks
                .iter()
                .enumerate()
                .filter(|(_, b)| b.text.len() <= 5 && b.text.bytes().all(|c| c.is_ascii_digit()))
                .map(|(i, b)| (i, b.text.parse().unwrap_or(0)))
                .collect();
            let mut gone: Vec<usize> = blocks
                .iter()
                .enumerate()
                .filter(|(_, b)| clean::labelled(&b.text))
                .map(|(i, _)| i)
                .collect();
            if clean::sequence(&bare.iter().map(|(_, v)| *v).collect::<Vec<_>>()) {
                gone.extend(bare.iter().map(|(i, _)| *i));
            }
            numbers = gone.len();
            doomed.extend(gone.iter().map(|i| (blocks[*i].doc, blocks[*i].start)));
        }
        if o.remove_headers {
            let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
            for (i, b) in blocks.iter().enumerate() {
                if b.text.chars().filter(|c| c.is_alphabetic()).count() >= 3
                    && !doomed.contains(&(b.doc, b.start))
                {
                    groups.entry(clean::mask(&b.text)).or_default().push(i);
                }
            }
            for (key, at) in groups {
                let first = &blocks[at[0]].text;
                let documents: HashSet<usize> = at.iter().map(|i| blocks[*i].doc).collect();
                let spots: Vec<usize> = at.iter().map(|i| blocks[*i].ordinal).collect();
                if at.len() >= 4
                    && key.split_whitespace().count() >= 2
                    && !key.ends_with(|c: char| clean::is_terminal(c))
                    && outline::classify(first, false).is_none()
                    && at.iter().all(|i| blocks[*i].class == blocks[at[0]].class)
                    && (documents.len() >= 4 || clean::regular(&spots, 3))
                {
                    headers += at.len();
                    doomed.extend(at.iter().map(|i| (blocks[*i].doc, blocks[*i].start)));
                }
            }
        }
    }

    // Pass 2: text clean-up and removals, as splices.
    let lang = o.language.clone().or_else(|| {
        opf_doc
            .root_element()
            .descendants()
            .find(|n| n.tag_name().name() == "language")
            .and_then(|n| n.text())
            .map(|s| s.trim().to_owned())
    });
    let lang = lang.unwrap_or_default();
    let (mut replaced, mut dehyphenated) = (0usize, 0usize);
    if o.text_edits() || !doomed.is_empty() {
        for (di, d) in docs.iter_mut().enumerate() {
            check(cancel)?;
            let edits = {
                let x = xhtml::parse(&d.src)?;
                let mut edits = Vec::new();
                let (mut skip, mut prev) = (0, ' ');
                for n in x.descendants() {
                    let r = n.range();
                    if r.start < skip && r.start != 0 {
                        continue;
                    }
                    if n.is_element() {
                        if doomed.contains(&(di, r.start)) {
                            skip = r.end;
                            edits.push(Splice {
                                start: r.start,
                                end: r.end,
                                text: String::new(),
                            });
                        } else if xhtml::block(xhtml::name(n)) {
                            prev = ' ';
                        }
                    } else if n.is_text()
                        && o.text_edits()
                        && xhtml::in_body(n)
                        && !n
                            .ancestors()
                            .any(|a| a.is_element() && xhtml::verbatim(xhtml::name(a)))
                    {
                        let text = n.text().unwrap_or_default();
                        if text.trim().is_empty() || d.src[r.clone()].contains("<![CDATA[") {
                            continue;
                        }
                        let mut s = clean::normalize(text, o.normalize);
                        if o.dehyphenate {
                            let (t, k) = clean::dehyphenate_inline(&s);
                            (s, dehyphenated) = (t, dehyphenated + k);
                        }
                        s = clean::replace(s, &o.rules, 16 << 20, &mut replaced)?;
                        s = clean::quotes(&s, o.quotes, &lang, prev);
                        prev = s.chars().last().unwrap_or(prev);
                        if s != text {
                            edits.push(Splice {
                                start: r.start,
                                end: r.end,
                                text: xhtml::escape_text(&s),
                            });
                        }
                    }
                }
                edits
            };
            if !edits.is_empty() {
                d.src = opf::splice(&d.src, edits)?;
                d.changed = true;
            }
        }
    }

    // Pass 3: table of contents.
    let mut cands: Vec<Cand> = Vec::new();
    let mut listed: Vec<usize> = Vec::new();
    let mut toc_changed = false;
    let mut replacements: HashMap<String, Vec<u8>> = HashMap::new();
    let mut creations: Vec<(String, Vec<u8>)> = Vec::new();
    let mut manifest_add = String::new();
    if toc {
        let wants_plain = o.chapters.iter().any(|e| e.op == Op::Add);
        for (di, d) in docs.iter().enumerate() {
            let x = xhtml::parse(&d.src)?;
            for n in x
                .descendants()
                .filter(|n| n.is_element() && xhtml::in_body(*n) && !xhtml::protected(*n))
            {
                let tag = xhtml::name(n);
                let id = n.attribute("id").map(str::to_owned);
                if let Some(level) = xhtml::heading_level(tag) {
                    let label = xhtml::label_of(n);
                    if !label.is_empty() {
                        cands.push(Cand {
                            doc: di,
                            insert: opf::name_end(&d.src, n),
                            id,
                            label,
                            level,
                            source: "heading",
                            listed: true,
                        });
                    }
                } else if matches!(tag, "p" | "div")
                    && !n
                        .ancestors()
                        .any(|a| a.is_element() && xhtml::heading_level(xhtml::name(a)).is_some())
                {
                    let Some(text) = xhtml::lone_text(n) else {
                        continue;
                    };
                    let label = outline::label(text);
                    let level = if o.detect && !o.flat {
                        outline::classify(&label, o.caps_headings)
                    } else {
                        None
                    };
                    if level.is_some() || wants_plain || label.chars().count() <= 10 {
                        cands.push(Cand {
                            doc: di,
                            insert: opf::name_end(&d.src, n),
                            id,
                            label,
                            level: level.unwrap_or(2),
                            source: "text",
                            listed: level.is_some(),
                        });
                    }
                }
            }
        }
        if o.detect && !o.flat {
            let pool: Vec<(usize, &str)> = cands
                .iter()
                .enumerate()
                .filter(|(_, c)| !c.listed)
                .map(|(i, c)| (i, c.label.as_str()))
                .collect();
            for i in outline::bare_numerals(&pool) {
                cands[i].listed = true;
            }
        }
        edit_candidates(&mut cands, &o.chapters)?;
        listed = (0..cands.len()).filter(|i| cands[*i].listed).collect();
        if listed.len() > HEADING_LIMIT {
            return Err(Error::TooManyHeadings);
        }
    }
    if toc && (o.flat || !listed.is_empty()) {
        // Give every listed target an id.
        let mut next: HashMap<usize, usize> = HashMap::new();
        let mut taken: HashMap<usize, HashSet<String>> = HashMap::new();
        for &i in &listed {
            let di = cands[i].doc;
            taken.entry(di).or_insert_with(|| {
                xhtml::parse(&docs[di].src)
                    .map(|x| {
                        x.descendants()
                            .filter_map(|n| n.attribute("id").map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default()
            });
        }
        let mut inserts: HashMap<usize, Vec<Splice>> = HashMap::new();
        for &i in &listed {
            if cands[i].id.is_some() {
                continue;
            }
            let di = cands[i].doc;
            let counter = next.entry(di).or_insert(0);
            let used = taken.get_mut(&di).unwrap();
            let id = loop {
                *counter += 1;
                let id = format!("hanni-{}", *counter);
                if used.insert(id.clone()) {
                    break id;
                }
            };
            inserts.entry(di).or_default().push(Splice {
                start: cands[i].insert,
                end: cands[i].insert,
                text: format!(" id=\"{id}\""),
            });
            cands[i].id = Some(id);
        }
        for (di, edits) in inserts {
            docs[di].src = opf::splice(&docs[di].src, edits)?;
            docs[di].changed = true;
        }
        let title = o.title.clone().or_else(|| {
            opf_doc
                .root_element()
                .descendants()
                .find(|n| n.tag_name().name() == "title")
                .and_then(|n| n.text())
                .map(|s| s.trim().to_owned())
        });
        let entries: Vec<(u8, String, String)> = if o.flat {
            let first = docs
                .first()
                .map(|d| d.path.clone())
                .or_else(|| pkg.spine.first().map(|s| pkg.items[*s].path.clone()));
            first
                .map(|p| (1, title.clone().unwrap_or_else(|| "Contents".into()), p))
                .into_iter()
                .map(|(l, t, p)| (l, t, format!("{p}\u{0}")))
                .collect()
        } else {
            listed
                .iter()
                .map(|&i| {
                    (
                        cands[i].level,
                        cands[i].label.clone(),
                        format!(
                            "{}\u{0}{}",
                            docs[cands[i].doc].path,
                            cands[i].id.clone().unwrap_or_default()
                        ),
                    )
                })
                .collect()
        };
        let build = |from: &str| -> outline::Tree {
            outline::tree(
                entries
                    .iter()
                    .map(|(level, label, target)| {
                        let (path, id) = target.split_once('\u{0}').unwrap_or((target, ""));
                        let mut href = paths::relative(from, path);
                        if !id.is_empty() {
                            href.push('#');
                            href.push_str(id);
                        }
                        Flat {
                            level: *level,
                            label: label.clone(),
                            href,
                        }
                    })
                    .collect(),
                o.hierarchy,
            )
        };
        if let Some(path) = &nav_path {
            let src = ar.text(path, 8 << 20)?;
            let list = outline::nav_list(&build(paths::dir(path)));
            replacements.insert(path.clone(), set_nav(&src, &list)?.into_bytes());
            toc_changed = true;
        } else if pkg.version.starts_with('3') {
            let path = paths::resolve(&pkg.dir, "nav.xhtml")
                .filter(|p| !ar.has(p))
                .ok_or(Error::Reader)?;
            let list = outline::nav_list(&build(paths::dir(&path)));
            let title = escape(title.as_deref().unwrap_or("Contents"));
            let page = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"{}\"><head><title>{title}</title></head><body><nav epub:type=\"toc\"><h1>{title}</h1>{list}</nav></body></html>",
                xhtml::OPS
            );
            creations.push((path, page.into_bytes()));
            manifest_add.push_str("<item id=\"hanni-nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>");
            toc_changed = true;
        }
        if let Some(path) = &ncx_path {
            let tree = build(paths::dir(path));
            let src = ar.text(path, 8 << 20)?;
            replacements.insert(path.clone(), set_ncx(&src, &tree)?.into_bytes());
            toc_changed = true;
        }
    }

    // Package metadata.
    let mut ops: Vec<Splice> = Vec::new();
    let root = opf_doc.root_element();
    let metadata = root
        .children()
        .find(|n| n.is_element() && xhtml::name(*n) == "metadata")
        .ok_or(Error::Reader)?;
    for (tag, value) in [
        ("title", &o.title),
        ("creator", &o.author),
        ("language", &o.language),
    ] {
        let Some(value) = value else { continue };
        let found = metadata.children().find(|n| {
            n.is_element() && n.tag_name().name() == tag && n.tag_name().namespace() == Some(DC)
        });
        match found {
            Some(n) if n.text().map(str::trim) == Some(value.as_str()) => {}
            Some(n) => ops.push(opf::replace_text(&opf_src, n, value)),
            None => ops.push(opf::append(
                &opf_src,
                metadata,
                format!("<dc:{tag} xmlns:dc=\"{DC}\">{}</dc:{tag}>", escape(value)),
            )),
        }
    }
    let changed = docs.iter().any(|d| d.changed) || !ops.is_empty() || toc_changed;
    if changed && pkg.version.starts_with('3') {
        let stamp = o.modified.clone().unwrap_or_else(now);
        let found = metadata.children().find(|n| {
            n.is_element()
                && xhtml::name(*n) == "meta"
                && n.attribute("property") == Some("dcterms:modified")
        });
        match found {
            Some(n) => ops.push(opf::replace_text(&opf_src, n, &stamp)),
            None => ops.push(opf::append(
                &opf_src,
                metadata,
                format!("<meta property=\"dcterms:modified\">{stamp}</meta>"),
            )),
        }
    }
    if !manifest_add.is_empty() {
        let manifest = root
            .children()
            .find(|n| n.is_element() && xhtml::name(*n) == "manifest")
            .ok_or(Error::Reader)?;
        ops.push(opf::append(&opf_src, manifest, manifest_add));
    }
    let mut unchanged = ops.is_empty();
    if !ops.is_empty() {
        replacements.insert(opf_path.clone(), opf::splice(&opf_src, ops)?.into_bytes());
    }
    for d in docs.iter().filter(|d| d.changed) {
        replacements.insert(d.path.clone(), d.src.clone().into_bytes());
        unchanged = false;
    }
    unchanged &= replacements.is_empty() && creations.is_empty();

    let report = json!({
        "documents": docs.len(),
        "skipped": skipped,
        "changed": replacements.keys().chain(creations.iter().map(|(p, _)| p)).collect::<Vec<_>>(),
        "removed": { "headers": headers, "numbers": numbers },
        "dehyphenated": dehyphenated,
        "replaced": replaced,
        "toc": if toc_changed { "rebuilt" } else { "kept" },
        "chapters": listed.iter().enumerate().map(|(n, &i)| json!({
            "at": n, "level": cands[i].level, "title": cands[i].label,
            "file": docs[cands[i].doc].path, "source": cands[i].source,
        })).collect::<Vec<_>>(),
    });
    if !write {
        return Ok(Outcome {
            bytes: Vec::new(),
            report,
        });
    }
    if unchanged {
        return Ok(Outcome {
            bytes: data.to_vec(),
            report,
        });
    }
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (i, name) in ar.names.clone().iter().enumerate() {
        check(cancel)?;
        match replacements.get(name) {
            Some(bytes) => {
                out.start_file(name, deflated)?;
                out.write_all(bytes)?;
            }
            None => out.raw_copy_file(ar.zip.by_index_raw(i).map_err(|_| Error::Reader)?)?,
        }
    }
    for (name, bytes) in &creations {
        out.start_file(name, deflated)?;
        out.write_all(bytes)?;
    }
    let bytes = out.finish()?.into_inner();
    if bytes.len() > OUTPUT_LIMIT {
        return Err(Error::KindleLimit);
    }
    Ok(Outcome { bytes, report })
}

/// Apply "chapters" edits. Indexes count entries as detected, in book order.
/// Only add, remove, rename and level make sense without restructuring files.
fn edit_candidates(cands: &mut [Cand], edits: &[Edit]) -> Result<()> {
    let listed: Vec<usize> = (0..cands.len()).filter(|i| cands[*i].listed).collect();
    let originals: Vec<String> = cands.iter().map(|c| c.label.clone()).collect();
    for edit in edits {
        let at = match (&edit.target, edit.op) {
            (Target::At(n), Op::Remove | Op::Rename | Op::Level) => {
                *listed.get(*n).ok_or(Error::Invalid)?
            }
            (Target::Text(t), op) => {
                let key = outline::label(t);
                (0..cands.len())
                    .find(|i| originals[*i] == key && (cands[*i].listed || op == Op::Add))
                    .ok_or(Error::Invalid)?
            }
            _ => return Err(Error::Invalid),
        };
        let c = &mut cands[at];
        match edit.op {
            Op::Add => {
                c.listed = true;
                c.level = edit.level.unwrap_or(2);
                if let Some(t) = &edit.title {
                    c.label = t.clone();
                }
            }
            Op::Remove => c.listed = false,
            Op::Rename => c.label = edit.title.clone().ok_or(Error::Invalid)?,
            Op::Level => c.level = edit.level.unwrap_or(c.level),
            Op::Split | Op::Join | Op::Delete => return Err(Error::Invalid),
        }
    }
    Ok(())
}

fn set_nav(src: &str, list: &str) -> Result<String> {
    let doc = xhtml::parse(src)?;
    let nav = doc
        .descendants()
        .find(|n| {
            n.is_element()
                && xhtml::name(*n) == "nav"
                && xhtml::epub_type(*n).split_whitespace().any(|t| t == "toc")
        })
        .ok_or(Error::Reader)?;
    let edit = match nav
        .children()
        .find(|n| n.is_element() && xhtml::name(*n) == "ol")
    {
        Some(ol) => Splice {
            start: ol.range().start,
            end: ol.range().end,
            text: list.to_owned(),
        },
        None => opf::append(src, nav, list.to_owned()),
    };
    opf::splice(src, vec![edit])
}

fn set_ncx(src: &str, tree: &outline::Tree) -> Result<String> {
    let doc = Document::parse(src).map_err(|_| Error::Reader)?;
    let map = doc
        .descendants()
        .find(|n| n.is_element() && xhtml::name(*n) == "navMap")
        .ok_or(Error::Reader)?;
    let mut edits = vec![Splice {
        start: opf::open_end(src, map),
        end: src[..map.range().end]
            .rfind("</")
            .unwrap_or(map.range().end),
        text: outline::ncx_points(tree),
    }];
    if let Some(depth) = doc
        .descendants()
        .find(|n| n.is_element() && n.attribute("name") == Some("dtb:depth"))
        && let Some(a) = depth.attributes().find(|a| a.name() == "content")
    {
        let r = a.range_value();
        edits.push(Splice {
            start: r.start,
            end: r.end,
            text: depth_of(tree, &tree.roots).max(1).to_string(),
        });
    }
    opf::splice(src, edits)
}
fn depth_of(t: &outline::Tree, ids: &[usize]) -> usize {
    ids.iter()
        .map(|i| 1 + depth_of(t, &t.items[*i].children))
        .max()
        .unwrap_or(0)
}
