//! WordprocessingML main story, core properties and inline raster images.
//! Relationships can only address embedded word/media entries.
use super::{Document, Result, escape};
use roxmltree::{Document as Xml, Node};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
};
use zip::ZipArchive;

type Package<'a> = ZipArchive<Cursor<&'a [u8]>>;
fn read(zip: &mut Package<'_>, path: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    zip.by_name(path)?
        .take((16 << 20) + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 16 << 20 {
        return Err("part too large".into());
    }
    Ok(bytes)
}
fn part(zip: &mut Package<'_>, path: &str) -> Result<String> {
    if zip.index_for_name(path).is_none() {
        return Ok(String::new());
    }
    Ok(String::from_utf8(read(zip, path)?)?)
}
fn xml(text: &str) -> Result<Xml<'_>> {
    Ok(Xml::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: 500000,
            ..Default::default()
        },
    )?)
}
fn attr<'a>(node: Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}
fn child<'a>(node: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    node.children().find(|n| n.has_tag_name(name))
}
fn val<'a>(node: Node<'a, 'a>, name: &str) -> Option<&'a str> {
    attr(child(node, name)?, "val")
}
fn outline(node: Node<'_, '_>) -> Option<u8> {
    val(node, "outlineLvl")?
        .parse::<u8>()
        .ok()
        .filter(|n| *n < 6)
        .map(|i| i + 1)
}
fn heading(name: &str) -> Option<u8> {
    let s = name.to_lowercase().replace(' ', "");
    if matches!(s.as_str(), "title" | "título") {
        return Some(1);
    }
    ["heading", "título", "titulo", "überschrift", "titre"]
        .iter()
        .find_map(|p| s.strip_prefix(p))?
        .parse::<u8>()
        .ok()
        .filter(|n| (1..=6).contains(n))
}

#[derive(Default)]
struct Word {
    doc: Document,
    styles: HashMap<String, u8>,
    links: HashMap<String, String>,
    loaded: HashMap<String, String>,
    ordered: HashSet<String>,
    list_styles: HashMap<String, String>,
}
impl Word {
    fn metadata(&mut self, zip: &mut Package<'_>) -> Result<()> {
        let core = part(zip, "docProps/core.xml")?;
        if !core.is_empty() {
            for node in xml(&core)?.root_element().children() {
                let text = node.text().unwrap_or_default().trim();
                match node.tag_name().name() {
                    "title" => self.doc.title = text.into(),
                    "creator" => self.doc.author = text.into(),
                    "language" => self.doc.lang = text.into(),
                    _ => {}
                }
            }
        }
        let styles = part(zip, "word/styles.xml")?;
        if !styles.is_empty() {
            for style in xml(&styles)?
                .root_element()
                .children()
                .filter(|n| n.has_tag_name("style"))
            {
                if let Some(id) = attr(style, "styleId")
                    && let Some(num) = child(style, "pPr")
                        .and_then(|n| child(n, "numPr"))
                        .and_then(|n| val(n, "numId"))
                {
                    self.list_styles.insert(id.into(), num.into());
                }
                if let Some(id) = attr(style, "styleId")
                    && let Some(level) = child(style, "pPr")
                        .and_then(outline)
                        .or_else(|| val(style, "name").and_then(heading))
                {
                    self.styles.insert(id.into(), level);
                }
            }
        }
        let numbering = part(zip, "word/numbering.xml")?;
        if !numbering.is_empty() {
            let numbering = xml(&numbering)?;
            let root = numbering.root_element();
            let ordered: HashSet<_> = root
                .children()
                .filter(|n| n.has_tag_name("abstractNum"))
                .filter(|n| {
                    child(*n, "lvl")
                        .and_then(|v| val(v, "numFmt"))
                        .is_some_and(|v| !matches!(v, "bullet" | "none"))
                })
                .filter_map(|n| attr(n, "abstractNumId"))
                .collect();
            for num in root.children().filter(|n| n.has_tag_name("num")) {
                if let Some(id) = attr(num, "numId")
                    && val(num, "abstractNumId").is_some_and(|v| ordered.contains(v))
                {
                    self.ordered.insert(id.into());
                }
            }
        }
        let rels = part(zip, "word/_rels/document.xml.rels")?;
        if !rels.is_empty() {
            for rel in xml(&rels)?.root_element().children() {
                if rel.attribute("TargetMode") == Some("External") {
                    continue;
                }
                if let (Some(id), Some(path)) = (rel.attribute("Id"), rel.attribute("Target")) {
                    let path = path.strip_prefix("/word/").unwrap_or(path);
                    if path.starts_with("media/") && !path.contains("..") && !path.contains('\\') {
                        self.links.insert(id.into(), format!("word/{path}"));
                    }
                }
            }
        }
        Ok(())
    }
    fn image(&mut self, zip: &mut Package<'_>, id: &str, alt: &str) -> Result<()> {
        let Some(path) = self.links.get(id) else {
            return Ok(());
        };
        if !self.loaded.contains_key(path) {
            let name = self.doc.picture(read(zip, path)?)?.unwrap_or_default();
            self.loaded.insert(path.clone(), name);
        }
        let name = &self.loaded[path];
        if !name.is_empty() {
            self.doc
                .body
                .push_str(&format!("<img src=\"{name}\" alt=\"{}\"/>", escape(alt)));
        }
        Ok(())
    }
    fn walk(&mut self, zip: &mut Package<'_>, node: Node<'_, '_>, depth: usize) -> Result<()> {
        if depth > 64 || self.doc.body.len() > 32 << 20 {
            return Err("structure limit".into());
        }
        let name = node.tag_name().name();
        let mut tags = Vec::new();
        match name {
            "pPr" | "rPr" | "del" | "moveFrom" | "instrText" | "object" | "altChunk"
            | "Fallback" | "sectPr" | "tblPr" | "tcPr" => return Ok(()),
            "t" => {
                self.doc
                    .body
                    .push_str(&escape(node.text().unwrap_or_default()));
                return Ok(());
            }
            "tab" => self.doc.body.push_str("&#160;&#160;&#160;"),
            "br" | "cr" => self.doc.body.push_str("<br/>"),
            "blip" | "imagedata" => {
                if let Some(id) = attr(node, "embed").or_else(|| attr(node, "id")) {
                    let alt = node
                        .ancestors()
                        .find(|n| n.has_tag_name("inline") || n.has_tag_name("anchor"))
                        .and_then(|n| child(n, "docPr"))
                        .and_then(|n| n.attribute("descr"))
                        .unwrap_or_default();
                    self.image(zip, id, alt)?
                }
            }
            "p" => {
                let props = child(node, "pPr");
                let level = props.and_then(outline).or_else(|| {
                    props
                        .and_then(|p| val(p, "pStyle"))
                        .and_then(|s| self.styles.get(s).copied().or_else(|| heading(s)))
                });
                tags.push(match level {
                    Some(1) => "h1",
                    Some(2) => "h2",
                    Some(3) => "h3",
                    Some(4) => "h4",
                    Some(5) => "h5",
                    Some(6) => "h6",
                    _ => "p",
                });
            }
            "tbl" => tags.push("table"),
            "tr" => tags.push("tr"),
            "tc" => tags.push("td"),
            "r" => {
                if let Some(props) = child(node, "rPr") {
                    for (prop, tag) in [
                        ("b", "strong"),
                        ("i", "em"),
                        ("u", "u"),
                        ("strike", "s"),
                        ("vanish", "hidden"),
                    ] {
                        if let Some(v) = child(props, prop)
                            && !matches!(attr(v, "val"), Some("0" | "false" | "none" | "off"))
                        {
                            if tag == "hidden" {
                                return Ok(());
                            }
                            tags.push(tag);
                        }
                    }
                    if self.doc.lang.is_empty()
                        && let Some(lang) = val(props, "lang")
                    {
                        self.doc.lang = lang.into()
                    }
                }
            }
            _ => {}
        }
        for tag in &tags {
            self.doc.body.push_str(&format!("<{tag}>"))
        }
        let mut list = None;
        for item in node.children().filter(|n| n.is_element()) {
            let id = child(item, "pPr")
                .and_then(|n| child(n, "numPr"))
                .and_then(|n| val(n, "numId"))
                .or_else(|| {
                    child(item, "pPr")
                        .and_then(|p| val(p, "pStyle"))
                        .and_then(|id| self.list_styles.get(id).map(String::as_str))
                })
                .filter(|v| *v != "0");
            let kind = id.map(|s| if self.ordered.contains(s) { "ol" } else { "ul" });
            if kind != list {
                if let Some(old) = list {
                    self.doc.body.push_str(&format!("</{old}>"))
                }
                if let Some(new) = kind {
                    self.doc.body.push_str(&format!("<{new}>"))
                }
                list = kind;
            }
            if kind.is_some() {
                self.doc.body.push_str("<li>")
            }
            self.walk(zip, item, depth + 1)?;
            if kind.is_some() {
                self.doc.body.push_str("</li>")
            }
        }
        if let Some(old) = list {
            self.doc.body.push_str(&format!("</{old}>"))
        }
        for tag in tags.iter().rev() {
            self.doc.body.push_str(&format!("</{tag}>"))
        }
        Ok(())
    }
}

pub(super) fn parse(bytes: &[u8]) -> Result<Document> {
    let mut zip = ZipArchive::new(Cursor::new(bytes))?;
    if zip.len() > 10000 {
        return Err("too many parts".into());
    }
    let mut total = 0u64;
    for i in 0..zip.len() {
        let file = zip.by_index_raw(i)?;
        total = total.saturating_add(file.size());
        if file.encrypted()
            || file.enclosed_name().is_none()
            || file.is_symlink()
            || total > 256 << 20
            || file.name()?.to_lowercase().ends_with("vbaproject.bin")
        {
            return Err("unsupported package".into());
        }
    }
    let types = part(&mut zip, "[Content_Types].xml")?;
    if !xml(&types)?.descendants().any(|n|n.attribute("PartName")==Some("/word/document.xml")&&n.attribute("ContentType")==Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml")){
        return Err("not a Word document".into());
    }
    let text = part(&mut zip, "word/document.xml")?;
    let main = xml(&text)?;
    let root = main.root_element();
    if !root.has_tag_name("document") {
        return Err("no document".into());
    }
    let mut word = Word::default();
    word.metadata(&mut zip)?;
    word.walk(&mut zip, child(root, "body").ok_or("no main story")?, 0)?;
    Ok(word.doc)
}
