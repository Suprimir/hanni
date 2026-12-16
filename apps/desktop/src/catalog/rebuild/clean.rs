//! Line- and paragraph-level cleanup for raw text.
use super::{
    Error, Result,
    options::{Normal, Options, Quotes, Rule},
    outline,
};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    sync::OnceLock,
};
use unicode_normalization::UnicodeNormalization;

/// Normalise line endings, drop BOMs and characters XML cannot carry. Form
/// feeds survive as page boundaries.
pub(super) fn sanitize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\n');
            }
            '\u{85}' | '\u{2028}' | '\u{2029}' | '\u{b}' => out.push('\n'),
            '\n' | '\t' | '\u{c}' => out.push(c),
            '\u{feff}' | '\u{fffe}' | '\u{ffff}' | '\u{fffd}' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

pub(super) fn normalize(text: &str, mode: Normal) -> String {
    match mode {
        Normal::None => text.to_owned(),
        Normal::Nfc => text.chars().flat_map(ligature).nfc().collect(),
        Normal::Nfkc => text.nfkc().collect(),
    }
}
fn ligature(c: char) -> impl Iterator<Item = char> {
    let s = match c {
        '\u{fb00}' => "ff",
        '\u{fb01}' => "fi",
        '\u{fb02}' => "fl",
        '\u{fb03}' => "ffi",
        '\u{fb04}' => "ffl",
        '\u{fb05}' | '\u{fb06}' => "st",
        _ => "",
    };
    let single = (s.is_empty()).then_some(c);
    single.into_iter().chain(s.chars())
}

pub(super) struct Line {
    pub text: String,
    pub indent: usize,
    pub page_start: bool,
    pub edge: bool,
    pub removed: bool,
}
pub(super) struct Lines {
    pub list: Vec<Line>,
    pub paged: bool,
}

pub(super) fn lines(text: &str, o: &Options) -> Lines {
    let mut list = Vec::new();
    let mut pending = false;
    let mut paged = false;
    for raw in text.split('\n') {
        if raw.contains('\u{c}') {
            pending = true;
            paged = true;
        }
        let raw = raw.replace('\u{c}', "");
        let indent = raw
            .chars()
            .take_while(|c| c.is_whitespace())
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum();
        let mut line = raw.trim().to_owned();
        if o.collapse {
            line = line
                .split([' ', '\t'])
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
        }
        if o.collapse || o.dehyphenate {
            // A trailing soft hyphen is a wrapping artefact; keep it for joining.
            let tail = line.ends_with('\u{ad}');
            line = line.replace('\u{ad}', "");
            if tail {
                line.push('\u{ad}');
            }
        }
        let page_start = pending && !line.is_empty();
        if page_start {
            pending = false;
        }
        list.push(Line {
            text: line,
            indent,
            page_start,
            edge: false,
            removed: false,
        });
    }
    if paged {
        let mut page: Vec<usize> = Vec::new();
        let done = |page: &mut Vec<usize>, list: &mut Vec<Line>| {
            for i in page.iter().take(2).chain(page.iter().rev().take(2)) {
                list[*i].edge = true;
            }
            page.clear();
        };
        for i in 0..list.len() {
            if list[i].page_start {
                done(&mut page, &mut list);
            }
            if !list[i].text.is_empty() {
                page.push(i);
            }
        }
        done(&mut page, &mut list);
    }
    Lines { list, paged }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Removed {
    pub headers: usize,
    pub numbers: usize,
}

/// Apply find/replace rules, refusing growth past the output budget.
pub(super) fn replace(
    mut text: String,
    rules: &[Rule],
    budget: usize,
    replaced: &mut usize,
) -> Result<String> {
    for rule in rules {
        let hits = rule.re.find_iter(&text).take(1_000_001).count();
        if hits == 0 {
            continue;
        }
        if hits > 1_000_000 || text.len() + hits * rule.with.len() > budget {
            return Err(Error::Text);
        }
        *replaced += hits;
        text = if rule.expand {
            rule.re.replace_all(&text, rule.with.as_str()).into_owned()
        } else {
            rule.re
                .replace_all(&text, regex::NoExpand(&rule.with))
                .into_owned()
        };
    }
    Ok(text)
}

pub(super) fn labelled(text: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?i)^(?:[-–—‒]\s*\d{1,5}\s*[-–—‒]|\[\s*\d{1,5}\s*\]|(?:page|pág\.?|página|pagina|seite|p\.|pp\.|s\.)\s*\d{1,5}(?:\s*(?:/|of|de|von|di|sur)\s*\d{1,5})?|\d{1,5}\s*(?:/|of|de|von|di|sur)\s*\d{1,5})$").unwrap()
    })
    .is_match(text)
}
/// Page numbers advance by one or two. Used for bare numbers and by the EPUB
/// rebuild, which has the same ambiguity.
pub(super) fn sequence(values: &[u64]) -> bool {
    values.len() >= 3
        && values
            .windows(2)
            .filter(|w| (1..=2).contains(&w[1].wrapping_sub(w[0])))
            .count()
            * 10
            >= (values.len() - 1) * 7
}
pub(super) fn mask(text: &str) -> String {
    text.split_whitespace()
        .map(|w| {
            w.chars()
                .map(|c| {
                    if c.is_ascii_digit() {
                        '#'
                    } else {
                        c.to_lowercase().next().unwrap_or(c)
                    }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(" ")
}
pub(super) fn is_terminal(c: char) -> bool {
    matches!(
        c,
        '.' | '!'
            | '?'
            | '…'
            | '"'
            | '”'
            | '’'
            | '»'
            | ')'
            | ']'
            | '。'
            | '！'
            | '？'
            | '」'
            | '』'
    )
}
/// Repeated lines at regular distances (or page edges) are running heads.
pub(super) fn regular(positions: &[usize], least: usize) -> bool {
    let mut gaps: Vec<usize> = positions.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_unstable();
    let median = gaps[gaps.len() / 2];
    median >= least
        && gaps
            .iter()
            .filter(|g| **g * 10 >= median * 6 && **g * 10 <= median * 14)
            .count()
            * 10
            >= gaps.len() * 6
}

pub(super) fn strip_running(doc: &mut Lines, headers: bool, numbers: bool) -> Removed {
    let mut removed = Removed::default();
    let list = &mut doc.list;
    if numbers {
        for l in list.iter_mut().filter(|l| !l.text.is_empty()) {
            if labelled(&l.text) {
                l.removed = true;
                removed.numbers += 1;
            }
        }
        let bare: Vec<(usize, u64)> = list
            .iter()
            .enumerate()
            .filter(|(_, l)| {
                !l.removed
                    && !l.text.is_empty()
                    && l.text.len() <= 5
                    && l.text.bytes().all(|b| b.is_ascii_digit())
            })
            .map(|(i, l)| (i, l.text.parse().unwrap_or(0)))
            .collect();
        if sequence(&bare.iter().map(|(_, v)| *v).collect::<Vec<_>>()) {
            for (i, _) in &bare {
                list[*i].removed = true;
            }
            removed.numbers += bare.len();
        }
    }
    if headers {
        let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, l) in list.iter().enumerate() {
            if !l.removed
                && !l.text.is_empty()
                && l.text.chars().count() <= 70
                && l.text.chars().filter(|c| c.is_alphabetic()).count() >= 3
            {
                groups.entry(mask(&l.text)).or_default().push(i);
            }
        }
        let isolated = |i: usize| {
            (i == 0 || list[i - 1].text.is_empty())
                && list.get(i + 1).is_none_or(|l| l.text.is_empty())
        };
        let mut doomed = Vec::new();
        for (key, at) in &groups {
            let first = &list[at[0]].text;
            if at.len() < 3
                || key.ends_with(|c: char| is_terminal(c))
                || outline::classify(first, false).is_some()
            {
                continue;
            }
            if doc.paged {
                let edges: Vec<usize> = at.iter().copied().filter(|i| list[*i].edge).collect();
                if edges.len() >= 3 && edges.len() * 2 >= at.len() {
                    doomed.extend(edges);
                }
            } else if at.len() >= 4
                && key.split_whitespace().count() >= 2
                && at.iter().filter(|i| isolated(**i)).count() * 10 >= at.len() * 8
                && regular(at, 15)
            {
                doomed.extend(at.iter().copied());
            }
        }
        removed.headers = doomed.len();
        for i in doomed {
            list[i].removed = true;
        }
    }
    removed
}

fn hyphenated(list: &[Line]) -> HashSet<String> {
    let mut set = HashSet::new();
    for l in list {
        for word in l.text.split_whitespace() {
            let word = word.trim_matches(|c: char| !c.is_alphanumeric());
            let b: Vec<char> = word.chars().collect();
            if b.iter().enumerate().any(|(i, c)| {
                *c == '-'
                    && i > 0
                    && i + 1 < b.len()
                    && b[i - 1].is_alphabetic()
                    && b[i + 1].is_alphabetic()
            }) {
                set.insert(word.to_lowercase());
            }
        }
    }
    set
}
fn cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xffef | 0x3000..=0x303f)
}
fn word_at(text: &str, end: bool) -> String {
    let chars: Box<dyn Iterator<Item = char>> = if end {
        Box::new(text.chars().rev())
    } else {
        Box::new(text.chars())
    };
    let mut w: String = chars.take_while(|c| c.is_alphabetic()).collect();
    if end {
        w = w.chars().rev().collect();
    }
    w.to_lowercase()
}
/// Append a wrapped line, repairing a hyphen split when requested.
fn join(
    acc: &mut String,
    next: &str,
    dehyphenate: bool,
    known: &HashSet<String>,
    count: &mut usize,
) {
    if acc.ends_with('\u{ad}') && !dehyphenate {
        acc.pop();
    }
    if dehyphenate
        && let Some(h) = acc
            .chars()
            .last()
            .filter(|c| matches!(c, '-' | '\u{2010}' | '\u{ad}'))
    {
        let stem = &acc[..acc.len() - h.len_utf8()];
        if stem.chars().last().is_some_and(char::is_alphabetic) {
            let first = next.chars().next();
            if h == '\u{ad}' {
                acc.pop();
                acc.push_str(next);
                *count += 1;
            } else if first.is_some_and(char::is_lowercase) {
                let compound = format!("{}-{}", word_at(stem, true), word_at(next, false));
                if known.contains(&compound) {
                    acc.pop();
                    acc.push('-');
                } else {
                    acc.pop();
                    *count += 1;
                }
                acc.push_str(next);
            } else {
                acc.pop();
                acc.push('-');
                acc.push_str(next);
            }
            return;
        }
    }
    if !(acc.chars().last().is_some_and(cjk) && next.chars().next().is_some_and(cjk))
        && !acc.is_empty()
    {
        acc.push(' ');
    }
    acc.push_str(next);
}

struct Block {
    lines: Vec<usize>,
    after_removed: bool,
}

pub(super) struct Built {
    pub paras: Vec<String>,
    pub dehyphenated: usize,
}

/// Turn lines into paragraphs. Without `reflow` a paragraph is a run of non-blank
/// lines. With it, hard-wrapped text is rejoined and indentation or short
/// sentence-final lines start new paragraphs. Heading-like lines stand alone.
pub(super) fn paragraphs(doc: &Lines, o: &Options, detect: bool) -> Built {
    let list = &doc.list;
    let known = if o.dehyphenate {
        hyphenated(list)
    } else {
        HashSet::new()
    };
    let heading = |i: usize| detect && outline::classify(&list[i].text, o.caps_headings).is_some();
    let mut blocks: Vec<Block> = Vec::new();
    let mut gap = true;
    let mut dropped = false;
    for (i, l) in list.iter().enumerate() {
        if l.removed {
            dropped = true;
            gap = true;
        } else if l.text.is_empty() {
            gap = true;
        } else {
            if gap
                || heading(i)
                || blocks
                    .last()
                    .is_some_and(|b| heading(*b.lines.last().unwrap()))
            {
                blocks.push(Block {
                    lines: Vec::new(),
                    after_removed: dropped,
                });
            }
            blocks.last_mut().unwrap().lines.push(i);
            gap = false;
            dropped = false;
        }
    }
    let wrapped = o.reflow && is_wrapped(list, &blocks);
    let width = {
        let mut lens: Vec<usize> = blocks
            .iter()
            .filter(|b| b.lines.len() > 1)
            .flat_map(|b| b.lines.iter().map(|i| list[*i].text.chars().count()))
            .collect();
        lens.sort_unstable();
        lens.get(lens.len().saturating_sub(1) * 9 / 10)
            .copied()
            .unwrap_or(0)
    };
    let mut out: Vec<String> = Vec::new();
    let mut count = 0;
    for block in &blocks {
        let mut parts: Vec<Vec<usize>> = Vec::new();
        if o.keep_lines || block.lines.len() == 1 {
            parts.push(block.lines.clone());
        } else if o.reflow && !wrapped {
            parts.extend(block.lines.iter().map(|i| vec![*i]));
        } else if wrapped {
            for (n, i) in block.lines.iter().enumerate() {
                let new = n > 0 && {
                    let prev = &list[block.lines[n - 1]];
                    let ends = prev.text.chars().last().is_some_and(is_terminal);
                    let short = prev.text.chars().count() * 10 < width * 6;
                    (list[*i].indent >= 2 && ends)
                        || (ends && short)
                        || (ends && list[*i].text.starts_with(['—', '–']))
                };
                if new || n == 0 {
                    parts.push(Vec::new());
                }
                parts.last_mut().unwrap().push(*i);
            }
        } else {
            parts.push(block.lines.clone());
        }
        for (n, part) in parts.iter().enumerate() {
            let mut text = String::new();
            for (k, i) in part.iter().enumerate() {
                if o.keep_lines {
                    if k > 0 {
                        text.push('\n');
                    }
                    text.push_str(&list[*i].text);
                } else {
                    join(&mut text, &list[*i].text, o.dehyphenate, &known, &mut count);
                }
            }
            let carries = o.reflow
                && n == 0
                && block.after_removed
                && out
                    .last()
                    .is_some_and(|p| !p.chars().last().is_some_and(is_terminal))
                && text
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_lowercase() || c.is_ascii_digit())
                && !heading(part[0]);
            if carries {
                let prev = out.last_mut().unwrap();
                join(prev, &text, o.dehyphenate, &known, &mut count);
            } else {
                out.push(text);
            }
        }
    }
    for p in &mut out {
        if p.ends_with('\u{ad}') {
            p.pop();
        }
    }
    Built {
        paras: out,
        dehyphenated: count,
    }
}

fn is_wrapped(list: &[Line], blocks: &[Block]) -> bool {
    let multi: Vec<&Block> = blocks.iter().filter(|b| b.lines.len() > 1).collect();
    let mut lens: Vec<usize> = multi
        .iter()
        .flat_map(|b| b.lines.iter().map(|i| list[*i].text.chars().count()))
        .collect();
    if lens.len() < 4 {
        return false;
    }
    lens.sort_unstable();
    let p90 = lens[(lens.len() - 1) * 9 / 10];
    if p90 < 30 {
        return false;
    }
    let inner: Vec<usize> = multi
        .iter()
        .flat_map(|b| {
            b.lines[..b.lines.len() - 1]
                .iter()
                .map(|i| list[*i].text.chars().count())
        })
        .collect();
    inner.iter().filter(|l| **l * 10 >= p90 * 8).count() * 100 >= inner.len() * 55
}

/// Hyphen at a line break inside a text node: "exam-\nple" becomes "example".
pub(super) fn dehyphenate_inline(text: &str) -> (String, usize) {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let (mut i, mut n) = (0, 0);
    while i < chars.len() {
        if chars[i] == '-' && i > 0 && chars[i - 1].is_alphabetic() {
            let mut j = i + 1;
            while j < chars.len() && matches!(chars[j], ' ' | '\t' | '\r') {
                j += 1;
            }
            if j < chars.len() && chars[j] == '\n' {
                let mut k = j + 1;
                while k < chars.len() && chars[k].is_whitespace() {
                    k += 1;
                }
                if k < chars.len() && chars[k].is_lowercase() {
                    i = k;
                    n += 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    (out, n)
}

fn marks(lang: &str) -> (&'static str, &'static str, &'static str, &'static str) {
    match lang.split('-').next().unwrap_or("") {
        "de" => ("„", "“", "‚", "‘"),
        "fr" => ("«", "»", "‘", "’"),
        _ => ("“", "”", "‘", "’"),
    }
}
/// Straighten or curl quotes. `prev` is the character before the text.
pub(super) fn quotes(text: &str, mode: Quotes, lang: &str, prev: char) -> String {
    match mode {
        Quotes::Keep => text.to_owned(),
        Quotes::Straight => text
            .chars()
            .map(|c| match c {
                '“' | '”' | '„' | '‟' => '"',
                '‘' | '’' | '‚' | '‛' => '\'',
                c => c,
            })
            .collect(),
        Quotes::Smart => {
            let (od, cd, os, cs) = marks(lang);
            let chars: Vec<char> = text.chars().collect();
            let mut out = String::with_capacity(text.len() + 8);
            let mut before = prev;
            for (i, c) in chars.iter().enumerate() {
                let next = chars.get(i + 1).copied().unwrap_or(' ');
                let opening = before.is_whitespace() || "([{—–-/“‘«„".contains(before);
                match c {
                    '"' => out.push_str(if opening && !next.is_whitespace() {
                        od
                    } else {
                        cd
                    }),
                    '\'' if before.is_alphanumeric() && next.is_alphanumeric() => out.push('’'),
                    '\'' if opening && next.is_alphabetic() => out.push_str(os),
                    '\'' => out.push_str(cs),
                    c => out.push(*c),
                }
                before = *c;
            }
            out
        }
    }
}
