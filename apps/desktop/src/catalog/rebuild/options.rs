//! Option parsing. Unknown keys are ignored; wrong types are rejected.
use super::{
    Error, Result,
    chapters::{self, Edit},
};
use encoding_rs::Encoding;
use regex::{Regex, RegexBuilder};
use serde_json::{Map, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Quotes {
    Keep,
    Smart,
    Straight,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Normal {
    None,
    Nfc,
    Nfkc,
}
pub(super) struct Rule {
    pub re: Regex,
    pub with: String,
    /// True when $1-style references are expanded (regex mode only).
    pub expand: bool,
}
pub(super) struct Options {
    pub title: Option<String>,
    pub author: Option<String>,
    pub language: Option<String>,
    pub encoding: Option<&'static Encoding>,
    pub keep_lines: bool,
    pub flat: bool,
    pub headings: Option<bool>,
    pub hierarchy: bool,
    pub caps_headings: bool,
    pub detect: bool,
    pub normalize: Normal,
    pub dehyphenate: bool,
    pub remove_headers: bool,
    pub remove_numbers: bool,
    pub reflow: bool,
    pub collapse: bool,
    pub quotes: Quotes,
    pub rules: Vec<Rule>,
    pub chapters: Vec<Edit>,
    pub split_level: u8,
    pub max_file_bytes: usize,
    pub modified: Option<String>,
    pub identifier: Option<String>,
}

fn flag(map: &Map<String, Value>, key: &str) -> Result<Option<bool>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        _ => Err(Error::Invalid),
    }
}
fn string(map: &Map<String, Value>, key: &str, max: usize) -> Result<Option<String>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            // Whitespace is significant in literal searches and regular expressions.
            let s = if key == "find" { s.as_str() } else { s.trim() };
            if s.chars().count() > max || s.chars().any(char::is_control) {
                return Err(Error::Invalid);
            }
            Ok((!s.is_empty()).then(|| s.to_owned()))
        }
        _ => Err(Error::Invalid),
    }
}
fn number(map: &Map<String, Value>, key: &str, low: u64, high: u64) -> Result<Option<u64>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .filter(|n| (low..=high).contains(n))
            .map(Some)
            .ok_or(Error::Invalid),
    }
}
fn language(raw: String) -> Result<String> {
    let tag = raw.replace('_', "-");
    let mut parts = tag.split('-');
    let primary = parts.next().unwrap_or_default();
    let ok = (2..=3).contains(&primary.len())
        && primary.bytes().all(|b| b.is_ascii_alphabetic())
        && parts
            .all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
        && tag.len() <= 35;
    if !ok {
        return Err(Error::Invalid);
    }
    Ok(match tag.split_once('-') {
        Some((a, b)) => format!("{}-{b}", a.to_ascii_lowercase()),
        None => tag.to_ascii_lowercase(),
    })
}
fn timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 20
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'Z',
            _ => c.is_ascii_digit(),
        })
}
fn rule(find: &str, with: &str, regex: bool, ignore_case: bool) -> Result<Rule> {
    if find.is_empty() || find.len() > 2048 || with.len() > 1024 {
        return Err(Error::Invalid);
    }
    let pattern = if regex {
        find.to_owned()
    } else {
        regex::escape(find)
    };
    let re = RegexBuilder::new(&pattern)
        .case_insensitive(ignore_case)
        .multi_line(true)
        .size_limit(2 << 20)
        .dfa_size_limit(2 << 20)
        .nest_limit(64)
        .build()
        .map_err(|_| Error::Invalid)?;
    // A pattern that matches nothing would insert text everywhere.
    if re.is_match("") {
        return Err(Error::Invalid);
    }
    Ok(Rule {
        re,
        with: with.to_owned(),
        expand: regex,
    })
}

impl Options {
    pub(super) fn parse(value: &Value) -> Result<Self> {
        let empty = Map::new();
        let map = match value {
            Value::Null => &empty,
            Value::Object(m) => m,
            _ => return Err(Error::Invalid),
        };
        let cleanup = flag(map, "cleanup")?.unwrap_or(false);
        let toggle = |key: &str| -> Result<bool> { Ok(flag(map, key)?.unwrap_or(cleanup)) };
        let normalize = match string(map, "normalize", 8)?.as_deref() {
            None => {
                if cleanup {
                    Normal::Nfc
                } else {
                    Normal::None
                }
            }
            Some("none") => Normal::None,
            Some("nfc") => Normal::Nfc,
            Some("nfkc") => Normal::Nfkc,
            _ => return Err(Error::Invalid),
        };
        let quotes = match string(map, "quotes", 8)?.as_deref() {
            None | Some("keep") => Quotes::Keep,
            Some("smart") => Quotes::Smart,
            Some("straight") => Quotes::Straight,
            _ => return Err(Error::Invalid),
        };
        let encoding = match string(map, "encoding", 40)? {
            None => None,
            Some(s) if s.eq_ignore_ascii_case("auto") => None,
            Some(s) => Some(Encoding::for_label(s.as_bytes()).ok_or(Error::Invalid)?),
        };
        let mut rules = Vec::new();
        if matches!(map.get("find"), Some(Value::String(s)) if s.is_empty()) {
            return Err(Error::Invalid);
        }
        if let Some(find) = string(map, "find", 2048)? {
            let with = match map.get("replace") {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(s)) => s.clone(),
                _ => return Err(Error::Invalid),
            };
            rules.push(rule(
                &find,
                &with,
                flag(map, "regex")?.unwrap_or(false),
                flag(map, "ignore_case")?.unwrap_or(false),
            )?);
        }
        match map.get("rules") {
            None | Some(Value::Null) => {}
            Some(Value::Array(list)) if list.len() <= 64 => {
                for item in list {
                    let m = item.as_object().ok_or(Error::Invalid)?;
                    let find = string(m, "find", 2048)?.ok_or(Error::Invalid)?;
                    let with = match m.get("replace") {
                        None | Some(Value::Null) => "",
                        Some(Value::String(s)) => s,
                        _ => return Err(Error::Invalid),
                    };
                    rules.push(rule(
                        &find,
                        with,
                        flag(m, "regex")?.unwrap_or(false),
                        flag(m, "ignore_case")?.unwrap_or(false),
                    )?);
                }
            }
            _ => return Err(Error::Invalid),
        }
        if rules.len() > 64 {
            return Err(Error::Invalid);
        }
        let modified = string(map, "modified", 20)?;
        if modified.as_deref().is_some_and(|m| !timestamp(m)) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            title: string(map, "title", 500)?,
            author: string(map, "author", 500)?,
            language: string(map, "language", 35)?.map(language).transpose()?,
            encoding,
            keep_lines: flag(map, "keep_lines")?.unwrap_or(false),
            flat: flag(map, "flat")?.unwrap_or(false),
            headings: flag(map, "headings")?,
            hierarchy: flag(map, "hierarchy")?.unwrap_or(true),
            caps_headings: flag(map, "caps_headings")?.unwrap_or(false),
            detect: flag(map, "detect")?.unwrap_or(true),
            normalize,
            dehyphenate: toggle("dehyphenate")?,
            remove_headers: toggle("remove_headers")?,
            remove_numbers: toggle("remove_numbers")?,
            reflow: toggle("reflow")?,
            collapse: toggle("collapse_spaces")?,
            quotes,
            rules,
            chapters: chapters::parse(map.get("chapters").unwrap_or(&Value::Null))?,
            split_level: number(map, "split_level", 1, 6)?.unwrap_or(2) as u8,
            max_file_bytes: number(map, "max_file_bytes", 16 << 10, 8 << 20)?.unwrap_or(384 << 10)
                as usize,
            modified,
            identifier: string(map, "identifier", 200)?,
        })
    }
    /// Raw text always gets a table of contents unless title-only is requested.
    pub(super) fn detect_text(&self) -> bool {
        !self.flat && self.headings.unwrap_or(true)
    }
    /// EPUB contents are preserved unless a rebuild is requested.
    pub(super) fn rebuild_toc(&self) -> bool {
        if self.flat {
            self.headings != Some(false)
        } else {
            self.headings.unwrap_or(!self.chapters.is_empty())
        }
    }
    pub(super) fn text_edits(&self) -> bool {
        self.normalize != Normal::None
            || self.dehyphenate
            || self.quotes != Quotes::Keep
            || !self.rules.is_empty()
    }
}
