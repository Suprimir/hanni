//! Parse as HTML5, then emit a small passive XHTML vocabulary.
//! No author CSS, event attributes, remote or adjacent files are loaded.
use super::{Document, Result, escape};
use base64::prelude::*;
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use std::collections::HashMap;

pub(super) fn parse(bytes: &[u8]) -> Result<Document> {
    if bytes.len() > 16 << 20 {
        return Err("HTML limit".into());
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_ascii_lowercase();
    let (encoding, skip) = encoding_rs::Encoding::for_bom(bytes).unwrap_or_else(|| {
        let label = head.split_once("charset=").and_then(|(_, v)| {
            v.trim_start_matches(['"', '\'', ' '])
                .split(['"', '\'', ' ', ';', '>', '/'])
                .next()
        });
        (
            label
                .and_then(|s| encoding_rs::Encoding::for_label(s.as_bytes()))
                .unwrap_or(encoding_rs::UTF_8),
            0,
        )
    });
    let text = encoding
        .decode_without_bom_handling_and_without_replacement(&bytes[skip..])
        .ok_or("HTML encoding")?;
    if text.contains('\0') || !text.contains('<') || !text.contains('>') {
        return Err("invalid HTML".into());
    }
    let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(text.as_ref());
    let mut page = Html::default();
    page.render(&dom.document, 0, false)?;
    Ok(page.doc)
}

#[derive(Default)]
struct Html {
    doc: Document,
    ids: HashMap<String, usize>,
    nodes: usize,
}
impl Html {
    fn id(&mut self, key: &str) -> String {
        let next = self.ids.len();
        format!("ref{}", self.ids.entry(key.to_owned()).or_insert(next))
    }
    fn render(&mut self, n: &Handle, depth: usize, inside: bool) -> Result<()> {
        self.nodes += 1;
        if depth > 96 || self.nodes > 400000 || self.doc.body.len() > 32 << 20 {
            return Err("HTML structure limit".into());
        }
        let mut inside = inside;
        let mut close = None;
        match &n.data {
            NodeData::Text { contents } if inside => {
                self.doc.body.push_str(&escape(&contents.borrow()))
            }
            NodeData::Element { name, attrs, .. } => {
                let tag = name.local.as_ref();
                let attrs = attrs.borrow();
                let attr = |key: &str| {
                    attrs
                        .iter()
                        .find(|a| &*a.name.local == key)
                        .map(|a| a.value.as_ref())
                };
                if attr("hidden").is_some() {
                    return Ok(());
                }
                match tag {
                    "script" | "style" | "iframe" | "object" | "embed" | "svg" | "canvas"
                    | "noscript" | "template" | "audio" | "video" | "input" | "textarea"
                    | "button" | "select" => return Ok(()),
                    "html" => self.doc.lang = attr("lang").unwrap_or_default().into(),
                    "body" => inside = true,
                    "title" if !inside => {
                        for c in n.children.borrow().iter() {
                            if let NodeData::Text { contents } = &c.data {
                                self.doc.title.push_str(&contents.borrow());
                            }
                        }
                    }
                    "meta" if attr("name").is_some_and(|s| s.eq_ignore_ascii_case("author")) => {
                        self.doc.author = attr("content").unwrap_or_default().into()
                    }
                    "img" if inside => {
                        let alt = escape(attr("alt").unwrap_or_default());
                        let src = attr("src").unwrap_or_default();
                        if let Some((kind, raw)) = src.split_once(',')
                            && kind.to_ascii_lowercase().starts_with("data:image/")
                            && kind.to_ascii_lowercase().ends_with(";base64")
                            && let Ok(data) = BASE64_STANDARD
                                .decode(raw.split_ascii_whitespace().collect::<String>())
                            && let Some(path) = self.doc.picture(data)?
                        {
                            self.doc
                                .body
                                .push_str(&format!("<img src=\"{path}\" alt=\"{alt}\"/>"));
                        } else {
                            self.doc.body.push_str(&alt);
                        }
                    }
                    "br" | "hr" if inside => self.doc.body.push_str(&format!("<{tag}/>")),
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "main" | "article" | "section"
                    | "header" | "footer" | "div" | "p" | "blockquote" | "pre" | "code"
                    | "span" | "strong" | "b" | "em" | "i" | "u" | "s" | "sub" | "sup" | "a"
                    | "ol" | "ul" | "li" | "dl" | "dt" | "dd" | "table" | "caption" | "thead"
                    | "tbody" | "tfoot" | "tr" | "td" | "th" | "figure" | "figcaption"
                        if inside =>
                    {
                        let mut open = format!("<{tag}");
                        if let Some(key) =
                            attr("id").or_else(|| attr("name").filter(|_| tag == "a"))
                        {
                            open.push_str(&format!(" id=\"{}\"", self.id(key)))
                        }
                        if tag == "a"
                            && let Some(key) = attr("href").and_then(|v| v.strip_prefix('#'))
                        {
                            open.push_str(&format!(" href=\"#{}\"", self.id(key)))
                        }
                        if matches!(tag, "td" | "th") {
                            for key in ["rowspan", "colspan"] {
                                if let Some(value) = attr(key)
                                    .and_then(|v| v.parse::<u8>().ok())
                                    .filter(|n| *n > 0)
                                {
                                    open.push_str(&format!(" {key}=\"{value}\""))
                                }
                            }
                        }
                        open.push('>');
                        self.doc.body.push_str(&open);
                        close = Some(tag);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        for c in n.children.borrow().iter() {
            self.render(c, depth + 1, inside)?
        }
        if let Some(tag) = close {
            self.doc.body.push_str(&format!("</{tag}>"))
        }
        Ok(())
    }
}
