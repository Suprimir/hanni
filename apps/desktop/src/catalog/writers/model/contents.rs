//! The table of contents of an EPUB: its navigation document, or the NCX of older books.
use super::super::{Result, line};
use super::{MAX_ENTRY, Pkg, attr, dirname, percent, resolve};
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

const MAX_ENTRIES: usize = 10_000;
const MAX_LEVEL: u8 = 16;

/// An entry as the book has it.
pub struct Link {
    /// 1 for the main ones.
    pub level: u8,
    pub title: String,
    /// The file and the place in it. Some entries only group others.
    pub target: Option<(String, Option<String>)>,
}

pub(super) fn target(dir: &str, href: &str) -> Option<(String, Option<String>)> {
    let place = href.split_once('#').map(|(_, id)| percent(id));
    Some((resolve(dir, href)?, place.filter(|id| !id.is_empty())))
}

pub fn read(pkg: &mut Pkg, nav: Option<&str>, ncx: Option<&str>) -> Result<Vec<Link>> {
    let mut links = Vec::new();
    if let Some(path) = nav
        && let Some(text) = pkg.text(path, MAX_ENTRY)?
    {
        let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(text);
        let main = find(&dom.document, 0, &|n| {
            is(n, "nav")
                && ["epub:type", "role"]
                    .iter()
                    .filter_map(|name| value(n, name))
                    .any(|v| v.split_whitespace().any(|t| t == "toc" || t == "doc-toc"))
        });
        if let Some(main) = main.or_else(|| find(&dom.document, 0, &|n| is(n, "nav"))) {
            list(&main, dirname(path), 0, &mut links);
        }
    }
    if links.is_empty()
        && let Some(path) = ncx
        && let Some(text) = pkg.text(path, MAX_ENTRY)?
    {
        points(&text, dirname(path), &mut links);
    }
    Ok(links)
}

fn is(n: &Handle, tag: &str) -> bool {
    matches!(&n.data, NodeData::Element { name, .. } if &*name.local == tag)
}

fn value(n: &Handle, key: &str) -> Option<String> {
    match &n.data {
        NodeData::Element { attrs, .. } => attr(&attrs.borrow(), key),
        _ => None,
    }
}

fn find(n: &Handle, depth: usize, test: &dyn Fn(&Handle) -> bool) -> Option<Handle> {
    if test(n) {
        return Some(n.clone());
    }
    let children = n.children.borrow();
    children
        .iter()
        .take_while(|_| depth < 200)
        .find_map(|k| find(k, depth + 1, test))
}

fn text(n: &Handle, depth: usize, out: &mut String) {
    if let NodeData::Text { contents } = &n.data {
        out.push_str(&contents.borrow());
    }
    // The entries inside this one have their own titles.
    for k in n.children.borrow().iter().filter(|k| !is(k, "ol")) {
        if depth < 200 && out.len() < 4096 {
            text(k, depth + 1, out);
        }
    }
}

/// Reads the lists in `n`. Each `li` has a link or a title, and maybe another list.
fn list(n: &Handle, dir: &str, level: u8, out: &mut Vec<Link>) {
    for k in n.children.borrow().iter() {
        if out.len() >= MAX_ENTRIES || level > MAX_LEVEL {
            return;
        }
        if is(k, "ol") {
            list(k, dir, level + 1, out);
        } else if is(k, "li") {
            let mut title = String::new();
            text(k, 0, &mut title);
            let link = find(k, 0, &|n| is(n, "a") || is(n, "ol")).filter(|n| is(n, "a"));
            out.push(Link {
                level,
                title: line(&title),
                target: link
                    .and_then(|a| value(&a, "href"))
                    .and_then(|href| target(dir, &href)),
            });
            list(k, dir, level, out);
        }
    }
}

fn points(text: &str, dir: &str, out: &mut Vec<Link>) {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let Ok(doc) = roxmltree::Document::parse_with_options(text, options) else {
        return;
    };
    let point = |n: &roxmltree::Node| n.tag_name().name() == "navPoint";
    for n in doc.descendants().filter(point).take(MAX_ENTRIES) {
        let level = n.ancestors().filter(point).take(MAX_LEVEL.into()).count();
        let child = |name| n.children().find(|k| k.tag_name().name() == name);
        let title = child("navLabel")
            .into_iter()
            .flat_map(|l| l.descendants())
            .filter(|d| d.is_text())
            .filter_map(|d| d.text())
            .collect::<String>();
        out.push(Link {
            level: level as u8,
            title: line(&title),
            target: child("content")
                .and_then(|c| c.attribute("src"))
                .and_then(|href| target(dir, href)),
        });
    }
}
