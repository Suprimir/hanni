//! Package document: metadata, manifest and spine. Edits are text splices so
//! everything we do not touch stays byte-for-byte identical.
use super::{Error, Result, escape, paths};
use roxmltree::{Document, Node};

pub(super) struct Splice {
    pub start: usize,
    pub end: usize,
    pub text: String,
}
pub(super) fn splice(src: &str, mut edits: Vec<Splice>) -> Result<String> {
    edits.sort_by_key(|e| (e.start, e.end));
    let mut out = String::with_capacity(src.len());
    let mut at = 0;
    for e in edits {
        if e.start < at || e.end < e.start || e.end > src.len() {
            return Err(Error::Reader);
        }
        out.push_str(&src[at..e.start]);
        out.push_str(&e.text);
        at = e.end;
    }
    out.push_str(&src[at..]);
    Ok(out)
}

/// End of the start tag (index after '>'), aware of quoted attributes.
pub(super) fn open_end(src: &str, node: Node) -> usize {
    let start = node.range().start;
    let mut quote = None;
    for (i, c) in src[start..].char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return start + i + 1,
            _ => {}
        }
    }
    src.len()
}
/// Offset just after the element name in its start tag.
pub(super) fn name_end(src: &str, node: Node) -> usize {
    let start = node.range().start + 1;
    start
        + src[start..]
            .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .unwrap_or(0)
}
pub(super) fn replace_text(src: &str, node: Node, text: &str) -> Splice {
    let range = node.range();
    let open = open_end(src, node);
    if src[..open].ends_with("/>") {
        let tag = &src[range.start + 1..name_end(src, node)];
        return Splice {
            start: range.start,
            end: range.end,
            text: format!("<{tag}>{}</{tag}>", escape(text)),
        };
    }
    let close = src[..range.end].rfind("</").unwrap_or(range.end);
    Splice {
        start: open,
        end: close,
        text: escape(text),
    }
}
pub(super) fn append(src: &str, parent: Node, text: String) -> Splice {
    let at = src[..parent.range().end]
        .rfind("</")
        .unwrap_or(parent.range().end);
    Splice {
        start: at,
        end: at,
        text,
    }
}

pub(super) struct Item {
    pub id: String,
    pub path: String,
    pub media: String,
    pub properties: String,
}
pub(super) struct Package {
    pub dir: String,
    pub version: String,
    pub items: Vec<Item>,
    pub spine: Vec<usize>,
    pub toc_id: Option<String>,
}

pub(super) fn parse<'a>(src: &'a str, path: &str) -> Result<(Document<'a>, Package)> {
    let doc = Document::parse(src).map_err(|_| Error::Reader)?;
    let root = doc.root_element();
    if root.tag_name().name() != "package" {
        return Err(Error::Reader);
    }
    let dir = paths::dir(path).to_owned();
    let section = |name: &str| {
        root.children()
            .find(|n| n.is_element() && n.tag_name().name() == name)
    };
    let manifest = section("manifest").ok_or(Error::Reader)?;
    let mut items = Vec::new();
    for n in manifest
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "item")
    {
        let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) else {
            continue;
        };
        let Some(p) = paths::resolve(&dir, href) else {
            continue;
        };
        items.push(Item {
            id: id.to_owned(),
            path: p,
            media: n.attribute("media-type").unwrap_or("").to_owned(),
            properties: n.attribute("properties").unwrap_or("").to_owned(),
        });
    }
    let spine_node = section("spine").ok_or(Error::Reader)?;
    let spine = spine_node
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "itemref")
        .filter_map(|n| {
            items
                .iter()
                .position(|i| Some(i.id.as_str()) == n.attribute("idref"))
        })
        .collect();
    let package = Package {
        dir,
        version: root.attribute("version").unwrap_or("2.0").to_owned(),
        toc_id: spine_node.attribute("toc").map(str::to_owned),
        items,
        spine,
    };
    Ok((doc, package))
}
