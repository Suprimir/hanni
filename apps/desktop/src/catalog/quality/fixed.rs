//! PDF, CBZ and CBR validation. Fixed layouts have no reflowable text here:
//! `chapters` is the page count and `words` stays zero.
use super::{
    Report, Result,
    epub::Pack,
    text::{check_text, decode, valid_image},
};
use crate::catalog::Error;

fn find(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let first = *needle.first()?;
    let mut i = from;
    while i + needle.len() <= data.len() {
        let at = data[i..].iter().position(|b| *b == first)? + i;
        if data.get(at..at + needle.len()) == Some(needle) {
            return Some(at);
        }
        i = at + 1;
    }
    None
}

fn skip_space(data: &[u8], mut i: usize) -> usize {
    while data.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
        i += 1;
    }
    i
}

/// Count `/Key /Name` pairs where Name is not followed by a name character.
fn count_names(data: &[u8], key: &[u8], name: &[u8], exact: bool) -> usize {
    let (mut n, mut from) = (0, 0);
    while let Some(at) = find(data, key, from) {
        from = at + key.len();
        let v = skip_space(data, from);
        if data.get(v..v + name.len()) == Some(name)
            && (!exact
                || !data
                    .get(v + name.len())
                    .is_some_and(|b| b.is_ascii_alphanumeric()))
        {
            n += 1;
        }
    }
    n
}

fn pdf_string(data: &[u8], at: usize) -> Option<String> {
    let at = skip_space(data, at);
    let bytes = match data.get(at)? {
        b'(' => {
            let (mut out, mut depth, mut i) = (Vec::new(), 1, at + 1);
            while let Some(&c) = data.get(i) {
                i += 1;
                match c {
                    b'\\' => {
                        let n = *data.get(i)?;
                        i += 1;
                        out.push(match n {
                            b'n' => b'\n',
                            b'r' => b'\r',
                            b't' => b'\t',
                            other => other,
                        });
                    }
                    b'(' => {
                        depth += 1;
                        out.push(c)
                    }
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                        out.push(c)
                    }
                    _ => out.push(c),
                }
                if out.len() > 4096 {
                    return None;
                }
            }
            out
        }
        b'<' => {
            let end = find(data, b">", at)?;
            let hex: Vec<u8> = data[at + 1..end]
                .iter()
                .copied()
                .filter(|b| !b.is_ascii_whitespace())
                .collect();
            hex.chunks(2)
                .filter_map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
                .collect()
        }
        _ => return None,
    };
    Some(if bytes.starts_with(&[0xFE, 0xFF]) {
        encoding_rs::UTF_16BE.decode(&bytes[2..]).0.into_owned()
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(&bytes[3..]).into_owned()
    } else {
        encoding_rs::WINDOWS_1252.decode(&bytes).0.into_owned()
    })
}

pub(super) fn pdf(data: &[u8]) -> Result<Report> {
    if find(&data[..data.len().min(1024)], b"%PDF-", 0).is_none() {
        return Err(Error::Pdf);
    }
    let mut r = Report::default();
    let tail = &data[data.len().saturating_sub(2048)..];
    if find(tail, b"%%EOF", 0).is_none() {
        r.warn("The PDF is truncated: the %%EOF marker is missing.");
    } else if find(tail, b"startxref", 0).is_none() {
        r.warn("The PDF has no cross-reference pointer (startxref) and may need repair.");
    }
    if find(data, b"/Encrypt", 0).is_some() {
        r.warn("The PDF is encrypted, so its content cannot be verified.");
    }
    let mut pages = count_names(data, b"/Type", b"/Page", true);
    if pages == 0 && find(data, b"/ObjStm", 0).is_some() {
        // Page objects are inside compressed object streams: use the tree root.
        let mut from = 0;
        while let Some(at) = find(data, b"/Count", from) {
            from = at + 6;
            let s = skip_space(data, from);
            let digits: String = data[s..data.len().min(s + 9)]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .map(|b| *b as char)
                .collect();
            pages = pages.max(digits.parse().unwrap_or(0));
        }
    }
    if pages == 0 {
        r.warn("No pages were found in the PDF.");
    }
    r.chapters = pages;
    r.images = count_names(data, b"/Subtype", b"/Image", true);
    let mut from = 0;
    while let Some(at) = find(data, b"/Title", from) {
        from = at + 6;
        let window = &data[at.saturating_sub(600)..data.len().min(at + 600)];
        let info = [&b"/Producer"[..], b"/Author", b"/CreationDate", b"/Creator"]
            .iter()
            .any(|k| find(window, k, 0).is_some());
        if info && let Some(t) = pdf_string(data, from) {
            check_text(&mut r, "The PDF title", &t);
            r.title = t.trim().to_owned();
            break;
        }
    }
    if r.title.is_empty() {
        r.warn("The PDF has no document title in its information dictionary.");
    }
    Ok(r)
}

fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let num = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        s.push(c);
                    }
                    s.trim_start_matches('0').to_owned()
                };
                let (u, v) = (num(&mut x), num(&mut y));
                let o = u.len().cmp(&v.len()).then(u.cmp(&v));
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            (Some(p), Some(q)) => {
                let o = p.to_lowercase().cmp(q.to_lowercase());
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

pub(super) fn cbz(data: &[u8]) -> Result<Report> {
    let mut pack =
        Pack::bounded(data, crate::catalog::fixed::MAX_CBZ_UNPACKED, 15_000).ok_or(Error::Comic)?;
    let mut r = Report::default();
    let mut pages = Vec::new();
    let mut other = 0;
    let mut info = None;
    for name in pack.names() {
        let lower = name.to_lowercase();
        let file = lower.rsplit('/').next().unwrap_or_default();
        if name.contains("..") || name.starts_with('/') {
            r.warn(format!("The entry {name} has an unsafe path."));
        }
        if lower.starts_with("__macosx/") || file == ".ds_store" || file == "thumbs.db" {
            continue;
        }
        if file == "comicinfo.xml" {
            info = Some(name);
        } else if ["jpg", "jpeg", "png", "webp", "gif"]
            .iter()
            .any(|e| lower.ends_with(&format!(".{e}")))
        {
            pages.push(name);
        } else {
            other += 1;
        }
    }
    if other > 0 {
        r.warn(format!(
            "The archive has {other} file(s) that are not pages."
        ));
    }
    let mut sorted = pages.clone();
    sorted.sort_by(|a, b| natural(a, b));
    if sorted != pages {
        // `names()` is lexicographic: a different natural order means unpadded numbers.
        r.warn("Page names are not zero-padded, so some readers will show pages out of order.");
    }
    let mut budget = 192u64 << 20;
    for name in &sorted {
        match pack.read(name) {
            Some(bytes) => {
                budget = budget.saturating_sub(bytes.len() as u64);
                if !valid_image(&bytes) {
                    r.warn(format!("The page {name} is empty or corrupt."));
                }
            }
            None => r.warn(format!(
                "The page {name} cannot be read (damaged, encrypted or too large)."
            )),
        }
        if budget == 0 {
            r.warn("Page checks stopped at the size budget.");
            break;
        }
    }
    r.chapters = sorted.len();
    r.images = sorted.len();
    if sorted.is_empty() {
        r.warn("The archive has no JPEG, PNG, WebP or GIF pages.");
    }
    match info.and_then(|n| pack.read(&n)) {
        Some(bytes) => {
            let text = decode(&bytes, "ComicInfo.xml", &mut r);
            match roxmltree::Document::parse(&text) {
                Ok(doc) => {
                    let get = |tag: &str| {
                        doc.descendants()
                            .find(|n| n.is_element() && n.tag_name().name() == tag)
                            .and_then(|n| n.text())
                            .map(|t| t.trim().to_owned())
                            .filter(|t| !t.is_empty())
                    };
                    r.title = get("Title").or_else(|| get("Series")).unwrap_or_default();
                    if let Some(count) = get("PageCount").and_then(|c| c.parse::<usize>().ok())
                        && count != sorted.len()
                    {
                        r.warn(format!(
                            "ComicInfo.xml says {count} pages but the archive has {}.",
                            sorted.len()
                        ));
                    }
                }
                Err(_) => r.warn("ComicInfo.xml is not well-formed XML."),
            }
        }
        None => r.warn("The comic has no ComicInfo.xml, so title metadata is missing."),
    }
    Ok(r)
}

pub(super) fn cbr(data: &[u8]) -> Result<Report> {
    if data.starts_with(b"PK") {
        let mut r = cbz(data)?;
        r.warn("The file is named CBR but is a ZIP archive (CBZ).");
        return Ok(r);
    }
    if !data.starts_with(b"Rar!\x1a\x07") {
        return Err(Error::Comic);
    }
    let mut r = Report::default();
    r.warn("RAR contents are not inspected offline, so pages and metadata are unknown.");
    Ok(r)
}
