//! Per-edition notes use DOM UTF-16 offsets, not viewport or printed page numbers.
use super::{Catalog, Error, Result, publisher::Destination, reading::Images};
use caseless::Caseless;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Mark {
    pub section: usize,
    pub start: i32,
    pub end: i32,
    pub quote: String,
    pub note: String,
    pub color: u8, // 0 bookmark, 1 amber, 2 green, 3 blue, 4 rose
    /// Page fractions as left, top, width, height, one box per line. Comic marks and PDF
    /// highlights have them; PDF highlights draw from them before their offsets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub area: Vec<[f32; 4]>,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Notebook {
    pub marks: Vec<Mark>,
    pub seconds: u64,
    pub turns: u64,
}
impl Catalog {
    pub fn notebook(&self, key: &str) -> Result<Notebook> {
        let raw: Option<String> = self
            .db
            .query_row(
                "SELECT value FROM catalog_meta WHERE key=?1",
                [format!("notes:v1:{key}")],
                |row| row.get(0),
            )
            .optional()?;
        match raw {
            None => Ok(Notebook::default()),
            Some(text) => serde_json::from_str(&text).map_err(|_| Error::Invalid),
        }
    }
    pub fn save_notebook(&self, key: &str, book: &Notebook) -> Result<()> {
        if !key.starts_with("layout:v1:")
            || book.marks.iter().any(|m| {
                m.start < 0
                    || m.end < m.start
                    || m.color > 4
                    || m.note.chars().count() > 4096
                    || m.area.iter().flatten().any(|v| !v.is_finite())
            })
        {
            return Err(Error::Invalid);
        }
        let data = serde_json::to_string(book).map_err(|_| Error::Invalid)?;
        self.db.execute("INSERT INTO catalog_meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",rusqlite::params![format!("notes:v1:{key}"),data])?;
        Ok(())
    }
}

fn unplaced(mark: &Mark, pages: usize) -> bool {
    mark.color != 0 && mark.area.is_empty() && mark.end > mark.start && mark.section < pages
}

/// Give PDF highlights saved without `area` their place on the page. Their offsets count the
/// UTF-16 units of the helper's words joined by one space, as the reader does. Marks that cannot
/// be placed keep their offsets; none is removed. Returns whether any mark changed.
pub(super) fn place_pdf_marks(doc: &super::fixed::Document, marks: &mut [Mark]) -> bool {
    if doc.comic {
        return false;
    }
    let pages: std::collections::BTreeSet<usize> = marks
        .iter()
        .filter(|m| unplaced(m, doc.pages))
        .map(|m| m.section)
        .collect();
    if pages.is_empty() {
        return false;
    }
    let Ok(mut pdf) = doc.bytes().and_then(super::plates::PdfSession::open) else {
        return false;
    };
    let mut changed = false;
    for page in pages {
        // A helper that failed once is closed; the rest stay for the next opening.
        let Ok(([width, height], words)) = pdf.page(page) else {
            break;
        };
        let mut placed = Vec::with_capacity(words.len());
        let mut len = 0;
        for word in words {
            if !placed.is_empty() {
                len += 1;
            }
            let start = len;
            len += word.text.encode_utf16().count() as i32;
            placed.push((start, len, [word.x, word.y, word.w, word.h]));
            // The reader stops at the same length.
            if len > 200_000 {
                break;
            }
        }
        for mark in marks
            .iter_mut()
            .filter(|m| m.section == page && unplaced(m, doc.pages))
        {
            mark.area = lines(&placed, mark.start, mark.end)
                .into_iter()
                .map(|[x, y, w, h]| {
                    [x / width, y / height, w / width, h / height].map(|v| v as f32)
                })
                .filter(|a| a.iter().all(|v| v.is_finite()))
                .collect();
            changed |= !mark.area.is_empty();
        }
    }
    changed
}

/// One box per line for the words in `lo..hi`, joined as the PDF reader joins them: across
/// normal spaces, never across columns or lines.
fn lines(words: &[(i32, i32, [f64; 4])], lo: i32, hi: i32) -> Vec<[f64; 4]> {
    let mut boxes = Vec::new();
    let mut line: Option<[f64; 4]> = None;
    for &(start, end, r) in words {
        if end <= lo || start >= hi || r[2] <= 0. || r[3] <= 0. {
            continue;
        }
        line = Some(match line {
            Some(l) => {
                let gap = (r[0] - (l[0] + l[2])).max(l[0] - (r[0] + r[2]));
                let centers = (l[1] + l[3] / 2. - (r[1] + r[3] / 2.)).abs();
                if gap < r[3] * 0.6 && centers < r[3] * 0.3 {
                    let [x0, y0] = [l[0].min(r[0]), l[1].min(r[1])];
                    let [x1, y1] = [
                        (l[0] + l[2]).max(r[0] + r[2]),
                        (l[1] + l[3]).max(r[1] + r[3]),
                    ];
                    [x0, y0, x1 - x0, y1 - y0]
                } else {
                    boxes.push(l);
                    r
                }
            }
            None => r,
        });
    }
    boxes.extend(line);
    boxes
}

#[derive(Default)]
pub struct Matches {
    pub hits: Vec<Mark>,
    pub skipped: usize,
    pub total: usize,
}
pub(super) fn fold(c: char) -> impl Iterator<Item = char> {
    std::iter::once(c)
        .nfd()
        .default_case_fold()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
}
fn scan(xml: &str, targets: &[(usize, &str)], needle: &str, found: &mut Matches) -> Option<()> {
    // Skip the external doctype; never follow external references.
    let xml = xml.trim_start_matches('\u{feff}');
    let xml = xml
        .find("<!DOCTYPE")
        .and_then(|i| xml[i..].find('>').map(|n| &xml[i + n + 1..]))
        .unwrap_or(xml);
    let parsed = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 500_000,
            ..Default::default()
        },
    )
    .ok()?;
    let body = parsed
        .descendants()
        .find(|n| n.tag_name().name() == "body")?;
    let nodes = body.descendants().map(|node| {
        (
            node.attribute("id"),
            node.is_text().then(|| node.text()).flatten(),
            node.is_text()
                && node
                    .ancestors()
                    .any(|a| matches!(a.tag_name().name(), "script" | "style")),
        )
    });
    scan_text(nodes, targets, needle, found)
}
fn scan_text<'a>(
    nodes: impl Iterator<Item = (Option<&'a str>, Option<&'a str>, bool)>,
    targets: &[(usize, &str)],
    needle: &str,
    found: &mut Matches,
) -> Option<()> {
    let mut section = targets[0].0;
    let mut offset = 0i32;
    let mut original = String::new();
    let mut normalized = String::new();
    let mut map = Vec::new();
    let mut anchors = std::collections::HashMap::new();
    for &(index, id) in targets {
        if !id.is_empty() {
            anchors.insert(id, index);
        }
    }
    for (id, data, hidden) in nodes {
        if let Some(id) = id
            && let Some(&i) = anchors.get(id)
        {
            section = i;
        }
        let Some(data) = data else { continue };
        if hidden {
            offset += data.encode_utf16().count() as i32;
            continue;
        }
        for c in data.chars() {
            let start = offset;
            offset += c.len_utf16() as i32;
            for f in fold(c) {
                let ch = if f.is_whitespace() { ' ' } else { f };
                if ch == ' ' && normalized.ends_with(' ') {
                    continue;
                }
                if map.len() >= 4_000_000 {
                    return None;
                }
                map.extend(std::iter::repeat_n(
                    (section as u32, start, offset, original.len() as u32),
                    ch.len_utf8(),
                ));
                normalized.push(ch);
            }
            original.push(c);
        }
    }
    for (at, _) in normalized.match_indices(needle) {
        found.total += 1;
        if found.hits.len() >= 200 {
            continue;
        }
        let (section, start, _, byte) = map[at];
        let (_, _, end, last) = map[at + needle.len() - 1];
        let finish = original[last as usize..].chars().next()?.len_utf8() + last as usize;
        let quote = original[byte as usize..finish].to_owned();
        let prefix = original[..byte as usize]
            .chars()
            .rev()
            .take(36)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<String>();
        let suffix = original[finish..].chars().take(64).collect::<String>();
        found.hits.push(Mark {
            section: section as usize,
            start,
            end,
            quote: quote.clone(),
            note: format!("{prefix}{quote}{suffix}")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            color: 1,
            area: vec![],
        });
    }
    Some(())
}
pub fn find(images: &Images, sections: &[Destination], query: &str) -> Matches {
    let needle = query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .flat_map(fold)
        .collect::<String>();
    let mut found = Matches::default();
    if needle.is_empty() {
        return found;
    }
    if let Images::Fixed(doc) = images {
        if doc.comic {
            return doc.find_text(query);
        }
        let mut processed = 0;
        let _ = doc.text(|i, text| {
            if scan_text(
                std::iter::once((None, Some(text), false)),
                &[(i, "")],
                &needle,
                &mut found,
            )
            .is_some()
            {
                processed += 1
            }
        });
        found.skipped = doc.pages - processed;
        return found;
    }
    let mut index = 0;
    while index < sections.len() {
        let path = &sections[index].0;
        let start = index;
        while index < sections.len() && sections[index].0 == *path {
            index += 1
        }
        let targets = sections[start..index]
            .iter()
            .enumerate()
            .map(|(i, s)| (start + i, s.1.as_str()))
            .collect::<Vec<_>>();
        if images
            .load(path)
            .and_then(|data| {
                let text = std::str::from_utf8(&data).ok()?;
                if text.contains("&nbsp;") {
                    scan(
                        &text.replace("&nbsp;", "&#160;"),
                        &targets,
                        &needle,
                        &mut found,
                    )
                } else {
                    scan(text, &targets, &needle, &mut found)
                }
            })
            .is_none()
        {
            found.skipped += 1
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_include_utf16_offsets_inline_text_and_section_changes() {
        let mut m = Matches::default();
        scan(
            "<html><body>😀 <p>Caf<em>é</em>   noir</p><p id='b'>CAFE noir</p></body></html>",
            &[(0, ""), (1, "b")],
            "cafe noir",
            &mut m,
        )
        .unwrap();
        assert_eq!(m.total, 2);
        let first = &m.hits[0];
        assert_eq!((first.start, first.end, first.section), (3, 14, 0));
        assert_eq!(m.hits[1].section, 1);
        assert_eq!(first.quote, "Café   noir");
    }
    #[test]
    fn pdf_lines_join_words_but_not_lines_or_columns() {
        let words = [
            (0, 3, [10., 10., 30., 10.]),
            (4, 8, [43., 10., 40., 10.]),
            (9, 12, [300., 10., 30., 10.]), // another column
            (13, 16, [10., 30., 30., 10.]), // next line
        ];
        assert_eq!(
            lines(&words, 0, 16),
            [
                [10., 10., 73., 10.],
                [300., 10., 30., 10.],
                [10., 30., 30., 10.]
            ]
        );
        assert_eq!(lines(&words, 4, 9), [[43., 10., 40., 10.]]);
        assert!(lines(&words, 100, 120).is_empty());
    }
}
