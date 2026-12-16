//! HTML5 walker shared by HTML files and EPUB content documents.
use super::{
    Report, Result,
    text::{check_text, decode_as, valid_image},
};
use crate::catalog::Error;
use base64::prelude::*;
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Page {
    pub text: String,
    pub title: String,
    pub lang: String,
    pub ids: HashSet<String>,
    pub links: Vec<String>,
    pub images: Vec<String>,
    pub styles: Vec<String>,
    pub headings: Vec<(u8, String)>,
    /// Images, SVG, audio, video and objects: content without text.
    pub media: usize,
    pub spans: usize,
    pub scripts: usize,
    pub charset: bool,
    nodes: usize,
}

fn push_text(buf: &mut String, text: &str) {
    for c in text.chars() {
        if c.is_whitespace() {
            if !buf.is_empty() && !buf.ends_with([' ', '\n']) {
                buf.push(' ');
            }
        } else {
            buf.push(c);
        }
    }
}
fn newline(buf: &mut String) {
    while buf.ends_with(' ') {
        buf.pop();
    }
    if !buf.is_empty() && !buf.ends_with('\n') {
        buf.push('\n');
    }
}

pub(super) fn parse(text: &str) -> Page {
    let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(text);
    let mut page = Page::default();
    walk(&mut page, &dom.document, 0, false, false);
    let lines: Vec<&str> = page
        .text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    page.text = lines.join("\n");
    page
}

fn element_text(n: &Handle, out: &mut String) {
    for c in n.children.borrow().iter() {
        match &c.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            _ => element_text(c, out),
        }
    }
}

fn walk(page: &mut Page, n: &Handle, depth: usize, head: bool, skip: bool) {
    page.nodes += 1;
    if depth > 256 || page.nodes > 2_000_000 {
        return;
    }
    match &n.data {
        NodeData::Text { contents } if !head && !skip => {
            let text = contents.borrow();
            push_text(&mut page.text, &text);
        }
        NodeData::Element { name, attrs, .. } => {
            let tag = name.local.as_ref();
            let attrs = attrs.borrow();
            let attr = |key: &str| {
                attrs
                    .iter()
                    .find(|a| &*a.name.local == key)
                    .map(|a| a.value.to_string())
            };
            if let Some(id) = attr("id") {
                page.ids.insert(id);
            }
            if tag == "a"
                && let Some(id) = attr("name")
            {
                page.ids.insert(id);
            }
            if let Some(class) = attr("class") {
                page.spans += class
                    .split_whitespace()
                    .filter(|c| *c == "koboSpan")
                    .count();
            }
            if tag == "span" && attr("id").is_some_and(|id| id.starts_with("kobo.")) {
                page.spans += 1;
            }
            let mut head = head;
            let mut skip = skip;
            match tag {
                "html" => {
                    page.lang = attr("lang")
                        .or_else(|| attr("xml:lang"))
                        .unwrap_or_default()
                }
                "head" => head = true,
                "title" if page.title.is_empty() => {
                    let mut t = String::new();
                    element_text(n, &mut t);
                    page.title = t.split_whitespace().collect::<Vec<_>>().join(" ");
                }
                "meta" => {
                    if attr("charset").is_some()
                        || attr("http-equiv")
                            .is_some_and(|v| v.eq_ignore_ascii_case("content-type"))
                    {
                        page.charset = true;
                    }
                }
                "link" => {
                    if let Some(href) = attr("href")
                        && attr("rel").is_some_and(|r| r.to_lowercase().contains("stylesheet"))
                    {
                        page.styles.push(href);
                    }
                }
                "script" => {
                    page.scripts += 1;
                    skip = true;
                }
                "style" | "template" | "noscript" => skip = true,
                "img" => {
                    page.media += 1;
                    if let Some(src) = attr("src") {
                        page.images.push(src);
                    } else {
                        page.images.push(String::new());
                    }
                }
                "image" => {
                    page.media += 1;
                    if let Some(src) = attr("href") {
                        page.images.push(src);
                    }
                }
                "svg" | "video" | "audio" | "object" | "canvas" | "embed" | "iframe" => {
                    page.media += 1;
                }
                "a" => {
                    if let Some(href) = attr("href") {
                        page.links.push(href);
                    }
                }
                _ => {}
            }
            let level = match tag {
                "h1" => 1,
                "h2" => 2,
                "h3" => 3,
                "h4" => 4,
                "h5" => 5,
                "h6" => 6,
                _ => 0,
            };
            if level > 0 && !head && !skip {
                let mut t = String::new();
                element_text(n, &mut t);
                page.headings
                    .push((level, t.split_whitespace().collect::<Vec<_>>().join(" ")));
            }
            let block = !head
                && !skip
                && matches!(
                    tag,
                    "p" | "div"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "li"
                        | "tr"
                        | "br"
                        | "section"
                        | "article"
                        | "blockquote"
                        | "pre"
                        | "ul"
                        | "ol"
                        | "table"
                        | "hr"
                        | "dt"
                        | "dd"
                        | "figure"
                        | "figcaption"
                        | "header"
                        | "footer"
                        | "body"
                        | "aside"
                        | "main"
                        | "nav"
                        | "caption"
                );
            if block {
                newline(&mut page.text);
            }
            for child in n.children.borrow().iter() {
                walk(page, child, depth + 1, head, skip);
            }
            if block {
                newline(&mut page.text);
            }
        }
        _ => {
            for child in n.children.borrow().iter() {
                walk(page, child, depth + 1, head, skip);
            }
        }
    }
}

/// Bytes of a `data:` URI, or `None` when it is not valid base64.
pub(super) fn data_uri(src: &str) -> Option<Vec<u8>> {
    let (kind, raw) = src.split_once(',')?;
    if !kind.to_ascii_lowercase().ends_with(";base64") {
        return None;
    }
    BASE64_STANDARD
        .decode(raw.split_ascii_whitespace().collect::<String>())
        .ok()
}

pub(super) fn html(data: &[u8]) -> Result<Report> {
    let mut report = Report::default();
    let head = String::from_utf8_lossy(&data[..data.len().min(2048)]).to_ascii_lowercase();
    let declared = head
        .split_once("charset=")
        .and_then(|(_, v)| {
            v.trim_start_matches(['"', '\'', ' '])
                .split(['"', '\'', ' ', ';', '>', '/'])
                .next()
                .map(str::to_owned)
        })
        .and_then(|l| encoding_rs::Encoding::for_label(l.as_bytes()));
    let text = decode_as(
        data,
        "The HTML",
        &mut report,
        declared.unwrap_or(encoding_rs::UTF_8),
    );
    if text.contains('\0') || !text.contains('<') || !text.contains('>') {
        return Err(Error::Document);
    }
    check_text(&mut report, "The HTML", &text);
    let page = parse(&text);
    report.title = page.title.clone();
    if report.title.is_empty() {
        report.warn("The page has no <title>.");
    }
    if page.lang.is_empty() {
        report.warn("The <html> element has no lang attribute.");
    }
    if declared.is_none() && !page.charset && !text.is_ascii() {
        report.warn("The page declares no character set, so another reader may misread accents.");
    }
    if page.scripts > 0 {
        report.warn(format!(
            "The page contains {} script element(s), which readers ignore.",
            page.scripts
        ));
    }
    let h1 = page.headings.iter().filter(|h| h.0 == 1).count();
    report.chapters = if h1 > 0 {
        h1
    } else {
        page.headings.iter().filter(|h| h.0 == 2).count()
    };
    let mut linked = 0;
    for src in &page.images {
        report.images += 1;
        if src.is_empty() {
            report.warn("An image has no src attribute.");
        } else if src.to_ascii_lowercase().starts_with("data:") {
            match data_uri(src) {
                Some(bytes) if valid_image(&bytes) => {}
                _ => report.warn("An embedded image is empty or corrupt."),
            }
        } else {
            linked += 1;
        }
    }
    if linked > 0 {
        report.warn(format!(
            "{linked} image(s) are linked, not embedded, and will be missing when the file moves."
        ));
    }
    for link in &page.links {
        if let Some(id) = link.strip_prefix('#')
            && !id.is_empty()
            && !page.ids.contains(id)
        {
            report.warn(format!("The link #{id} points to a missing anchor."));
        }
    }
    report.add_text(&page.text);
    if report.words == 0 && page.media == 0 {
        report.warn("The page has no readable content.");
    }
    if report.chapters == 0 && (report.words > 0 || page.media > 0) {
        report.chapters = 1;
    }
    Ok(report)
}
