//! XHTML helpers over roxmltree. Documents are never re-serialised: callers
//! collect byte-range splices and apply them to the original source.
use super::{Error, Result};
use roxmltree::{Document, Node, ParsingOptions};

pub(super) const OPS: &str = "http://www.idpf.org/2007/ops";

pub(super) fn parse(src: &str) -> Result<Document<'_>> {
    Document::parse_with_options(
        src,
        ParsingOptions {
            allow_dtd: true,
            nodes_limit: 2_000_000,
            ..Default::default()
        },
    )
    .map_err(|_| Error::Reader)
}
pub(super) fn name<'a>(n: Node<'a, '_>) -> &'a str {
    n.tag_name().name()
}
pub(super) fn block(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "li"
            | "ul"
            | "ol"
            | "blockquote"
            | "td"
            | "th"
            | "tr"
            | "table"
            | "section"
            | "article"
            | "aside"
            | "body"
            | "dd"
            | "dt"
            | "dl"
            | "figure"
            | "figcaption"
            | "header"
            | "footer"
            | "nav"
            | "pre"
            | "hr"
            | "br"
    )
}
/// Elements whose text must stay exactly as authored.
pub(super) fn verbatim(tag: &str) -> bool {
    matches!(
        tag,
        "pre" | "code" | "kbd" | "samp" | "script" | "style" | "svg" | "math" | "textarea" | "head"
    )
}
pub(super) fn heading_level(tag: &str) -> Option<u8> {
    match tag.as_bytes() {
        [b'h', d @ b'1'..=b'6'] => Some(d - b'0'),
        _ => None,
    }
}
pub(super) fn epub_type<'a>(n: Node<'a, '_>) -> &'a str {
    n.attributes()
        .find(|a| a.name() == "type" && a.namespace() == Some(OPS))
        .map_or("", |a| a.value())
}
/// Notes, page markers and navigation are never removed or rebuilt.
pub(super) fn protected(n: Node) -> bool {
    n.ancestors().any(|a| {
        a.is_element() && {
            let t = epub_type(a);
            matches!(name(a), "aside" | "nav")
                || [
                    "note",
                    "pagebreak",
                    "toc",
                    "landmarks",
                    "page-list",
                    "footnote",
                    "endnote",
                    "noteref",
                ]
                .iter()
                .any(|k| t.contains(k))
                || a.attribute("role").is_some_and(|r| {
                    r.contains("doc-") && !r.contains("chapter") && !r.contains("part")
                })
        }
    })
}
pub(super) fn in_body(n: Node) -> bool {
    n.ancestors().any(|a| a.is_element() && name(a) == "body")
}
/// The only child is a non-empty text node.
pub(super) fn lone_text<'a>(n: Node<'a, 'a>) -> Option<&'a str> {
    let mut kids = n.children();
    let first = kids.next()?;
    (kids.next().is_none() && first.is_text())
        .then(|| first.text().unwrap_or_default())
        .filter(|t| !t.trim().is_empty())
}
/// Visible text, with line breaks as spaces and image alt text as fallback.
pub(super) fn label_of(n: Node) -> String {
    let mut s = String::new();
    for d in n.descendants() {
        if d.is_text() {
            s.push_str(d.text().unwrap_or_default());
        } else if d.is_element() && name(d) == "br" {
            s.push(' ');
        }
    }
    if s.trim().is_empty() {
        s = n
            .descendants()
            .filter(|d| d.is_element() && name(*d) == "img")
            .filter_map(|d| d.attribute("alt"))
            .collect::<Vec<_>>()
            .join(" ");
    }
    super::outline::label(&s)
}
pub(super) fn escape_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
