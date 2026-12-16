//! FictionBook is XML with inline base64 resources. Only emit known XHTML
//! elements and generated paths. Never dereference an external link or image.
use super::{
    Error, Result,
    conversion::{check, escape},
};
use base64::prelude::*;
use roxmltree::{Document, Node};
use std::{
    collections::HashMap,
    io::{Cursor, Write},
    sync::atomic::AtomicBool,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub(super) fn decode(data: &[u8]) -> Result<std::borrow::Cow<'_, str>> {
    let (encoding, skip) = encoding_rs::Encoding::for_bom(data).unwrap_or_else(|| {
        let head = String::from_utf8_lossy(&data[..data.len().min(256)]).to_ascii_lowercase();
        let encoding = head
            .strip_prefix("<?xml")
            .and_then(|s| s.split_once("?>"))
            .and_then(|(s, _)| s.split_once("encoding"))
            .and_then(|(_, v)| v.split(['"', '\'']).nth(1))
            .and_then(|label| encoding_rs::Encoding::for_label(label.as_bytes()))
            .unwrap_or(encoding_rs::UTF_8);
        (encoding, 0)
    });
    encoding
        .decode_without_bom_handling_and_without_replacement(&data[skip..])
        .ok_or(Error::Literature)
}
fn parse(text: &str) -> Result<Document<'_>> {
    let doc = Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: 490_000,
            ..Default::default()
        },
    )
    .map_err(|_| Error::Literature)?;
    if !doc.root_element().has_tag_name("FictionBook") {
        return Err(Error::Literature);
    }
    Ok(doc)
}
fn child<'a>(node: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    node.children().find(|n| n.has_tag_name(name))
}
fn label(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}
fn target<'a>(node: Node<'a, 'a>) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == "href")?
        .value()
        .strip_prefix('#')
}
fn cover_id<'a>(root: Node<'a, 'a>) -> Option<&'a str> {
    let info = child(child(root, "description")?, "title-info")?;
    target(child(child(info, "coverpage")?, "image")?)
}
fn binary(node: Node<'_, '_>) -> Result<Vec<u8>> {
    let encoded = node
        .text()
        .ok_or(Error::Literature)?
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect::<Vec<_>>();
    if encoded.len() > 23 << 20 {
        return Err(Error::Literature);
    }
    BASE64_STANDARD
        .decode(&encoded)
        .or_else(|_| BASE64_STANDARD_NO_PAD.decode(&encoded))
        .map_err(|_| Error::Literature)
}
fn year(root: Node<'_, '_>) -> Option<u16> {
    let description = child(root, "description")?;
    let value = child(description, "publish-info")
        .and_then(|p| child(p, "year"))
        .and_then(|y| y.text())
        .or_else(|| {
            let date = child(child(description, "title-info")?, "date")?;
            date.attribute("value").or_else(|| date.text())
        })?;
    value.trim().get(..4)?.parse().ok().filter(|y| *y > 0)
}
pub(super) fn publication_year(data: &[u8]) -> Option<u16> {
    let text = decode(data).ok()?;
    year(parse(&text).ok()?.root_element())
}
pub(super) fn cover(data: &[u8]) -> Result<Vec<u8>> {
    let text = decode(data)?;
    let doc = parse(&text)?;
    let root = doc.root_element();
    let id = cover_id(root).ok_or(Error::Literature)?;
    binary(
        root.children()
            .find(|n| n.has_tag_name("binary") && n.attribute("id") == Some(id))
            .ok_or(Error::Literature)?,
    )
}

#[derive(Default)]
struct Content<'a> {
    ids: HashMap<&'a str, u32>,
    images: HashMap<&'a str, String>,
    html: String,
    toc: String,
    headings: usize,
    readable: bool,
}
impl Content<'_> {
    fn render(&mut self, node: Node<'_, '_>, depth: usize, cancel: &AtomicBool) -> Result<()> {
        if depth > 64 || self.html.len() > 48 << 20 {
            return Err(Error::Literature);
        }
        if node.is_text() {
            let text = node.text().unwrap_or_default();
            self.readable |= !text.trim().is_empty();
            self.html.push_str(&escape(text));
            return Ok(());
        }
        if !node.is_element() {
            return Ok(());
        }
        check(cancel)?;
        let name = node.tag_name().name();
        let id = node.id().get();
        let attr = if node.attribute("id").is_some() || name == "title" {
            format!(" id=\"n{id}\"")
        } else {
            String::new()
        };
        let tag = match name {
            "title" => {
                let text = label(node);
                if !text.is_empty() {
                    self.headings += 1;
                    if self.headings > 10000 {
                        return Err(Error::TooManyHeadings);
                    }
                    self.toc.push_str(&format!(
                        "<li><a href=\"text.xhtml#n{id}\">{}</a></li>",
                        escape(&text.chars().take(240).collect::<String>())
                    ));
                }
                "header"
            }
            "section" => "section",
            "body" | "poem" | "stanza" => "div",
            "p" | "v" | "text-author" | "date" => "p",
            "subtitle" => "h3",
            "emphasis" => "em",
            "strong" | "code" | "sup" | "sub" | "table" | "tr" | "td" | "th" => name,
            "strikethrough" => "s",
            "cite" | "epigraph" => "blockquote",
            "empty-line" => {
                self.html.push_str("<br/>");
                return Ok(());
            }
            "image" => {
                if let Some(path) = target(node).and_then(|key| self.images.get(key)) {
                    self.readable = true;
                    let alt = escape(node.attribute("alt").unwrap_or("")).replace('"', "&quot;");
                    self.html
                        .push_str(&format!("<img{attr} src=\"{path}\" alt=\"{alt}\"/>"));
                }
                return Ok(());
            }
            "a" => "a",
            _ => "span",
        };
        let role = if name == "title" {
            " role=\"heading\" aria-level=\"2\""
        } else {
            ""
        };
        let href = if name == "a"
            && let Some(to) = target(node).and_then(|s| self.ids.get(s))
        {
            format!(" href=\"#n{to}\"")
        } else {
            String::new()
        };
        self.html.push_str(&format!("<{tag}{attr}{role}{href}>"));
        for c in node.children() {
            self.render(c, depth + 1, cancel)?
        }
        self.html.push_str(&format!("</{tag}>"));
        Ok(())
    }
}

pub(super) fn epub(data: &[u8], cancel: &AtomicBool, modified: &str) -> Result<Vec<u8>> {
    let text = decode(data)?;
    let doc = parse(&text)?;
    let root = doc.root_element();
    let info = child(root, "description")
        .and_then(|n| child(n, "title-info"))
        .ok_or(Error::Literature)?;
    let title = escape(&label(child(info, "book-title").ok_or(Error::Literature)?));
    if title.is_empty() {
        return Err(Error::Literature);
    }
    let lang = child(info, "lang")
        .and_then(|n| n.text())
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 35
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
        .unwrap_or("und");
    let mut creators = String::new();
    for author in info.children().filter(|n| n.has_tag_name("author")) {
        let mut name = ["first-name", "middle-name", "last-name"]
            .iter()
            .filter_map(|s| child(author, s))
            .map(label)
            .collect::<Vec<_>>()
            .join(" ");
        if name.trim().is_empty() {
            name = child(author, "nickname").map(label).unwrap_or_default()
        }
        if !name.is_empty() {
            creators.push_str(&format!("<dc:creator>{}</dc:creator>", escape(&name)))
        }
    }
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let compressed = stored.compression_method(CompressionMethod::Deflated);
    zip.start_file("mimetype", stored)?;
    zip.write_all(b"application/epub+zip")?;
    zip.start_file("META-INF/container.xml", compressed)?;
    zip.write_all(br#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#)?;
    let mut content = Content::default();
    let mut items = String::new();
    let cover = cover_id(root);
    for node in root.children().filter(|n| n.has_tag_name("binary")) {
        check(cancel)?;
        let Some(key) = node.attribute("id") else {
            continue;
        };
        if content.images.len() >= 9995 || content.images.contains_key(key) {
            return Err(Error::Literature);
        }
        let data = binary(node)?;
        let (ext, mime) = match image::guess_format(&data) {
            Ok(image::ImageFormat::Jpeg) => ("jpg", "image/jpeg"),
            Ok(image::ImageFormat::Png) => ("png", "image/png"),
            Ok(image::ImageFormat::Gif) => ("gif", "image/gif"),
            Ok(image::ImageFormat::WebP) => ("webp", "image/webp"),
            _ => continue,
        };
        let index = content.images.len();
        let path = format!("image{index}.{ext}");
        let prop = if Some(key) == cover {
            " properties=\"cover-image\""
        } else {
            ""
        };
        items.push_str(&format!(
            r#"<item id="img{index}" href="{path}" media-type="{mime}"{prop}/>"#
        ));
        zip.start_file(&path, stored)?;
        zip.write_all(&data)?;
        content.images.insert(key, path);
    }
    for body in root.children().filter(|n| n.has_tag_name("body")) {
        for node in body.descendants() {
            if let Some(id) = node.attribute("id") {
                content.ids.insert(id, node.id().get());
            }
        }
    }
    for body in root.children().filter(|n| n.has_tag_name("body")) {
        content.render(body, 0, cancel)?;
    }
    if !content.readable || content.html.len() > 48 << 20 {
        return Err(Error::Literature);
    }
    if content.toc.is_empty() {
        content.toc = format!(r#"<li><a href="text.xhtml">{title}</a></li>"#)
    }
    let date = year(root)
        .map(|v| format!("<dc:date>{v:04}</dc:date>"))
        .unwrap_or_default();
    let uid = uuid::Uuid::new_v4();
    zip.start_file("book.opf", compressed)?;
    write!(
        zip,
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">urn:uuid:{uid}</dc:identifier>
<dc:title>{title}</dc:title>{creators}{date}<dc:language>{lang}</dc:language>
<meta property="dcterms:modified">{modified}</meta></metadata><manifest>
<item id="nav" properties="nav" href="nav.xhtml" media-type="application/xhtml+xml"/>
<item id="body" href="text.xhtml" media-type="application/xhtml+xml"/>{items}</manifest>
<spine><itemref idref="body"/></spine></package>"#
    )?;
    let head = format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" lang="{lang}"><head><title>{title}</title>"#
    );
    zip.start_file("nav.xhtml", compressed)?;
    write!(
        zip,
        r#"{head}</head><body><nav epub:type="toc"><ol>{}</ol></nav></body></html>"#,
        content.toc
    )?;
    zip.start_file("text.xhtml", compressed)?;
    write!(
        zip,
        r#"{head}<style>header{{font-size:1.4em;font-weight:bold}}img{{max-width:100%;height:auto}}</style></head><body>{}</body></html>"#,
        content.html
    )?;
    Ok(zip.finish()?.into_inner())
}
