//! Reading-order recovery for positioned words: columns, lines, repeated headers and footers,
//! hyphenation and paragraph joins. Units are whatever the source used (points or pixels);
//! thresholds are relative to the median word height.
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

pub const MAX_TEXT: usize = 64 << 20;

#[derive(Clone, Debug)]
pub struct Word {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    pub x0: f64,
    pub x1: f64,
    pub y0: f64,
    pub y1: f64,
    pub region: usize,
}

#[derive(Debug)]
pub struct Page {
    pub height: f64,
    pub lines: Vec<Line>,
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 10.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2].max(1.0)
}

/// Find the widest empty band across the region on one axis and split there.
fn split(words: &[Word], unit: f64, vertical: bool) -> Option<(Vec<Word>, Vec<Word>)> {
    let span = |w: &Word| {
        if vertical {
            (w.x, w.x + w.w)
        } else {
            (w.y, w.y + w.h)
        }
    };
    let mut order: Vec<usize> = (0..words.len()).collect();
    order.sort_by(|&a, &b| span(&words[a]).0.total_cmp(&span(&words[b]).0));
    let min_gap = if vertical { 1.2 * unit } else { 0.6 * unit };
    let mut reach = span(&words[order[0]]).1;
    let mut best: Option<(f64, usize)> = None;
    for (k, &i) in order.iter().enumerate().skip(1) {
        let (start, end) = span(&words[i]);
        let gap = start - reach;
        if gap >= min_gap && best.is_none_or(|(g, _)| gap > g) {
            best = Some((gap, k));
        }
        reach = reach.max(end);
    }
    let (_, k) = best?;
    if vertical && (k < 2 || words.len() - k < 2) {
        return None;
    }
    let (a, b) = order.split_at(k);
    Some((
        a.iter().map(|&i| words[i].clone()).collect(),
        b.iter().map(|&i| words[i].clone()).collect(),
    ))
}

/// Recursive XY cut: columns first, then horizontal bands. Output is in reading order.
fn regions(words: Vec<Word>, unit: f64, depth: u8, out: &mut Vec<Vec<Word>>) {
    if depth < 10
        && words.len() >= 4
        && let Some((a, b)) = split(&words, unit, true).or_else(|| split(&words, unit, false))
    {
        regions(a, unit, depth + 1, out);
        regions(b, unit, depth + 1, out);
        return;
    }
    out.push(words);
}

fn lines(mut words: Vec<Word>, region: usize, out: &mut Vec<Line>) {
    words.sort_by(|a, b| (a.y + a.h / 2.0).total_cmp(&(b.y + b.h / 2.0)));
    let mut groups: Vec<Vec<Word>> = Vec::new();
    for w in words {
        let cy = w.y + w.h / 2.0;
        match groups.last_mut() {
            Some(g) => {
                let (top, bottom) = g.iter().fold((f64::MAX, f64::MIN), |(t, b), v| {
                    (t.min(v.y), b.max(v.y + v.h))
                });
                if (cy - (top + bottom) / 2.0).abs() <= (bottom - top).max(w.h) * 0.5 {
                    g.push(w);
                } else {
                    groups.push(vec![w]);
                }
            }
            None => groups.push(vec![w]),
        }
    }
    for mut g in groups {
        g.sort_by(|a, b| a.x.total_cmp(&b.x));
        let text = g
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        out.push(Line {
            text,
            x0: g.iter().map(|w| w.x).fold(f64::MAX, f64::min),
            x1: g.iter().map(|w| w.x + w.w).fold(f64::MIN, f64::max),
            y0: g.iter().map(|w| w.y).fold(f64::MAX, f64::min),
            y1: g.iter().map(|w| w.y + w.h).fold(f64::MIN, f64::max),
            region,
        });
    }
}

/// Group words into lines ordered by detected columns.
pub fn layout(words: Vec<Word>, height: f64) -> Page {
    let words: Vec<Word> = words
        .into_iter()
        .filter(|w| w.w > 0.0 && w.h > 0.0 && !w.text.trim().is_empty())
        .collect();
    let unit = median(words.iter().map(|w| w.h).collect());
    let mut blocks = Vec::new();
    if !words.is_empty() {
        regions(words, unit, 0, &mut blocks);
    }
    let mut out = Vec::new();
    for (i, block) in blocks.into_iter().enumerate() {
        lines(block, i, &mut out);
    }
    Page { height, lines: out }
}

// Only normalize a standalone page number at an edge. Numbers inside
// prose distinguish lines such as "Section 1 Alpha" and "Section 2 Alpha".
fn running_line(height: f64, line: &Line) -> Option<(bool, String)> {
    let top = line.y1 <= height * 0.12;
    if !top && line.y0 < height * 0.88 {
        return None;
    }
    let text = line.text.trim();
    if text.ends_with(['.', '!', '?', '…', '。', '！', '？']) {
        return None;
    }
    let mut words: Vec<_> = text.split_whitespace().collect();
    let last = words.len().checked_sub(1)?;
    for i in [0, last] {
        if words[i].bytes().all(|b| b.is_ascii_digit()) {
            words[i] = "#";
        }
    }
    Some((top, words.join(" ").to_lowercase()))
}

/// Remove running heads and footers seen on at least three pages and a quarter of them.
fn strip_repeated(pages: &mut [Page]) {
    let mut seen = HashMap::new();
    for page in pages.iter().filter(|p| p.lines.len() > 1) {
        let mut keys: Vec<_> = page
            .lines
            .iter()
            .filter_map(|l| running_line(page.height, l))
            .collect();
        keys.sort();
        keys.dedup();
        for key in keys {
            *seen.entry(key).or_insert(0usize) += 1;
        }
    }
    let total = pages.len();
    for page in pages.iter_mut().filter(|p| p.lines.len() > 1) {
        let height = page.height;
        page.lines.retain(|line| {
            running_line(height, line)
                .and_then(|key| seen.get(&key))
                .is_none_or(|&n| n < 3 || n * 4 < total)
        });
    }
}

fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{fb00}' => out.push_str("ff"),
            '\u{fb01}' => out.push_str("fi"),
            '\u{fb02}' => out.push_str("fl"),
            '\u{fb03}' => out.push_str("ffi"),
            '\u{fb04}' => out.push_str("ffl"),
            '\u{fb05}' | '\u{fb06}' => out.push_str("st"),
            '\u{a0}' | '\u{2007}' | '\u{202f}' => out.push(' '),
            '\u{200b}' | '\u{feff}' | '\u{fffd}' => {}
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn first_alpha_is_lower(s: &str) -> bool {
    s.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(char::is_lowercase)
}

fn unfinished(s: &str) -> bool {
    s.trim_end().chars().last().is_some_and(|c| {
        !matches!(
            c,
            '.' | '!' | '?' | ':' | ';' | '\u{2026}' | '\u{bb}' | '\u{201d}' | '"' | ')' | ']'
        )
    })
}

/// Append a line, repairing line-end hyphenation.
fn join(para: &mut String, line: &str) {
    let hyphenated = para.ends_with('\u{ad}')
        || (para.ends_with('-')
            && para.chars().rev().nth(1).is_some_and(char::is_alphabetic)
            && line.chars().next().is_some_and(char::is_alphabetic));
    if para.ends_with('\u{ad}') || (hyphenated && first_alpha_is_lower(line)) {
        para.pop();
    } else if !para.is_empty() && !hyphenated {
        para.push(' ');
    }
    para.push_str(line);
}

/// Remove repeated headers, merge lines and pages into paragraphs, and normalize the text.
pub fn assemble(mut pages: Vec<Page>) -> String {
    strip_repeated(&mut pages);
    let mut paras: Vec<String> = Vec::new();
    for page in &pages {
        let unit = median(page.lines.iter().map(|l| l.y1 - l.y0).collect());
        let mut edges: HashMap<usize, (f64, f64)> = HashMap::new();
        for l in &page.lines {
            let e = edges.entry(l.region).or_insert((f64::MAX, f64::MIN));
            *e = (e.0.min(l.x0), e.1.max(l.x1));
        }
        let mut prev: Option<&Line> = None;
        for line in &page.lines {
            let text = tidy(&line.text);
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() {
                continue;
            }
            let carry = |paras: &[String]| {
                paras.last().is_some_and(|p| unfinished(p)) && first_alpha_is_lower(&text)
            };
            let fresh = match prev {
                None => !carry(&paras),
                Some(p) if p.region != line.region => !carry(&paras),
                Some(p) => {
                    let (left, right) = edges[&line.region];
                    let (hp, h) = (p.y1 - p.y0, line.y1 - line.y0);
                    line.y0 - p.y1 > 0.6 * unit
                        || line.x0 > left + unit
                        || (p.x1 < right - 2.5 * unit && !unfinished(&p.text))
                        || (hp - h).abs() > 0.3 * hp.max(h)
                }
            };
            if fresh || paras.is_empty() {
                paras.push(String::new());
            }
            join(paras.last_mut().unwrap(), &text);
            prev = Some(line);
        }
    }
    let mut out = String::new();
    for p in paras {
        let p: String = p.replace('\u{ad}', "").nfc().collect();
        if !p.trim().is_empty() {
            out.push_str(p.trim());
            out.push_str("\n\n");
        }
    }
    out.truncate(out.trim_end().len());
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(x: f64, y: f64, text: &str) -> Word {
        Word {
            x,
            y,
            w: text.len() as f64 * 5.0,
            h: 10.0,
            text: text.into(),
        }
    }

    fn row(x: f64, y: f64, text: &str) -> Vec<Word> {
        text.split(' ')
            .scan(x, |at, t| {
                let w = word(*at, y, t);
                *at += w.w + 4.0;
                Some(w)
            })
            .collect()
    }

    #[test]
    fn two_columns_read_column_by_column() {
        let mut words = Vec::new();
        for (i, (l, r)) in [
            ("alpha one two", "delta four five"),
            ("beta three six", "gamma seven eight"),
            ("more left text", "more right text"),
        ]
        .iter()
        .enumerate()
        {
            words.extend(row(40.0, 100.0 + i as f64 * 12.0, l));
            words.extend(row(300.0, 100.0 + i as f64 * 12.0, r));
        }
        let text = assemble(vec![layout(words, 800.0)]);
        let left = text.find("alpha").unwrap();
        assert!(
            left < text.find("beta").unwrap()
                && text.find("more left").unwrap() < text.find("delta").unwrap()
        );
        assert!(text.find("delta").unwrap() < text.find("gamma").unwrap());
    }

    #[test]
    fn hyphens_joins_and_paragraphs() {
        let mut words = row(40.0, 100.0, "A co-");
        words.extend(row(40.0, 112.0, "operative text goes on"));
        words.extend(row(40.0, 124.0, "and ends."));
        words.extend(row(40.0, 160.0, "New paragraph."));
        let text = assemble(vec![layout(words, 800.0)]);
        assert_eq!(
            text,
            "A cooperative text goes on and ends.\n\nNew paragraph.\n"
        );
    }

    #[test]
    fn numbered_sections_and_sentences_in_the_top_margin_are_body_text() {
        let pages = (1..=4)
            .map(|n| {
                let mut words = row(40., 20., &format!("Section {n} Alpha"));
                words.extend(row(40., 40., "The lighthouse marks the bay."));
                words.extend(row(40., 200., "Another paragraph."));
                layout(words, 800.)
            })
            .collect();
        let text = assemble(pages);
        for n in 1..=4 {
            assert!(text.contains(&format!("Section {n} Alpha")), "{text}");
        }
        assert_eq!(text.matches("lighthouse").count(), 4);
    }

    #[test]
    fn page_continuation_and_repeated_headers() {
        let pages: Vec<Page> = (1..=4)
            .map(|n| {
                let mut w = row(40.0, 10.0, &format!("Running Title {n}"));
                w.extend(row(
                    40.0,
                    200.0,
                    if n == 1 {
                        "Sentence that never"
                    } else {
                        "ends here and more."
                    },
                ));
                if n < 4 {
                    w.extend(row(
                        40.0,
                        300.0,
                        if n == 1 { "stops until" } else { "text" },
                    ));
                }
                w.extend(row(40.0, 780.0, &format!("{n}")));
                layout(w, 800.0)
            })
            .collect();
        let text = assemble(pages);
        assert!(
            !text.contains("Running") && !text.lines().any(|l| l == "3"),
            "{text}"
        );
        assert!(
            text.starts_with("Sentence that never stops until ends here"),
            "{text}"
        );
    }

    #[test]
    fn ligatures_and_soft_hyphens() {
        let mut words = row(10.0, 50.0, "o\u{fb01}cial pa\u{ad}");
        words.extend(row(10.0, 62.0, "labra"));
        assert_eq!(assemble(vec![layout(words, 800.0)]), "oficial palabra\n");
    }
}
