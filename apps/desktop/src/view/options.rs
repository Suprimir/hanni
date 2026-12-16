use super::*;
use serde_json::{Map, Number, Value};
use std::collections::HashMap;

pub(super) const CATEGORIES: &[&str] = &[
    "Appearance",
    "Text cleanup",
    "Contents",
    "Images",
    "Metadata",
    "PDF & comics",
];

#[derive(Clone, Copy)]
enum Kind {
    Int(i64, i64),
    Float(f64, f64),
    Text,
    Multi,
    Color,
    Path,
    Lang,
    Isbn,
    Tags,
}
#[derive(Clone, Copy)]
struct Field {
    key: &'static str,
    name: &'static str,
    help: &'static str,
    hint: &'static str,
    kind: Kind,
}
#[derive(Clone, Copy)]
enum Item {
    Choice(
        &'static str,
        &'static str,
        &'static str,
        &'static [(&'static str, &'static str)],
    ),
    Flag(&'static str, &'static str, &'static str),
    Field(Field),
}
const fn f(
    key: &'static str,
    name: &'static str,
    hint: &'static str,
    help: &'static str,
    kind: Kind,
) -> Item {
    Item::Field(Field {
        key,
        name,
        help,
        hint,
        kind,
    })
}

const STYLE: Item = Item::Choice(
    "style",
    "Style",
    "Original keeps the book's own look. Optimized applies Hanni's readable defaults. Custom unlocks every setting below.",
    &[
        ("original", "Original"),
        ("optimized", "Optimized"),
        ("custom", "Custom"),
    ],
);
const CUSTOM: &[Item] = &[
    f(
        "font",
        "Font family",
        "Georgia",
        "Font name or comma-separated list.",
        Kind::Text,
    ),
    f(
        "font_path",
        "Font file",
        "/path/to/font.ttf",
        "Optional font file to embed.",
        Kind::Path,
    ),
    f(
        "font_size",
        "Font size",
        "100",
        "Percent of the reader's size, 50–300.",
        Kind::Float(50., 300.),
    ),
    f(
        "line_height",
        "Line height",
        "1.5",
        "Multiplier, 0.8–3.",
        Kind::Float(0.8, 3.),
    ),
    f(
        "letter_spacing",
        "Letter spacing",
        "0",
        "In em, -0.2–1.",
        Kind::Float(-0.2, 1.),
    ),
    f(
        "word_spacing",
        "Word spacing",
        "0",
        "In em, -0.5–2.",
        Kind::Float(-0.5, 2.),
    ),
    f(
        "indent",
        "First-line indent",
        "1.5",
        "In em, 0–5.",
        Kind::Float(0., 5.),
    ),
    f(
        "paragraph_spacing",
        "Paragraph spacing",
        "0.5",
        "In em, 0–4.",
        Kind::Float(0., 4.),
    ),
    Item::Choice(
        "align",
        "Alignment",
        "Text alignment inside paragraphs.",
        &[
            ("left", "Left"),
            ("right", "Right"),
            ("center", "Center"),
            ("justify", "Justify"),
        ],
    ),
    f(
        "margins",
        "Margins",
        "5",
        "In em, 0–10.",
        Kind::Float(0., 10.),
    ),
    f(
        "color",
        "Text color",
        "#222222",
        "Hex color such as #222 or #1a1a1a.",
        Kind::Color,
    ),
    f(
        "background",
        "Background",
        "#fffefa",
        "Hex color for the page.",
        Kind::Color,
    ),
    Item::Flag("hyphens", "Hyphenation", "Break long words at line ends."),
    Item::Flag(
        "strip_fonts",
        "Remove embedded fonts",
        "Use the reader's font instead of the book's.",
    ),
];
const CLEANUP: &[Item] = &[
    Item::Choice(
        "quotes",
        "Quotation marks",
        "Choose how quotation marks are written.",
        &[
            ("keep", "Keep"),
            ("smart", "Smart"),
            ("straight", "Straight"),
        ],
    ),
    Item::Choice(
        "normalize",
        "Unicode",
        "Normalize equivalent characters.",
        &[("none", "None"), ("nfc", "NFC"), ("nfkc", "NFKC")],
    ),
    Item::Flag(
        "dehyphenate",
        "Join divided words",
        "Repair hyphens at line breaks.",
    ),
    Item::Flag(
        "remove_headers",
        "Remove recurring headers",
        "Find repeated lines around page breaks.",
    ),
    Item::Flag(
        "remove_numbers",
        "Remove page numbers",
        "Remove isolated page numbers.",
    ),
    Item::Flag(
        "collapse_spaces",
        "Collapse extra spaces",
        "Plain text only.",
    ),
    Item::Flag("ignore_case", "Ignore case", "For find and replace."),
    Item::Flag(
        "cleanup",
        "Clean up text",
        "Fix stray spaces, odd breaks and repeated blank lines.",
    ),
    Item::Flag(
        "keep_lines",
        "Keep line breaks",
        "Preserve single line breaks (poetry, scripts).",
    ),
    Item::Flag(
        "flat",
        "Single section",
        "Use one section instead of detected chapter breaks.",
    ),
    Item::Flag(
        "headings",
        "Detect headings",
        "Turn short title-like lines into chapter headings.",
    ),
    f(
        "encoding",
        "Text encoding",
        "auto",
        "For plain text, e.g. utf-8, windows-1252. Empty detects it.",
        Kind::Text,
    ),
    f(
        "find",
        "Find",
        "text to find",
        "Search every chapter for this text.",
        Kind::Multi,
    ),
    f(
        "replace",
        "Replace with",
        "replacement",
        "Leave empty to delete matches.",
        Kind::Multi,
    ),
    Item::Flag(
        "regex",
        "Find is a regular expression",
        "Treat Find as a pattern.",
    ),
];
const CONTENTS: &[Item] = &[
    Item::Flag("hierarchy", "Nested contents", "Keep heading levels."),
    Item::Flag(
        "caps_headings",
        "Capitalized headings",
        "Recognize uppercase titles.",
    ),
    f(
        "split_level",
        "Split at heading level",
        "2",
        "Plain text, 1 to 6.",
        Kind::Int(1, 6),
    ),
    Item::Flag(
        "use_library",
        "Use library details",
        "Use library metadata, including series, ISBN and tags. Explicit overrides take priority.",
    ),
    Item::Flag(
        "generate_cover",
        "Generate a cover",
        "Create one when the book has none.",
    ),
    Item::Flag(
        "keep_cover",
        "Keep original cover",
        "Do not replace the book's cover.",
    ),
    Item::Flag(
        "keep_images",
        "Keep images",
        "Turn off for a smaller, text-only file.",
    ),
    f(
        "cover_path",
        "Cover image",
        "/path/to/cover.jpg",
        "Use this image as the cover.",
        Kind::Path,
    ),
];
const IMAGES: &[Item] = &[
    f(
        "width",
        "Maximum width",
        "1264",
        "Pixels, 16–10000. Empty keeps the size.",
        Kind::Int(16, 8192),
    ),
    f(
        "height",
        "Maximum height",
        "1680",
        "Pixels, 16–10000. Empty keeps the size.",
        Kind::Int(16, 8192),
    ),
    f(
        "quality",
        "Quality",
        "85",
        "1 smallest – 100 best.",
        Kind::Int(1, 100),
    ),
    Item::Choice(
        "image_format",
        "Image format",
        "File type for converted images.",
        &[("jpeg", "JPEG"), ("png", "PNG"), ("webp", "WebP")],
    ),
    Item::Flag("grayscale", "Grayscale", "Best for e-ink screens."),
    f(
        "contrast",
        "Contrast",
        "0",
        "-100 to 100.",
        Kind::Float(-100., 100.),
    ),
    f(
        "gamma",
        "Gamma",
        "1.0",
        "0.2–5. Above 1 brightens midtones.",
        Kind::Float(0.2, 5.),
    ),
    Item::Flag(
        "dither",
        "Dither",
        "Smoother gradients on few-gray screens.",
    ),
    Item::Flag(
        "deduplicate",
        "Remove duplicate images",
        "Store identical images once.",
    ),
];
const META: &[Item] = &[
    f("metadata.title", "Title", "", "", Kind::Text),
    f("metadata.author", "Author", "", "", Kind::Text),
    f("metadata.series", "Series", "", "", Kind::Text),
    f(
        "metadata.volume",
        "Volume",
        "1",
        "Number in the series.",
        Kind::Text,
    ),
    f(
        "metadata.language",
        "Language",
        "en",
        "Code such as en, es-MX.",
        Kind::Lang,
    ),
    f("metadata.publisher", "Publisher", "", "", Kind::Text),
    f(
        "metadata.date",
        "Date",
        "2024-05-01",
        "Year or full date.",
        Kind::Text,
    ),
    f(
        "metadata.isbn",
        "ISBN",
        "",
        "Digits, optional hyphens.",
        Kind::Isbn,
    ),
    f(
        "metadata.tags",
        "Tags",
        "fiction, classic",
        "Comma-separated.",
        Kind::Tags,
    ),
    f("metadata.description", "Description", "", "", Kind::Multi),
];
const COMICS: &[Item] = &[
    Item::Choice(
        "paper",
        "PDF paper size",
        "Page size when making a PDF.",
        &[("A4", "A4"), ("A5", "A5"), ("Letter", "Letter")],
    ),
    f(
        "volume_pages",
        "Pages per CBZ volume",
        "e.g. 100",
        "Leave blank to keep a single archive.",
        Kind::Int(1, 10000),
    ),
    Item::Flag("rtl", "Right-to-left", "Read manga from right to left."),
    Item::Flag("split", "Split spreads", "Cut double pages into two."),
    Item::Flag("crop", "Crop margins", "Trim empty page borders."),
    Item::Flag(
        "webtoon",
        "Webtoon mode",
        "Divide tall strips into screen-sized pages.",
    ),
    f(
        "ocr_confidence",
        "Minimum OCR confidence",
        "40",
        "Discard words below this value, from 0 to 100.",
        Kind::Int(0, 100),
    ),
    Item::Flag(
        "ocr",
        "Recognize text (OCR)",
        "Extract text from scanned PDF pages for reflowable output.",
    ),
    f(
        "ocr_language",
        "OCR language",
        "spa+eng",
        "Tesseract language, e.g. spa, eng or spa+eng.",
        Kind::Text,
    ),
];

fn all() -> impl Iterator<Item = &'static Item> {
    [CUSTOM, CLEANUP, CONTENTS, IMAGES, META, COMICS]
        .into_iter()
        .flatten()
}
fn fields_of() -> impl Iterator<Item = Field> {
    all().filter_map(|i| match i {
        Item::Field(f) => Some(*f),
        _ => None,
    })
}
fn items(cat: usize) -> Vec<Item> {
    match cat {
        0 => vec![STYLE],
        1 => CLEANUP.to_vec(),
        2 => CONTENTS.to_vec(),
        3 => IMAGES.to_vec(),
        4 => META.to_vec(),
        _ => COMICS.to_vec(),
    }
}
fn key_of(i: &Item) -> &'static str {
    match i {
        Item::Choice(k, ..) | Item::Flag(k, ..) => k,
        Item::Field(f) => f.key,
    }
}

fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.').try_fold(v, |v, k| v.get(k))
}
fn put(root: &mut Value, key: &str, v: Option<Value>) {
    if !root.is_object() {
        *root = Value::Object(Map::new());
    }
    let parts: Vec<&str> = key.split('.').collect();
    let mut cur = root;
    for p in &parts[..parts.len() - 1] {
        let o = cur.as_object_mut().unwrap();
        let e = o
            .entry((*p).to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !e.is_object() {
            return; // never overwrite foreign data
        }
        cur = e;
    }
    let o = cur.as_object_mut().unwrap();
    let last = parts[parts.len() - 1];
    match v {
        Some(v) => {
            o.insert(last.to_owned(), v);
        }
        None => {
            o.remove(last);
        }
    }
}
fn number(n: f64) -> String {
    if n.fract() == 0. && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}
fn show(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_f64().map(number).unwrap_or_else(|| n.to_string()),
        Value::Array(a) => a
            .iter()
            .map(|x| {
                x.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| x.to_string())
            })
            .collect::<Vec<_>>()
            .join(", "),
        Value::Null | Value::Bool(_) => String::new(),
        o => o.to_string(),
    }
}

/// Initial text for every text field, from the current options (call when opening or resetting).
pub(crate) fn seed(options: &Value) -> HashMap<String, TextEdit> {
    fields_of()
        .map(|f| {
            (
                f.key.to_owned(),
                TextEdit::new(get(options, f.key).map(show).unwrap_or_default()),
            )
        })
        .collect()
}

fn hex(t: &str) -> Option<String> {
    let h = t.strip_prefix('#')?;
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match h.len() {
        3 => Some(format!(
            "#{}",
            h.chars()
                .flat_map(|c| [c, c])
                .collect::<String>()
                .to_lowercase()
        )),
        6 => Some(format!("#{}", h.to_lowercase())),
        _ => None,
    }
}
/// Ok(None) means "unset"; Err explains why the text is invalid.
fn parse(f: &Field, raw: &str) -> Result<Option<Value>, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Ok(None);
    }
    match f.kind {
        Kind::Int(lo, hi) => {
            let n: i64 = t.parse().map_err(|_| "Enter a whole number".to_owned())?;
            if (lo..=hi).contains(&n) {
                Ok(Some(Value::from(n)))
            } else {
                Err(format!("Use a value from {lo} to {hi}"))
            }
        }
        Kind::Float(lo, hi) => {
            let n: f64 = t
                .replace(',', ".")
                .parse()
                .map_err(|_| "Enter a number".to_owned())?;
            if !n.is_finite() || n < lo || n > hi {
                return Err(format!("Use a value from {} to {}", number(lo), number(hi)));
            }
            Ok(Number::from_f64(n).map(Value::Number))
        }
        Kind::Color => hex(t)
            .map(|c| Some(Value::String(c)))
            .ok_or_else(|| "Use a hex color like #1a1a1a".to_owned()),
        Kind::Lang => {
            if t.len() <= 16
                && t.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            {
                Ok(Some(Value::String(t.to_owned())))
            } else {
                Err("Use a short code such as en or es-MX".to_owned())
            }
        }
        Kind::Isbn => {
            let ok = t.len() <= 20
                && t.chars().all(|c| c.is_ascii_digit() || "-xX ".contains(c))
                && t.chars()
                    .filter(|c| c.is_ascii_digit() || "xX".contains(*c))
                    .count()
                    >= 10;
            if ok {
                Ok(Some(Value::String(t.to_owned())))
            } else {
                Err("An ISBN has 10 or 13 digits".to_owned())
            }
        }
        Kind::Tags => {
            let mut tags: Vec<Value> = Vec::new();
            for p in t.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                if !tags.iter().any(|x| x.as_str() == Some(p)) {
                    tags.push(Value::String(p.to_owned()))
                }
            }
            Ok(Some(Value::Array(tags)))
        }
        Kind::Text | Kind::Multi | Kind::Path => {
            // Find/replace and descriptions keep their exact spacing.
            Ok(Some(Value::String(if matches!(f.kind, Kind::Multi) {
                raw.to_owned()
            } else {
                t.to_owned()
            })))
        }
    }
}
/// Validation messages for fields with unusable text, as (key, message).
pub(crate) fn errors(fields: &HashMap<String, TextEdit>) -> Vec<(String, String)> {
    fields_of()
        .filter_map(|f| {
            let e = parse(&f, &fields.get(f.key)?.text).err()?;
            Some((f.key.to_owned(), e))
        })
        .collect()
}
/// Merge typed fields into the options. Invalid text keeps the previous value; unknown keys survive.
pub(crate) fn collect(options: &Value, fields: &HashMap<String, TextEdit>) -> Value {
    let mut out = if options.is_object() {
        options.clone()
    } else {
        Value::Object(Map::new())
    };
    for f in fields_of() {
        let Some(edit) = fields.get(f.key) else {
            continue;
        };
        if let Ok(v) = parse(&f, &edit.text) {
            put(&mut out, f.key, v)
        }
    }
    out
}

fn note(v: &str, size: f32, color: Color) -> El {
    text(v.to_owned())
        .w_full()
        .font(TextStyle::new(size, 400.).lh(size + 6.))
        .wrap_anywhere()
        .color(color)
}
fn chip(
    id: String,
    name: &str,
    on: bool,
    p: Theme,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    button("chip", name, p, f)
        .key(id)
        .grow(1.)
        .h(34.)
        .fill(if on { p.accent } else { p.pane })
        .border(1., if on { p.accent } else { p.line })
        .child(label(name, 13., if on { p.on } else { p.ink }))
}
fn chips(w: f32, list: Vec<El>) -> El {
    let per = ((w / 96.) as usize).clamp(2, 4);
    let mut out = col().w_full().gap(6.);
    for g in list.chunks(per) {
        let mut r = row().w_full().gap(6.);
        for c in g {
            r = r.child(c.clone());
        }
        for _ in g.len()..per {
            r = r.child(el().grow(1.));
        }
        out = out.child(r)
    }
    out
}
fn set(key: &'static str, v: Option<Value>) -> impl Fn(&mut State, &mut Tx) + 'static {
    move |s, _| {
        put(&mut s.studio.options, key, v.clone());
        if let Some(e) = s.studio.fields.get_mut(key) {
            *e = TextEdit::new(v.as_ref().map(show).unwrap_or_default())
        }
    }
}
fn is_set(s: &State, key: &str) -> bool {
    get(&s.studio.options, key).is_some()
        || s.studio
            .fields
            .get(key)
            .is_some_and(|e| !e.text.trim().is_empty())
}
fn reset_btn(key: &'static str, p: Theme) -> El {
    action("reset", "Reset", p, set(key, None))
        .key(format!("reset-{key}"))
        .h(28.)
}
fn head(name: &str, key: &'static str, set_now: bool, p: Theme) -> El {
    let mut r = row().w_full().gap(8.).center_y().child(
        text(name.to_owned())
            .font(TextStyle::new(15., 550.))
            .color(p.ink)
            .grow(1.),
    );
    if set_now {
        r = r.child(reset_btn(key, p))
    }
    r
}
fn render(s: &State, item: &Item, p: Theme, w: f32) -> El {
    let key = key_of(item);
    let mut c = col().w_full().gap(6.);
    match item {
        Item::Choice(_, name, help, opts) => {
            let cur = get(&s.studio.options, key).and_then(Value::as_str);
            let mut list = vec![chip(
                format!("opt-{key}-default"),
                "Default",
                get(&s.studio.options, key).is_none(),
                p,
                set(key, None),
            )];
            for (v, n) in *opts {
                list.push(chip(
                    format!("opt-{key}-{v}"),
                    n,
                    cur == Some(*v),
                    p,
                    set(key, Some(Value::String((*v).to_owned()))),
                ))
            }
            c = c
                .child(head(name, key, is_set(s, key), p))
                .child(note(help, 12.5, p.soft))
                .child(chips(w, list))
        }
        Item::Flag(_, name, help) => {
            let cur = get(&s.studio.options, key).and_then(Value::as_bool);
            let list = vec![
                chip(
                    format!("opt-{key}-default"),
                    "Default",
                    get(&s.studio.options, key).is_none(),
                    p,
                    set(key, None),
                ),
                chip(
                    format!("opt-{key}-on"),
                    "On",
                    cur == Some(true),
                    p,
                    set(key, Some(Value::Bool(true))),
                ),
                chip(
                    format!("opt-{key}-off"),
                    "Off",
                    cur == Some(false),
                    p,
                    set(key, Some(Value::Bool(false))),
                ),
            ];
            c = c
                .child(head(name, key, is_set(s, key), p))
                .child(note(help, 12.5, p.soft))
                .child(chips(w, list))
        }
        Item::Field(fd) => {
            let blank = TextEdit::default();
            let edit = s.studio.fields.get(fd.key).unwrap_or(&blank);
            let k = fd.key;
            let input = TextInput::new(edit)
                .label(fd.name)
                .placeholder(fd.hint)
                .width(Some(w))
                .on_edit(move |s: &mut State| s.studio.fields.entry(k.to_owned()).or_default())
                .build(&Kit::neutral(s.dark))
                .key(format!("field-{k}"));
            c = c.child(head(fd.name, k, is_set(s, k), p));
            if !fd.help.is_empty() {
                c = c.child(note(fd.help, 12.5, p.soft))
            }
            c = c.child(input);
            if let Err(e) = parse(fd, &edit.text) {
                c = c.child(note(
                    &format!("{e}. The previous value is kept."),
                    12.5,
                    p.rust,
                ))
            }
        }
    }
    c
}

pub(super) fn panel(s: &State, p: Theme, w: f32) -> El {
    let w = w.max(300.);
    let cat = s.studio.category.min(CATEGORIES.len() - 1);
    let mut body = col()
        .w(w)
        .gap(16.)
        .py(8.)
        .child(heading(CATEGORIES[cat], 24., p));
    let blurbs = [
        "How the converted book looks.",
        "Tidy the text and search-and-replace across the book.",
        "What goes into the file besides text.",
        "Resize and tune pictures. Unset values use the converter's defaults.",
        "Override the book's details. Empty fields keep the original.",
        "Page layout for PDFs, manga and scanned pages.",
    ];
    body = body.child(note(blurbs[cat], 14., p.soft));
    let mut list = items(cat);
    if cat == 0 {
        let custom = get(&s.studio.options, "style").and_then(Value::as_str) == Some("custom");
        if custom {
            list.extend(CUSTOM.iter().copied())
        } else {
            body = body.child(note(
                "Choose Custom to set fonts, spacing and colors.",
                13.,
                p.soft,
            ));
        }
    }
    for it in &list {
        body = body.child(render(s, it, p, w))
    }
    let bad = errors(&s.studio.fields)
        .into_iter()
        .filter(|(k, _)| list.iter().any(|i| key_of(i) == k))
        .count();
    if bad > 0 {
        body = body.child(note(
            &format!("{bad} field(s) need attention; invalid values are not applied."),
            13.,
            p.rust,
        ))
    }
    let keys: Vec<&'static str> = list.iter().map(key_of).collect();
    body.child(el().h(1.).fill(p.line)).child(
        action("reset-section", "Reset this section", p, move |s, _| {
            for k in &keys {
                put(&mut s.studio.options, k, None);
                if let Some(e) = s.studio.fields.get_mut(*k) {
                    *e = TextEdit::new("")
                }
            }
        })
        .border(1., p.line),
    )
}
