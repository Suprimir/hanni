//! Heading detection and the hierarchical table of contents.
use super::escape;
use regex::Regex;
use std::sync::OnceLock;

const PARTS: &str = "part|parte|partie|teil|book|libro|livre|buch|livro|volume|volumen|vol|tomo|tome|band|act|acto|acte|akt|atto|ato|часть|книга";
const CHAPTERS: &str = "chapter|chap|capítulo|capitulo|capítol|cap|chapitre|kapitel|capitolo|глава";
const SECTIONS: &str = "section|sección|seccion|seção|secao|abschnitt|sezione";
const UNNUMBERED: &str = "prologue|prólogo|prologo|prolog|prologo|epilogue|epílogo|epilogo|épilogue|epilog|preface|prefacio|prefácio|prefacio|préface|vorwort|prefazione|foreword|afterword|introduction|introducción|introduccion|introdução|introducao|einleitung|introduzione|appendix|apéndice|apendice|apêndice|annexe|anhang|appendice|glossary|glosario|glossaire|glossar|glossario|dedication|dedicatoria|dédicace|widmung|dedica|dedicatória|acknowledgments|acknowledgements|agradecimientos|remerciements|danksagung|ringraziamenti|agradecimentos|conclusion|conclusión|conclusão|schluss|conclusione|пролог|эпилог|предисловие";
const WORDS: &str = "one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|first|second|third|fourth|fifth|uno|una|dos|tres|cuatro|cinco|seis|siete|ocho|nueve|diez|once|doce|primero|primera|segundo|segunda|tercero|tercera|cuarto|quinto|un|une|deux|trois|quatre|cinq|sept|huit|neuf|dix|onze|douze|premier|première|deuxième|troisième|eins|ein|zwei|drei|vier|fünf|sieben|acht|neun|zehn|elf|zwölf|erster|erste|zweiter|zweite|dritter|dritte|due|tre|quattro|cinque|sei|sette|otto|nove|dieci|undici|dodici|primo|prima|seconda|terzo|terza|um|uma|dois|duas|três|quatro|oito|dez|onze|doze|primeiro|primeira|terceiro|terceira";

struct Patterns {
    numbered: Regex,
    plain: Regex,
    cjk: Regex,
    dotted: Regex,
    markdown: Regex,
}
fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| Patterns {
        numbered: Regex::new(&format!(
            r"(?i)^(?:(?P<p>{PARTS})|(?P<c>{CHAPTERS})|(?P<s>{SECTIONS}))\b\.?\s*(?P<n>\d{{1,4}}|{WORDS}|[ivxlcdm]{{1,10}})\b(?P<rest>.*)$"
        ))
        .unwrap(),
        plain: Regex::new(&format!(
            r"(?i)^(?:{UNNUMBERED})\s*(?:[:.\-–—]\s*(?P<t>.+?))?\s*$"
        ))
        .unwrap(),
        cjk: Regex::new(r"^第\s*[0-9一二三四五六七八九十百千零〇两]+\s*(?P<k>[章节節回部卷篇])(?P<t>.*)$")
            .unwrap(),
        dotted: Regex::new(r"^(?P<n>\d{1,3}(?:\.\d{1,3})+)\.?\s+\p{Lu}").unwrap(),
        markdown: Regex::new(r"^(?P<h>#{1,6})\s+(?P<t>\S.*)$").unwrap(),
    })
}

/// Collapse whitespace and bound the length of a label.
pub(super) fn label(text: &str) -> String {
    let mut out = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((i, _)) = out.char_indices().nth(240) {
        out.truncate(i);
    }
    out
}

pub(super) fn roman(token: &str) -> Option<u32> {
    let upper = token.bytes().all(|b| b.is_ascii_uppercase());
    let lower = token.bytes().all(|b| b.is_ascii_lowercase());
    if !(upper || (lower && token.len() <= 4)) || token.is_empty() {
        return None;
    }
    let value = |c: u8| match c.to_ascii_uppercase() {
        b'I' => Some(1),
        b'V' => Some(5),
        b'X' => Some(10),
        b'L' => Some(50),
        b'C' => Some(100),
        b'D' => Some(500),
        b'M' => Some(1000),
        _ => None,
    };
    let digits = token.bytes().map(value).collect::<Option<Vec<u32>>>()?;
    let mut total = 0;
    for (i, d) in digits.iter().enumerate() {
        if digits.get(i + 1).is_some_and(|n| n > d) {
            total -= *d as i64;
        } else {
            total += *d as i64;
        }
    }
    let total = u32::try_from(total)
        .ok()
        .filter(|t| (1..4000).contains(t))?;
    // Reject non-canonical spellings such as "IIII" or "VX".
    (to_roman(total) == token.to_ascii_uppercase()).then_some(total)
}
fn to_roman(mut n: u32) -> String {
    let mut out = String::new();
    for (v, s) in [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ] {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    out
}
fn words(text: &str) -> usize {
    text.split_whitespace().count()
}
fn title_ok(title: &str) -> bool {
    let title = title.trim();
    let first = title.chars().next();
    words(title) <= 14
        && !title.ends_with([',', ';'])
        && !(first.is_some_and(char::is_lowercase) && words(title) > 3)
}

/// Classify one paragraph. Returns the heading level (1 = top).
pub(super) fn classify(text: &str, caps: bool) -> Option<u8> {
    let text = text.trim();
    if text.is_empty() || text.contains('\n') || text.chars().count() > 160 {
        return None;
    }
    let p = patterns();
    if let Some(c) = p.markdown.captures(text) {
        return Some(c["h"].len() as u8);
    }
    if let Some(c) = p.numbered.captures(text) {
        let token = &c["n"];
        let ok = token.bytes().all(|b| b.is_ascii_digit())
            || WORDS.split('|').any(|w| w.eq_ignore_ascii_case(token))
            || roman(token).is_some();
        let rest =
            c["rest"].trim_start_matches(|ch: char| ch.is_whitespace() || ":.-–—)".contains(ch));
        let spaced = c["rest"].is_empty()
            || c["rest"].starts_with(|ch: char| ch.is_whitespace() || ":.-–—)".contains(ch));
        if ok && spaced && title_ok(rest) {
            return Some(if c.name("p").is_some() {
                1
            } else if c.name("c").is_some() {
                2
            } else {
                3
            });
        }
        return None;
    }
    if let Some(c) = p.plain.captures(text) {
        if c.name("t")
            .is_none_or(|t| words(t.as_str()) <= 12 && !t.as_str().ends_with([',', ';']))
        {
            return Some(2);
        }
        return None;
    }
    if let Some(c) = p.cjk.captures(text) {
        return Some(match &c["k"] {
            "部" | "卷" | "篇" => 1,
            "节" | "節" => 3,
            _ => 2,
        });
    }
    if let Some(c) = p.dotted.captures(text)
        && !text.ends_with(['.', ',', ';', ':'])
        && words(text) <= 14
    {
        return Some((c["n"].split('.').count() as u8).clamp(1, 6));
    }
    if caps && shouting(text) {
        return Some(2);
    }
    None
}
fn shouting(text: &str) -> bool {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    letters >= 3
        && text.chars().count() <= 60
        && !text.chars().any(char::is_lowercase)
        && !text.ends_with(['.', ',', ';'])
}

/// Bare uppercase numerals ("IV") are headings only when they form a sequence.
pub(super) fn bare_numerals(texts: &[(usize, &str)]) -> Vec<usize> {
    let found: Vec<(usize, u32)> = texts
        .iter()
        .filter_map(|(i, t)| {
            let t = t.trim().trim_end_matches('.');
            roman(t)
                .filter(|_| t.bytes().all(|b| b.is_ascii_uppercase()))
                .map(|v| (*i, v))
        })
        .collect();
    if found.len() < 2 {
        return Vec::new();
    }
    let rising = found.windows(2).filter(|w| w[1].1 > w[0].1).count();
    if rising * 10 >= (found.len() - 1) * 7 {
        found.into_iter().map(|(i, _)| i).collect()
    } else {
        Vec::new()
    }
}

pub(super) struct Flat {
    pub level: u8,
    pub label: String,
    pub href: String,
}
pub(super) struct Item {
    pub label: String,
    pub href: String,
    pub children: Vec<usize>,
}
pub(super) struct Tree {
    pub items: Vec<Item>,
    pub roots: Vec<usize>,
}

/// Nest entries by level: each entry becomes a child of the nearest earlier
/// entry with a smaller level. Skipped levels are allowed.
pub(super) fn tree(flat: Vec<Flat>, hierarchy: bool) -> Tree {
    let mut t = Tree {
        items: Vec::new(),
        roots: Vec::new(),
    };
    let mut stack: Vec<(u8, usize)> = Vec::new();
    for entry in flat {
        let level = if hierarchy { entry.level } else { 1 };
        while stack.last().is_some_and(|(l, _)| *l >= level) {
            stack.pop();
        }
        let id = t.items.len();
        match stack.last() {
            Some((_, parent)) => t.items[*parent].children.push(id),
            None => t.roots.push(id),
        }
        t.items.push(Item {
            label: entry.label,
            href: entry.href,
            children: Vec::new(),
        });
        stack.push((level, id));
    }
    t
}
fn list(t: &Tree, ids: &[usize], out: &mut String) {
    if ids.is_empty() {
        return;
    }
    out.push_str("<ol>");
    for id in ids {
        let item = &t.items[*id];
        out.push_str(&format!(
            "<li><a href=\"{}\">{}</a>",
            escape(&item.href),
            escape(&item.label)
        ));
        list(t, &item.children, out);
        out.push_str("</li>");
    }
    out.push_str("</ol>");
}
pub(super) fn nav_list(t: &Tree) -> String {
    let mut out = String::new();
    list(t, &t.roots, &mut out);
    out
}
fn points(t: &Tree, ids: &[usize], order: &mut usize, out: &mut String) {
    for id in ids {
        let item = &t.items[*id];
        *order += 1;
        out.push_str(&format!(
            "<navPoint id=\"np{0}\" playOrder=\"{0}\"><navLabel><text>{1}</text></navLabel><content src=\"{2}\"/>",
            *order,
            escape(&item.label),
            escape(&item.href)
        ));
        points(t, &item.children, order, out);
        out.push_str("</navPoint>");
    }
}
pub(super) fn ncx_points(t: &Tree) -> String {
    let mut out = String::new();
    points(t, &t.roots, &mut 0, &mut out);
    out
}
