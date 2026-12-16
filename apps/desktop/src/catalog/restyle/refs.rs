//! Container paths and reference rewriting for markup and CSS.
use std::collections::HashMap;

/// Redirect table keyed by the original container path: `Some` moves the resource, `None` removes it.
pub(super) type Redirects = HashMap<String, Option<String>>;

pub(super) fn dir_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..=i])
}

pub(super) fn extension(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or("");
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Splits `#fragment` or `?query` from a reference.
pub(super) fn split_suffix(raw: &str) -> (&str, &str) {
    match raw.find(['#', '?']) {
        Some(i) => raw.split_at(i),
        None => (raw, ""),
    }
}

fn decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = raw.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub(super) fn encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Resolves a local reference against a container directory. Remote, fragment-only
/// and escaping references yield `None`.
pub(super) fn resolve(base_dir: &str, raw: &str) -> Option<String> {
    let (path, _) = split_suffix(raw.trim());
    if path.is_empty() || path.starts_with("//") {
        return None;
    }
    if let Some(colon) = path.find(':')
        && !path[..colon].contains('/')
    {
        return None;
    }
    let decoded = decode(path)?;
    let joined = match decoded.strip_prefix('/') {
        Some(rooted) => rooted.to_string(),
        None => format!("{base_dir}{decoded}"),
    };
    normalize(&joined)
}

pub(super) fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

pub(super) fn relative(from_dir: &str, to: &str) -> String {
    let from: Vec<&str> = from_dir.split('/').filter(|p| !p.is_empty()).collect();
    let target: Vec<&str> = to.split('/').collect();
    let mut common = 0;
    while common < from.len() && common + 1 < target.len() && from[common] == target[common] {
        common += 1;
    }
    let mut out = "../".repeat(from.len() - common);
    out.push_str(&target[common..].join("/"));
    out
}

pub(super) fn is_text_document(path: &str) -> bool {
    matches!(
        extension(path).as_str(),
        "xhtml" | "html" | "htm" | "xml" | "svg" | "css" | "ncx" | "opf"
    )
}

struct Tag {
    start: usize,
    end: usize,
}

fn tags(text: &str) -> Vec<Tag> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if text[i..].starts_with("<!--") {
            i = text[i + 4..]
                .find("-->")
                .map_or(bytes.len(), |p| i + 4 + p + 3);
            continue;
        }
        if text[i..].starts_with("<![CDATA[") {
            i = text[i..].find("]]>").map_or(bytes.len(), |p| i + p + 3);
            continue;
        }
        let next = bytes.get(i + 1).copied().unwrap_or(0);
        if !(next.is_ascii_alphabetic() || next == b'_') {
            i += 1;
            continue;
        }
        let mut quote = 0u8;
        let mut j = i + 1;
        while j < bytes.len() {
            let c = bytes[j];
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
            } else if c == b'"' || c == b'\'' {
                quote = c;
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        if j >= bytes.len() {
            break;
        }
        out.push(Tag {
            start: i,
            end: j + 1,
        });
        i = j + 1;
    }
    out
}

struct Attr {
    name: String,
    value: std::ops::Range<usize>,
}

fn attributes(tag: &str) -> (String, Vec<Attr>) {
    let bytes = tag.as_bytes();
    let mut i = 1;
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' && bytes[i] != b'/'
    {
        i += 1;
    }
    let name = tag[1..i]
        .rsplit(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut attrs = Vec::new();
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'>' {
            break;
        }
        let s = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'=' | b'>' | b'/')
        {
            i += 1;
        }
        let attr = tag[s..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                let vs = i + 1;
                let ve = tag[vs..].find(q as char).map_or(bytes.len(), |p| vs + p);
                attrs.push(Attr {
                    name: attr,
                    value: vs..ve,
                });
                i = (ve + 1).min(bytes.len());
            } else {
                let vs = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                attrs.push(Attr {
                    name: attr,
                    value: vs..i,
                });
            }
        } else if i == s {
            i += 1;
        }
    }
    (name, attrs)
}

fn target(base_dir: &str, raw: &str, map: &Redirects) -> Option<Option<String>> {
    let path = resolve(base_dir, raw)?;
    map.get(&path).cloned()
}

fn replacement(base_dir: &str, raw: &str, new: &str) -> String {
    let (_, suffix) = split_suffix(raw.trim());
    format!("{}{}", encode(&relative(base_dir, new)), suffix)
}

const REFERENCE_ATTRIBUTES: [&str; 6] = ["src", "href", "xlink:href", "poster", "data", "longdesc"];

/// Rewrites references in a markup or CSS document. `doc_dir` is the directory of
/// the document. Returns `None` when nothing changed.
pub(super) fn rewrite(text: &str, doc_dir: &str, map: &Redirects, css: bool) -> Option<String> {
    if map.is_empty() {
        return None;
    }
    let mut out = text.to_string();
    if !css {
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        for tag in tags(text) {
            let slice = &text[tag.start..tag.end];
            let (name, attrs) = attributes(slice);
            let image_tag = matches!(name.as_str(), "img" | "image");
            let mut removed = false;
            let mut local = Vec::new();
            for attr in attrs {
                if !REFERENCE_ATTRIBUTES.contains(&attr.name.as_str()) {
                    continue;
                }
                let raw = &slice[attr.value.clone()];
                match target(doc_dir, raw, map) {
                    Some(None) if image_tag => removed = true,
                    Some(Some(new)) => local.push((
                        tag.start + attr.value.start,
                        tag.start + attr.value.end,
                        replacement(doc_dir, raw, &new),
                    )),
                    _ => {}
                }
            }
            if removed {
                edits.push((tag.start, tag.end, String::new()));
            } else {
                edits.extend(local);
            }
        }
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        for (s, e, r) in edits {
            out.replace_range(s..e, &r);
        }
    }
    let rewritten = urls(&out, doc_dir, map);
    let result = rewritten.unwrap_or(out);
    (result != text).then_some(result)
}

fn urls(text: &str, doc_dir: &str, map: &Redirects) -> Option<String> {
    if !text.contains("url(") {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    let mut changed = false;
    while let Some(found) = lower[at..].find("url(") {
        let open = at + found + 4;
        let Some(close) = text[open..].find(')') else {
            break;
        };
        let close = open + close;
        out.push_str(&text[at..open]);
        let inner = &text[open..close];
        let trimmed = inner.trim();
        let (quote, raw) = match trimmed.chars().next() {
            Some(q @ ('"' | '\'')) if trimmed.len() >= 2 && trimmed.ends_with(q) => {
                (Some(q), &trimmed[1..trimmed.len() - 1])
            }
            _ => (None, trimmed),
        };
        match target(doc_dir, raw, map) {
            Some(Some(new)) => {
                let value = replacement(doc_dir, raw, &new);
                match quote {
                    Some(q) => out.push_str(&format!("{q}{value}{q}")),
                    None => out.push_str(&value),
                }
                changed = true;
            }
            Some(None) => {
                out.truncate(out.len() - 4);
                out.push_str("none");
                changed = true;
                at = close + 1;
                continue;
            }
            None => out.push_str(inner),
        }
        out.push(')');
        at = close + 1;
    }
    out.push_str(&text[at..]);
    changed.then_some(out)
}
