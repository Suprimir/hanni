//! Package document parsing and span-preserving edits (manifest, spine, metadata, cover).
use super::options::{Change, Metadata};
use super::refs;
use crate::catalog::{Error, Result};
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::{BTreeMap, HashMap, HashSet};

const DC: &str = "http://purl.org/dc/elements/1.1/";

pub(super) struct Item {
    pub id: String,
    pub path: String,
    pub media: String,
    pub properties: Vec<String>,
}

pub(super) struct Package {
    pub dir: String,
    pub version: String,
    pub items: Vec<Item>,
    pub cover: Option<usize>,
    pub title: String,
    pub authors: Vec<String>,
}

pub(super) struct NewItem {
    pub id: String,
    /// Path relative to the package directory.
    pub href: String,
    pub media: String,
    pub properties: Option<String>,
}

#[derive(Default)]
pub(super) struct Plan {
    pub remove: HashSet<String>,
    pub media: HashMap<String, String>,
    pub add: Vec<NewItem>,
    pub cover_meta: Option<String>,
    pub drop_cover_meta: bool,
}

fn document(text: &str) -> Result<Document<'_>> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(text.trim_start_matches('\u{feff}'), options)
        .map_err(|_| Error::Reader)
}

pub(super) fn strip_bom(text: &str) -> &str {
    text.trim_start_matches('\u{feff}')
}

fn child<'a, 'b>(parent: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    parent
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

fn plain_text(node: Node) -> String {
    node.descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect::<String>()
        .trim()
        .to_string()
}

pub(super) fn parse(text: &str, path: &str) -> Result<Package> {
    let doc = document(text)?;
    let root = doc.root_element();
    if root.tag_name().name() != "package" {
        return Err(Error::Reader);
    }
    let dir = refs::dir_of(path).to_string();
    let manifest = child(root, "manifest").ok_or(Error::Reader)?;
    let metadata = child(root, "metadata").ok_or(Error::Reader)?;
    let mut items = Vec::new();
    for n in manifest
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "item")
    {
        let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) else {
            continue;
        };
        let Some(resolved) = refs::resolve(&dir, href) else {
            continue;
        };
        items.push(Item {
            id: id.to_string(),
            path: resolved,
            media: n.attribute("media-type").unwrap_or("").to_string(),
            properties: n
                .attribute("properties")
                .unwrap_or("")
                .split_whitespace()
                .map(str::to_string)
                .collect(),
        });
    }
    let mut cover_id = None;
    for m in metadata.children().filter(|n| n.is_element()) {
        let name = m.tag_name().name();
        if name == "meta" {
            if m.attribute("property") == Some("rendition:layout")
                && plain_text(m) == "pre-paginated"
            {
                return Err(Error::Reader);
            }
            if m.attribute("name") == Some("fixed-layout")
                && m.attribute("content")
                    .is_some_and(|c| c.eq_ignore_ascii_case("true"))
            {
                return Err(Error::Reader);
            }
            if m.attribute("name") == Some("cover") {
                cover_id = m.attribute("content").map(str::to_string);
            }
        }
    }
    let is_image = |i: &Item| i.media.starts_with("image/");
    let cover = items
        .iter()
        .position(|i| i.properties.iter().any(|p| p == "cover-image") && is_image(i))
        .or_else(|| {
            cover_id
                .as_ref()
                .and_then(|id| items.iter().position(|i| &i.id == id && is_image(i)))
        })
        .or_else(|| {
            items.iter().position(|i| {
                matches!(i.id.as_str(), "cover" | "cover-image" | "cover_image") && is_image(i)
            })
        });
    let dc = |name: &str| -> Vec<String> {
        metadata
            .children()
            .filter(|n| {
                n.is_element()
                    && n.tag_name().name() == name
                    && n.tag_name().namespace() == Some(DC)
            })
            .map(plain_text)
            .collect()
    };
    Ok(Package {
        dir,
        version: root.attribute("version").unwrap_or("2.0").to_string(),
        items,
        cover,
        title: dc("title").into_iter().next().unwrap_or_default(),
        authors: dc("creator"),
    })
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
    out
}

/// Prefix (with colon) and optional namespace declaration for a new element.
fn qualified(at: Node, ns: Option<&str>) -> (String, String) {
    let Some(ns) = ns else {
        return (String::new(), String::new());
    };
    if at.lookup_namespace_uri(None) == Some(ns) {
        return (String::new(), String::new());
    }
    match at.lookup_prefix(ns) {
        Some(p) if !p.is_empty() => (format!("{p}:"), String::new()),
        _ => ("dc:".into(), format!(" xmlns:dc=\"{ns}\"")),
    }
}

struct Edits<'a> {
    text: &'a str,
    spans: BTreeMap<usize, (usize, String)>,
}

impl<'a> Edits<'a> {
    fn remove(&mut self, node: Node) {
        let r = node.range();
        let bytes = self.text.as_bytes();
        let mut start = r.start;
        while start > 0 && matches!(bytes[start - 1], b' ' | b'\t') {
            start -= 1;
        }
        if start > 0 && bytes[start - 1] == b'\n' {
            start -= 1;
            if start > 0 && bytes[start - 1] == b'\r' {
                start -= 1;
            }
        } else {
            start = r.start;
        }
        self.spans.insert(start, (r.end, String::new()));
    }
    fn replace(&mut self, range: std::ops::Range<usize>, with: String) {
        self.spans.insert(range.start, (range.end, with));
    }
    fn finish(self) -> String {
        let mut out = String::with_capacity(self.text.len());
        let mut at = 0;
        for (start, (end, with)) in self.spans {
            if start < at {
                continue;
            }
            out.push_str(&self.text[at..start]);
            out.push_str(&with);
            at = end;
        }
        out.push_str(&self.text[at..]);
        out
    }
}

fn closing(text: &str, node: Node) -> Result<usize> {
    let r = node.range();
    let close = text[r.clone()]
        .rfind("</")
        .map(|i| r.start + i)
        .ok_or(Error::Reader)?;
    let bytes = text.as_bytes();
    let mut at = close;
    while at > r.start && matches!(bytes[at - 1], b' ' | b'\t') {
        at -= 1;
    }
    if at > r.start && bytes[at - 1] == b'\n' {
        at -= 1;
        if at > r.start && bytes[at - 1] == b'\r' {
            at -= 1;
        }
        Ok(at)
    } else {
        Ok(close)
    }
}

fn meta_matches(n: &Node, key: &str, value: &str) -> bool {
    n.is_element() && n.tag_name().name() == "meta" && n.attribute(key) == Some(value)
}

pub(super) fn edit(text: &str, plan: &Plan, change: &Metadata) -> Result<String> {
    let text = strip_bom(text);
    let doc = document(text)?;
    let root = doc.root_element();
    let manifest = child(root, "manifest").ok_or(Error::Reader)?;
    let metadata = child(root, "metadata").ok_or(Error::Reader)?;
    let mut e = Edits {
        text,
        spans: BTreeMap::new(),
    };
    let mut meta_out = String::new();
    let mut manifest_out = String::new();

    for n in manifest
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "item")
    {
        let Some(id) = n.attribute("id") else {
            continue;
        };
        if plan.remove.contains(id) {
            e.remove(n);
        } else if let Some(media) = plan.media.get(id)
            && let Some(attr) = n.attribute_node("media-type")
        {
            e.replace(attr.range_value(), escape(media));
        }
    }
    if let Some(spine) = child(root, "spine") {
        for n in spine
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "itemref")
        {
            if n.attribute("idref")
                .is_some_and(|id| plan.remove.contains(id))
            {
                e.remove(n);
            }
        }
    }
    let (mp, _) = qualified(manifest, manifest.tag_name().namespace());
    let manifest_prefix = if mp == "dc:" { String::new() } else { mp };
    for item in &plan.add {
        manifest_out.push_str(&format!(
            "\n    <{p}item id=\"{}\" href=\"{}\" media-type=\"{}\"{}/>",
            escape(&item.id),
            escape(&refs::encode(&item.href)),
            escape(&item.media),
            item.properties
                .as_ref()
                .map(|p| format!(" properties=\"{}\"", escape(p)))
                .unwrap_or_default(),
            p = manifest_prefix,
        ));
    }

    let (dcp, dcd) = qualified(metadata, Some(DC));
    let (metap, _) = {
        let (p, d) = qualified(metadata, metadata.tag_name().namespace());
        if p == "dc:" {
            (String::new(), d)
        } else {
            (p, d)
        }
    };
    let unique = root.attribute("unique-identifier").unwrap_or("");
    let mut removed_ids: HashSet<String> = HashSet::new();
    let mut removed: HashSet<usize> = HashSet::new();
    let kids: Vec<Node> = metadata.children().filter(|n| n.is_element()).collect();
    let mut drop = |e: &mut Edits, n: Node, removed_ids: &mut HashSet<String>| {
        if removed.insert(n.id().get_usize()) {
            if let Some(id) = n.attribute("id") {
                removed_ids.insert(id.to_string());
            }
            e.remove(n);
        }
    };
    let is_dc =
        |n: &Node, name: &str| n.tag_name().name() == name && n.tag_name().namespace() == Some(DC);
    let dc_element = |name: &str, value: &str, extra: &str| {
        format!(
            "\n    <{dcp}{name}{dcd}{extra}>{}</{dcp}{name}>",
            escape(value)
        )
    };
    let mut simple = |e: &mut Edits,
                      name: &str,
                      c: &Change<String>,
                      required: bool,
                      meta_out: &mut String,
                      removed_ids: &mut HashSet<String>|
     -> Result<()> {
        match c {
            Change::Keep => {}
            Change::Clear if required => return Err(Error::Invalid),
            Change::Clear => kids
                .iter()
                .filter(|n| is_dc(n, name))
                .for_each(|n| drop(e, *n, removed_ids)),
            Change::Set(v) => {
                kids.iter()
                    .filter(|n| is_dc(n, name))
                    .for_each(|n| drop(e, *n, removed_ids));
                meta_out.push_str(&dc_element(name, v, ""));
            }
        }
        Ok(())
    };
    simple(
        &mut e,
        "title",
        &change.title,
        true,
        &mut meta_out,
        &mut removed_ids,
    )?;
    simple(
        &mut e,
        "language",
        &change.language,
        true,
        &mut meta_out,
        &mut removed_ids,
    )?;
    simple(
        &mut e,
        "publisher",
        &change.publisher,
        false,
        &mut meta_out,
        &mut removed_ids,
    )?;
    simple(
        &mut e,
        "date",
        &change.date,
        false,
        &mut meta_out,
        &mut removed_ids,
    )?;
    simple(
        &mut e,
        "description",
        &change.description,
        false,
        &mut meta_out,
        &mut removed_ids,
    )?;
    for (name, c) in [("creator", &change.author), ("subject", &change.tags)] {
        match c {
            Change::Keep => {}
            Change::Clear | Change::Set(_) => {
                kids.iter()
                    .filter(|n| is_dc(n, name))
                    .for_each(|n| drop(&mut e, *n, &mut removed_ids));
                if let Change::Set(values) = c {
                    for v in values {
                        meta_out.push_str(&dc_element(name, v, ""));
                    }
                }
            }
        }
    }
    if change.isbn != Change::Keep {
        for n in kids.iter().filter(|n| is_dc(n, "identifier")) {
            let value = plain_text(*n).to_ascii_lowercase();
            let scheme = n
                .attributes()
                .any(|a| a.name() == "scheme" && a.value().eq_ignore_ascii_case("isbn"));
            if (scheme || value.starts_with("urn:isbn:")) && n.attribute("id") != Some(unique) {
                drop(&mut e, *n, &mut removed_ids);
            }
        }
        if let Change::Set(v) = &change.isbn {
            meta_out.push_str(&dc_element("identifier", &format!("urn:isbn:{v}"), ""));
        }
    }
    if change.series != Change::Keep || change.volume != Change::Keep {
        let old_name = kids
            .iter()
            .find(|n| meta_matches(n, "name", "calibre:series"))
            .and_then(|n| n.attribute("content").map(str::to_string))
            .or_else(|| {
                kids.iter()
                    .find(|n| meta_matches(n, "property", "belongs-to-collection"))
                    .map(|n| plain_text(*n))
            });
        let old_volume = kids
            .iter()
            .find(|n| meta_matches(n, "name", "calibre:series_index"))
            .and_then(|n| n.attribute("content").map(str::to_string))
            .or_else(|| {
                kids.iter()
                    .find(|n| meta_matches(n, "property", "group-position"))
                    .map(|n| plain_text(*n))
            });
        let name = match &change.series {
            Change::Keep => old_name,
            Change::Clear => None,
            Change::Set(s) => Some(s.clone()),
        };
        let volume = match &change.volume {
            Change::Keep => old_volume,
            Change::Clear => None,
            Change::Set(v) => Some(v.clone()),
        };
        if name.is_none() && matches!(change.volume, Change::Set(_)) {
            return Err(Error::Invalid);
        }
        for n in &kids {
            let old = meta_matches(n, "name", "calibre:series")
                || meta_matches(n, "name", "calibre:series_index")
                || meta_matches(n, "property", "belongs-to-collection")
                || (meta_matches(n, "property", "group-position")
                    && n.attribute("refines").is_some())
                || (meta_matches(n, "property", "collection-type")
                    && n.attribute("refines").is_some());
            if old {
                drop(&mut e, *n, &mut removed_ids);
            }
        }
        if let Some(name) = name {
            let taken: HashSet<&str> = doc
                .descendants()
                .filter_map(|n| n.attribute("id"))
                .filter(|id| !removed_ids.contains(*id))
                .collect();
            let mut id = "hanni-series".to_string();
            let mut k = 1;
            while taken.contains(id.as_str()) {
                k += 1;
                id = format!("hanni-series-{k}");
            }
            meta_out.push_str(&format!(
                "\n    <{metap}meta property=\"belongs-to-collection\" id=\"{id}\">{}</{metap}meta>",
                escape(&name)
            ));
            meta_out.push_str(&format!(
                "\n    <{metap}meta refines=\"#{id}\" property=\"collection-type\">series</{metap}meta>"
            ));
            meta_out.push_str(&format!(
                "\n    <{metap}meta name=\"calibre:series\" content=\"{}\"/>",
                escape(&name)
            ));
            if let Some(v) = &volume {
                meta_out.push_str(&format!(
                    "\n    <{metap}meta refines=\"#{id}\" property=\"group-position\">{}</{metap}meta>",
                    escape(v)
                ));
                meta_out.push_str(&format!(
                    "\n    <{metap}meta name=\"calibre:series_index\" content=\"{}\"/>",
                    escape(v)
                ));
            }
        }
    }
    if plan.drop_cover_meta || plan.cover_meta.is_some() {
        for n in kids.iter().filter(|n| meta_matches(n, "name", "cover")) {
            drop(&mut e, *n, &mut removed_ids);
        }
    }
    if let Some(id) = &plan.cover_meta {
        meta_out.push_str(&format!(
            "\n    <{metap}meta name=\"cover\" content=\"{}\"/>",
            escape(id)
        ));
    }
    // Refinements of removed elements would dangle.
    for n in &kids {
        if let Some(target) = n.attribute("refines").and_then(|r| r.strip_prefix('#'))
            && removed_ids.contains(target)
        {
            drop(&mut e, *n, &mut removed_ids);
        }
    }
    if !meta_out.is_empty() {
        let at = closing(text, metadata)?;
        e.spans.insert(at, (at, meta_out));
    }
    if !manifest_out.is_empty() {
        let at = closing(text, manifest)?;
        e.spans.insert(at, (at, manifest_out));
    }
    Ok(e.finish())
}
