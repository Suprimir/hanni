//! Strict parsing of the restyle options object into validated, CSS-safe values.
use crate::catalog::{Error, Result};
use serde_json::{Map, Value};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Style {
    Original,
    Optimized,
    Custom,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Format {
    Jpeg,
    Png,
    Webp,
}

impl Format {
    pub(super) fn media(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Webp => "image/webp",
        }
    }
    pub(super) fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Generate {
    No,
    /// Only when the book has no cover (or the cover is being dropped).
    Missing,
    /// Replace any existing cover.
    Always,
}

#[derive(Default, Debug)]
pub(super) struct Images {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub quality: Option<u8>,
    pub grayscale: bool,
    pub contrast: Option<f32>,
    pub format: Option<Format>,
}

impl Images {
    pub(super) fn active(&self) -> bool {
        self.width.is_some()
            || self.height.is_some()
            || self.quality.is_some()
            || self.grayscale
            || self.contrast.is_some_and(|c| c != 0.0)
            || self.format.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(super) enum Change<T> {
    #[default]
    Keep,
    Clear,
    Set(T),
}

#[derive(Default, Debug)]
pub(super) struct Metadata {
    pub title: Change<String>,
    pub author: Change<Vec<String>>,
    pub language: Change<String>,
    pub publisher: Change<String>,
    pub date: Change<String>,
    pub description: Change<String>,
    pub isbn: Change<String>,
    pub series: Change<String>,
    pub volume: Change<String>,
    pub tags: Change<Vec<String>>,
}

impl Metadata {
    pub(super) fn active(&self) -> bool {
        !(self.title == Change::Keep
            && self.author == Change::Keep
            && self.language == Change::Keep
            && self.publisher == Change::Keep
            && self.date == Change::Keep
            && self.description == Change::Keep
            && self.isbn == Change::Keep
            && self.series == Change::Keep
            && self.volume == Change::Keep
            && self.tags == Change::Keep)
    }
}

#[derive(Debug)]
pub(super) struct Options {
    pub style: Style,
    pub font: Option<String>,
    pub font_size: Option<String>,
    pub line_height: Option<String>,
    pub letter_spacing: Option<String>,
    pub word_spacing: Option<String>,
    pub indent: Option<String>,
    pub paragraph_spacing: Option<String>,
    pub align: Option<&'static str>,
    /// Top, right, bottom, left.
    pub margins: [Option<String>; 4],
    pub color: Option<String>,
    pub background: Option<String>,
    pub hyphens: Option<&'static str>,
    pub strip_fonts: bool,
    pub font_path: Option<PathBuf>,
    pub images: Images,
    pub deduplicate: bool,
    pub cover_path: Option<PathBuf>,
    pub generate_cover: Generate,
    pub keep_cover: bool,
    pub keep_images: bool,
    pub metadata: Metadata,
}

fn bad<T>() -> Result<T> {
    Err(Error::Invalid)
}

fn flag(value: &Value) -> Result<bool> {
    value.as_bool().map_or_else(bad, Ok)
}

fn number(value: &Value) -> Option<f64> {
    let n = match value {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

fn text(value: &Value, max: usize) -> Result<String> {
    let s = value.as_str().map_or_else(bad, Ok)?.trim().to_string();
    if s.chars().count() > max
        || s.chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return bad();
    }
    Ok(s)
}

fn show(n: f64) -> String {
    let s = format!("{:.4}", n);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A CSS length. Bare numbers use `default`; `limit` bounds the value in that unit
/// (scaled for px/pt and percentages).
fn length(value: &Value, default: &str, lo: f64, hi: f64) -> Result<String> {
    let (n, unit) = match value {
        Value::Number(_) => (number(value).map_or_else(bad, Ok)?, default.to_string()),
        Value::String(s) => {
            let s = s.trim().to_ascii_lowercase();
            let split = s
                .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-')))
                .unwrap_or(s.len());
            let n: f64 = s[..split].parse().map_err(|_| Error::Invalid)?;
            let unit = if s[split..].is_empty() {
                default.to_string()
            } else {
                s[split..].to_string()
            };
            (n, unit)
        }
        _ => return bad(),
    };
    if !n.is_finite() {
        return bad();
    }
    let scale = match unit.as_str() {
        "em" | "rem" => 1.0,
        "px" | "pt" => 16.0,
        "%" => 100.0,
        _ => return bad(),
    };
    // Bounds are given in em; percentages are relative to 1em = 100%.
    if n < lo * scale || n > hi * scale {
        return bad();
    }
    Ok(format!("{}{}", show(n), unit))
}

fn colour(value: &Value) -> Result<String> {
    let s = value
        .as_str()
        .map_or_else(bad, Ok)?
        .trim()
        .to_ascii_lowercase();
    let hex = s.strip_prefix('#').is_some_and(|h| {
        matches!(h.len(), 3 | 4 | 6 | 8) && h.chars().all(|c| c.is_ascii_hexdigit())
    });
    let named = !s.is_empty()
        && s.len() <= 24
        && s.chars().all(|c| c.is_ascii_lowercase())
        && s != "expression";
    if hex || named { Ok(s) } else { bad() }
}

const GENERIC: [&str; 7] = [
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "inherit",
];

fn family(value: &Value) -> Result<String> {
    let s = text(value, 200)?;
    let mut out = Vec::new();
    for part in s.split(',') {
        let name = part.trim().trim_matches(['"', '\'']).trim();
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        {
            return bad();
        }
        if GENERIC.contains(&name.to_ascii_lowercase().as_str()) {
            out.push(name.to_ascii_lowercase());
        } else {
            out.push(format!("\"{name}\""));
        }
    }
    if out.is_empty() {
        bad()
    } else {
        Ok(out.join(", "))
    }
}

fn int(value: &Value, lo: u32, hi: u32) -> Result<u32> {
    let n = number(value).map_or_else(bad, Ok)?;
    if n.fract() != 0.0 || n < lo as f64 || n > hi as f64 {
        return bad();
    }
    Ok(n as u32)
}

fn file(value: &Value) -> Result<PathBuf> {
    let s = value.as_str().map_or_else(bad, Ok)?;
    if s.is_empty() || s.contains('\0') {
        return bad();
    }
    Ok(PathBuf::from(s))
}

fn change<T>(
    value: &Value,
    parse: impl FnOnce(&Value) -> Result<T>,
    empty: impl Fn(&T) -> bool,
) -> Result<Change<T>> {
    if value.is_null() {
        return Ok(Change::Clear);
    }
    let parsed = parse(value)?;
    Ok(if empty(&parsed) {
        Change::Clear
    } else {
        Change::Set(parsed)
    })
}

fn plain(max: usize) -> impl Fn(&Value) -> Result<String> {
    move |v| text(v, max)
}

fn list(value: &Value, items: usize, each: usize) -> Result<Vec<String>> {
    let raw: Vec<String> = match value {
        Value::Array(a) => a.iter().map(|v| text(v, each)).collect::<Result<_>>()?,
        Value::String(s) => s
            .split(',')
            .map(|p| text(&Value::String(p.into()), each))
            .collect::<Result<_>>()?,
        _ => return bad(),
    };
    let out: Vec<String> = raw.into_iter().filter(|s| !s.is_empty()).collect();
    if out.len() > items {
        return bad();
    }
    Ok(out)
}

pub(in crate::catalog) fn language(value: &Value) -> Result<String> {
    let s = text(value, 35)?;
    let ok = s.is_empty()
        || (s.split('-').enumerate().all(|(i, p)| {
            !p.is_empty()
                && p.len() <= 8
                && p.chars().all(|c| c.is_ascii_alphanumeric())
                && (i > 0 || p.chars().all(|c| c.is_ascii_alphabetic()))
        }) && s
            .split('-')
            .next()
            .is_some_and(|p| (2..=3).contains(&p.len())));
    if ok { Ok(s) } else { bad() }
}

fn date(value: &Value) -> Result<String> {
    let s = text(value, 40)?;
    let b = s.as_bytes();
    let digits =
        |r: std::ops::Range<usize>| b.get(r).is_some_and(|d| d.iter().all(u8::is_ascii_digit));
    let ok = s.is_empty()
        || (digits(0..4)
            && match b.len() {
                4 => true,
                7 => b[4] == b'-' && digits(5..7),
                10 => b[4] == b'-' && b[7] == b'-' && digits(5..7) && digits(8..10),
                _ => {
                    b.len() > 10
                        && b[4] == b'-'
                        && b[7] == b'-'
                        && b[10] == b'T'
                        && digits(5..7)
                        && digits(8..10)
                        && s[11..]
                            .chars()
                            .all(|c| c.is_ascii_digit() || matches!(c, ':' | '.' | 'Z' | '+' | '-'))
                }
            });
    if ok { Ok(s) } else { bad() }
}

pub(in crate::catalog) fn isbn(value: &Value) -> Result<String> {
    let s = text(value, 20)?;
    if s.is_empty() {
        return Ok(s);
    }
    let clean: String = s
        .trim_start_matches("urn:isbn:")
        .chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .collect::<String>()
        .to_ascii_uppercase();
    let digits: Vec<u32> = clean
        .chars()
        .enumerate()
        .map(|(i, c)| match c {
            'X' if i == 9 && clean.len() == 10 => Some(10),
            c => c.to_digit(10),
        })
        .collect::<Option<_>>()
        .map_or_else(bad, Ok)?;
    let valid = match digits.len() {
        10 => {
            digits
                .iter()
                .enumerate()
                .map(|(i, d)| d * (10 - i as u32))
                .sum::<u32>()
                % 11
                == 0
        }
        13 => {
            digits
                .iter()
                .enumerate()
                .map(|(i, d)| if i % 2 == 0 { *d } else { d * 3 })
                .sum::<u32>()
                % 10
                == 0
        }
        _ => false,
    };
    if valid { Ok(clean) } else { bad() }
}

pub(in crate::catalog) fn volume(value: &Value) -> Result<String> {
    let s = match value {
        Value::Number(_) => show(number(value).map_or_else(bad, Ok)?),
        _ => text(value, 12)?,
    };
    let ok = s.is_empty()
        || (s.chars().all(|c| c.is_ascii_digit() || c == '.')
            && s.chars().next().is_some_and(|c| c.is_ascii_digit())
            && s.matches('.').count() <= 1
            && !s.ends_with('.'));
    if ok { Ok(s) } else { bad() }
}

fn metadata(map: &Map<String, Value>) -> Result<Metadata> {
    let mut m = Metadata::default();
    for (key, value) in map {
        match key.as_str() {
            "title" => m.title = change(value, plain(500), String::is_empty)?,
            "author" => m.author = change(value, |v| list(v, 50, 200), Vec::is_empty)?,
            "language" => m.language = change(value, language, String::is_empty)?,
            "publisher" => m.publisher = change(value, plain(300), String::is_empty)?,
            "date" => m.date = change(value, date, String::is_empty)?,
            "description" => m.description = change(value, plain(20_000), String::is_empty)?,
            "isbn" => m.isbn = change(value, isbn, String::is_empty)?,
            "series" => m.series = change(value, plain(300), String::is_empty)?,
            "volume" => m.volume = change(value, volume, String::is_empty)?,
            "tags" => m.tags = change(value, |v| list(v, 100, 200), Vec::is_empty)?,
            _ => return bad(),
        }
    }
    Ok(m)
}

impl Options {
    pub(super) fn parse(value: &Value) -> Result<Self> {
        let empty = Map::new();
        let map = match value {
            Value::Null => &empty,
            Value::Object(map) => map,
            _ => return bad(),
        };
        let mut o = Options {
            style: Style::Original,
            font: None,
            font_size: None,
            line_height: None,
            letter_spacing: None,
            word_spacing: None,
            indent: None,
            paragraph_spacing: None,
            align: None,
            margins: [None, None, None, None],
            color: None,
            background: None,
            hyphens: None,
            strip_fonts: false,
            font_path: None,
            images: Images::default(),
            deduplicate: false,
            cover_path: None,
            generate_cover: Generate::No,
            keep_cover: true,
            keep_images: true,
            metadata: Metadata::default(),
        };
        for (key, v) in map {
            if v.is_null() {
                continue;
            }
            match key.as_str() {
                "style" => {
                    o.style = match v.as_str() {
                        Some("original") => Style::Original,
                        Some("optimized") => Style::Optimized,
                        Some("custom") => Style::Custom,
                        _ => return bad(),
                    }
                }
                "font" => {
                    if v.as_str()
                        .is_some_and(|s| s.trim().eq_ignore_ascii_case("original"))
                    {
                        continue;
                    }
                    o.font = Some(family(v)?)
                }
                "font_size" => o.font_size = Some(length(v, "%", 0.5, 3.0)?),
                "line_height" => {
                    let n = number(v).map_or_else(bad, Ok)?;
                    if !(0.8..=3.0).contains(&n) {
                        return bad();
                    }
                    o.line_height = Some(show(n));
                }
                "letter_spacing" => o.letter_spacing = Some(length(v, "em", -0.2, 1.0)?),
                "word_spacing" => o.word_spacing = Some(length(v, "em", -0.5, 2.0)?),
                "indent" => o.indent = Some(length(v, "em", 0.0, 5.0)?),
                "paragraph_spacing" => o.paragraph_spacing = Some(length(v, "em", 0.0, 4.0)?),
                "align" => {
                    o.align = Some(match v.as_str().map(str::to_ascii_lowercase).as_deref() {
                        Some("left") => "left",
                        Some("right") => "right",
                        Some("center") => "center",
                        Some("justify") => "justify",
                        Some("start") => "start",
                        _ => return bad(),
                    })
                }
                "margins" => match v {
                    Value::Object(sides) => {
                        for (side, sv) in sides {
                            let i = match side.as_str() {
                                "top" => 0,
                                "right" => 1,
                                "bottom" => 2,
                                "left" => 3,
                                _ => return bad(),
                            };
                            o.margins[i] = Some(length(sv, "em", 0.0, 10.0)?);
                        }
                    }
                    _ => {
                        let all = length(v, "em", 0.0, 10.0)?;
                        o.margins = [
                            Some(all.clone()),
                            Some(all.clone()),
                            Some(all.clone()),
                            Some(all),
                        ];
                    }
                },
                "color" => o.color = Some(colour(v)?),
                "background" => o.background = Some(colour(v)?),
                "hyphens" => {
                    o.hyphens = Some(match v {
                        Value::Bool(true) => "auto",
                        Value::Bool(false) => "manual",
                        Value::String(s) => match s.to_ascii_lowercase().as_str() {
                            "auto" => "auto",
                            "manual" => "manual",
                            "none" => "none",
                            _ => return bad(),
                        },
                        _ => return bad(),
                    })
                }
                "strip_fonts" => o.strip_fonts = flag(v)?,
                "font_path" => o.font_path = Some(file(v)?),
                "width" => o.images.width = Some(int(v, 16, 16_384)?),
                "height" => o.images.height = Some(int(v, 16, 16_384)?),
                "quality" => o.images.quality = Some(int(v, 1, 100)? as u8),
                "grayscale" => o.images.grayscale = flag(v)?,
                "contrast" => {
                    let n = number(v).map_or_else(bad, Ok)?;
                    if !(-100.0..=100.0).contains(&n) {
                        return bad();
                    }
                    o.images.contrast = Some(n as f32);
                }
                "image_format" => {
                    o.images.format = match v.as_str().map(str::to_ascii_lowercase).as_deref() {
                        Some("original") => None,
                        Some("jpeg" | "jpg") => Some(Format::Jpeg),
                        Some("png") => Some(Format::Png),
                        Some("webp") => Some(Format::Webp),
                        _ => return bad(),
                    }
                }
                "deduplicate" => o.deduplicate = flag(v)?,
                "cover_path" => o.cover_path = Some(file(v)?),
                "generate_cover" => {
                    o.generate_cover = match v {
                        Value::Bool(true) => Generate::Missing,
                        Value::Bool(false) => Generate::No,
                        Value::String(s) if s.eq_ignore_ascii_case("always") => Generate::Always,
                        _ => return bad(),
                    }
                }
                "keep_cover" => o.keep_cover = flag(v)?,
                "keep_images" => o.keep_images = flag(v)?,
                "metadata" => match v {
                    Value::Object(m) => o.metadata = metadata(m)?,
                    _ => return bad(),
                },
                _ => {}
            }
        }
        if let Some(m) = map.get("metadata")
            && m.is_null()
        {
            o.metadata = Metadata::default();
        }
        Ok(o)
    }

    /// True when no option would change the book.
    pub(super) fn is_noop(&self, has_cover: bool) -> bool {
        self.style != Style::Optimized
            && self.font.is_none()
            && self.font_size.is_none()
            && self.line_height.is_none()
            && self.letter_spacing.is_none()
            && self.word_spacing.is_none()
            && self.indent.is_none()
            && self.paragraph_spacing.is_none()
            && self.align.is_none()
            && self.margins.iter().all(Option::is_none)
            && self.color.is_none()
            && self.background.is_none()
            && self.hyphens.is_none()
            && !self.strip_fonts
            && self.font_path.is_none()
            && !self.images.active()
            && !self.deduplicate
            && self.cover_path.is_none()
            && (self.generate_cover == Generate::No
                || (self.generate_cover == Generate::Missing && has_cover && self.keep_cover))
            && self.keep_cover
            && self.keep_images
            && !self.metadata.active()
    }
}
