use super::*;
use serde_json::{Map, Number, Value};
use std::collections::HashMap;

mod availability;
pub(super) use availability::{Scope, for_book};

#[derive(Clone, Copy)]
enum Kind {
    Int(i64, i64),
    Float(f64, f64),
    Text,
    Multi,
    Color,
    Path,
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
    "Choose Custom to adjust fonts, spacing and colors.",
    &[
        ("original", "Original"),
        ("optimized", "Optimized"),
        ("custom", "Custom"),
    ],
);
const APPEARANCE: &[Item] = &[
    STYLE,
    Item::Choice(
        "paper",
        "Paper size",
        "Choose the size of the printed page.",
        &[("A4", "A4"), ("A5", "A5"), ("Letter", "Letter")],
    ),
    f(
        "font",
        "Font family",
        "Georgia",
        "Font name or comma-separated list.",
        Kind::Text,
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
        "font_path",
        "Font file",
        "/path/to/font.ttf",
        "Optional font file to embed.",
        Kind::Path,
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
    f(
        "encoding",
        "Text encoding",
        "auto",
        "For plain text, e.g. utf-8, windows-1252. Empty detects it.",
        Kind::Text,
    ),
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
        "dehyphenate",
        "Join divided words",
        "Repair hyphens at line breaks.",
    ),
    Item::Flag(
        "collapse_spaces",
        "Collapse extra spaces",
        "Reduce repeated spaces in plain or extracted text.",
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
    Item::Flag("ignore_case", "Ignore case", "For find and replace."),
    Item::Flag(
        "regex",
        "Find is a regular expression",
        "Treat Find as a pattern.",
    ),
];
const CONTENTS: &[Item] = &[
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
        "Plain or extracted text, 1 to 6.",
        Kind::Int(1, 6),
    ),
];
const IMAGES: &[Item] = &[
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
    f(
        "width",
        "Maximum width",
        "1264",
        "Pixels, 16–8192. Empty keeps the size.",
        Kind::Int(16, 8192),
    ),
    f(
        "height",
        "Maximum height",
        "1680",
        "Pixels, 16–8192. Empty keeps the size.",
        Kind::Int(16, 8192),
    ),
    Item::Choice(
        "image_format",
        "Image format",
        "File type for converted images.",
        &[("jpeg", "JPEG"), ("png", "PNG"), ("webp", "WebP")],
    ),
    f(
        "quality",
        "Quality",
        "85",
        "JPEG quality: 1 smallest – 100 best.",
        Kind::Int(1, 100),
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
    Item::Flag(
        "use_library",
        "Use library details",
        "Use supported details from the library unless you override them below.",
    ),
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
        Kind::Text,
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
        Kind::Text,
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
const VOLUMES: &[Item] = &[f(
    "volume_pages",
    "Pages per CBZ volume",
    "e.g. 100",
    "Leave blank to keep a single archive.",
    Kind::Int(1, 10000),
)];
const PAGES: &[Item] = &[
    Item::Flag("rtl", "Right-to-left", "Read manga from right to left."),
    Item::Flag("split", "Split spreads", "Cut double pages into two."),
    Item::Flag("crop", "Crop margins", "Trim empty page borders."),
    Item::Flag(
        "webtoon",
        "Webtoon mode",
        "Divide tall strips into screen-sized pages.",
    ),
];
const OCR: &[Item] = &[
    Item::Flag(
        "ocr",
        "Recognize text (OCR)",
        "Extract text from scanned PDF pages for reflowable output.",
    ),
    f(
        "ocr_confidence",
        "Minimum OCR confidence",
        "40",
        "Discard words below this value, from 0 to 100.",
        Kind::Int(0, 100),
    ),
    f(
        "ocr_language",
        "OCR language",
        "spa+eng",
        "Tesseract language, e.g. spa, eng or spa+eng.",
        Kind::Text,
    ),
];

const CATEGORIES: &[(&str, &[Item])] = &[
    ("Appearance", APPEARANCE),
    ("Text cleanup", CLEANUP),
    ("Contents", CONTENTS),
    ("Images", IMAGES),
    ("Metadata", META),
    ("Page processing", PAGES),
    ("Volumes", VOLUMES),
    ("Text extraction", OCR),
];

fn all() -> impl Iterator<Item = &'static Item> {
    CATEGORIES.iter().flat_map(|(_, items)| items.iter())
}

impl Scope<'_> {
    fn name(&self, cat: usize) -> &'static str {
        if cat == 0 && self.count("paper") > 0 {
            "Page layout"
        } else {
            CATEGORIES[cat].0
        }
    }
    fn items(&self, cat: usize) -> impl Iterator<Item = &'static Item> + '_ {
        CATEGORIES[cat]
            .1
            .iter()
            .filter(|item| self.count(key_of(item)) > 0)
    }
    fn categories(&self) -> impl Iterator<Item = usize> + '_ {
        // Lead with page controls on fixed-layout routes, and keep metadata last.
        [0, 1, 2, 5, 3, 6, 7, 4]
            .into_iter()
            .filter(|&i| self.items(i).next().is_some())
    }
}
fn fields_of() -> impl Iterator<Item = Field> {
    all().filter_map(|i| match i {
        Item::Field(f) => Some(*f),
        _ => None,
    })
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
    let t = if matches!(f.key, "find" | "replace") {
        raw
    } else {
        raw.trim()
    };
    if t.is_empty() {
        return Ok(None);
    }
    let value = match f.kind {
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
    }?;
    if let Some(name) = f.key.strip_prefix("metadata.")
        && let Some(v) = &value
        && !hanni_desktop::catalog::restyle::valid_metadata_field(name, v)
    {
        return Err(match name {
            "language" => "Use a language code such as en or es-MX",
            "isbn" => "Check the ISBN digits and checksum",
            "volume" => "Enter a volume number, e.g. 2 or 2.5",
            "date" => "Use YYYY, YYYY-MM or YYYY-MM-DD",
            _ => "Check the length and characters",
        }
        .to_owned());
    }
    Ok(value)
}
/// Point the user at the first invalid visible field, using its label rather than its storage key.
pub(super) fn validation(s: &State, p: Theme, scope: &Scope<'_>) -> Option<El> {
    for cat in scope.categories() {
        for item in scope.items(cat) {
            let Item::Field(f) = item else { continue };
            let Some(edit) = s.studio.fields.get(f.key) else {
                continue;
            };
            if let Err(msg) = parse(f, &edit.text) {
                let key = f.key;
                return Some(
                    col()
                        .w_full()
                        .gap(8.)
                        .child(note(&format!("{}: {msg}.", f.name), 14., p.rust))
                        .child(
                            action(
                                "fix-field",
                                &format!("Review {} ›", scope.name(cat)),
                                p,
                                move |s, tx| {
                                    s.studio.category = cat;
                                    s.studio.advanced = true;
                                    s.studio.inspector = s.studio.multiple;
                                    tx.scroll_center(format!("field-{key}"));
                                    tx.focus(format!("field-{key}"), true);
                                },
                            )
                            .border(1., p.line),
                        ),
                );
            }
        }
    }
    None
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
fn set(key: &'static str, v: Option<Value>) -> impl Fn(&mut State, &mut Tx) + 'static {
    move |s, _| {
        put(&mut s.studio.options, key, v.clone());
        if let Some(e) = s.studio.fields.get_mut(key) {
            *e = TextEdit::new(v.as_ref().map(show).unwrap_or_default())
        }
    }
}
fn is_set(s: &State, key: &str) -> bool {
    s.studio.fields.get(key).map_or_else(
        || get(&s.studio.options, key).is_some(),
        |e| {
            if matches!(key, "find" | "replace") {
                !e.text.is_empty()
            } else {
                !e.text.trim().is_empty()
            }
        },
    )
}

fn render(s: &State, item: &Item, p: Theme, w: f32, scope: &Scope<'_>, section_count: usize) -> El {
    let key = key_of(item);
    let (name, help) = match item {
        Item::Field(f) => (f.name, f.help),
        Item::Flag(_, n, h) | Item::Choice(_, n, h, _) => (*n, *h),
    };
    let help = match key {
        "font_size" if scope.count("style") == 0 => "50–300%. At 100%, text is 12 pt.",
        "margins" if scope.count("paper") > 0 => "0–10 em. Each em is about 4.23 mm.",
        _ => help,
    };
    let compact =
        matches!(item, Item::Field(f) if !matches!(f.kind,Kind::Multi|Kind::Tags)) && w >= 362.;
    let inline = compact || matches!(item, Item::Flag(..)) && w >= 432.;
    let input_width = if compact {
        (w * 0.46).min(240.)
    } else if inline {
        210.
    } else {
        w
    };
    let mut title = row().w_full().center_y().gap(6.).child(
        text(name.to_owned())
            .font(TextStyle::new(15., 520.))
            .color(p.ink)
            .wrap_anywhere()
            .grow(1.)
            .min_w(0.)
            .shrink(),
    );
    if let Item::Field(f) = item {
        title = title.min_h(23.);
        if matches!(f.kind, Kind::Color)
            && let Some(color) = s
                .studio
                .fields
                .get(key)
                .and_then(|e| hex(e.text.trim()))
                .and_then(|h| u32::from_str_radix(&h[1..], 16).ok())
        {
            title = title.child(
                el().size(17., 17.)
                    .radius(4.)
                    .fill(Color::srgb(color))
                    .border(1., p.line),
            );
        }
        if is_set(s, key) {
            title = title.child(
                action("reset", "Reset", p, set(key, None))
                    .key(format!("reset-{key}"))
                    .label(format!("Reset {name}"))
                    .h(22.)
                    .px(4.),
            );
        }
    }
    let mut details = col()
        .gap(3.)
        .w(if inline { w - input_width - 16. } else { w })
        .child(title);
    let n = scope.count(key);
    if n < section_count {
        details = details.child(note(
            &format!("Applies to {n} of {} books", scope.total()),
            13.,
            p.accent,
        ));
    }
    if !help.is_empty() && (compact || !matches!(item, Item::Field(_))) {
        details = details.child(note(help, 13., p.soft));
    }
    let mut field = if inline {
        row().center_y().gap(16.)
    } else {
        col().gap(7.)
    };
    field = field.w(w).key(format!("setting-{key}")).child(details);
    if let Item::Field(f) = item {
        let blank = TextEdit::default();
        let edit = s.studio.fields.get(key).unwrap_or(&blank);
        let input = TextInput::new(edit)
            .label(f.name)
            .placeholder(f.hint)
            .width(Some(input_width))
            .on_edit(move |s: &mut State| s.studio.fields.entry(key.to_owned()).or_default())
            .build(&Kit::neutral(p.dark))
            .key(format!("field-{key}"));
        if compact {
            let mut control = col().w(input_width).gap(3.).child(input);
            if let Err(e) = parse(f, &edit.text) {
                control = control.child(note(&e, 13., p.rust));
            }
            return field.child(control);
        }
        field = field.child(input);
        if !help.is_empty() {
            field = field.child(note(help, 13., p.soft));
        }
        if let Err(e) = parse(f, &edit.text) {
            field = field.child(note(&e, 13., p.rust));
        }
        return field;
    }
    let choices = match item {
        Item::Choice(_, _, _, choices) => *choices,
        Item::Flag(..) => &[("on", "On"), ("off", "Off")],
        _ => unreachable!(),
    };
    let current = get(&s.studio.options, key);
    let width = input_width;
    let per = if choices.len() == 3 && width < 350. {
        2
    } else {
        ((width / 84.) as usize).max(3).min(choices.len() + 1)
    };
    let mut group = col().gap(4.);
    let mut bar = row().gap(4.);
    for (i, (value, caption)) in std::iter::once(("default", "Default"))
        .chain(choices.iter().copied())
        .enumerate()
    {
        let v = if i == 0 {
            None
        } else if matches!(item, Item::Flag(..)) {
            Some(Value::Bool(value == "on"))
        } else {
            Some(Value::String(value.into()))
        };
        let selected = current == v.as_ref();
        let color = if selected { p.accent } else { p.ink };
        bar = bar.child(
            button("option", &format!("{name}: {caption}"), p, set(key, v))
                .key(format!("opt-{key}-{value}"))
                .description(if selected { "Selected" } else { "Select" })
                .w((width + 4.) / per as f32 - 4.)
                .h(33.)
                .px(4.)
                .fill(if selected { p.selected } else { p.pane })
                .child(label(caption, 14., color)),
        );
        if (i + 1) % per == 0 || i == choices.len() {
            group = group.child(bar);
            bar = row().gap(4.);
        }
    }
    field.child(group)
}

fn section(key: &str) -> Option<&'static str> {
    Some(match key {
        "font" => "Typography",
        "indent" => "Paragraphs & layout",
        "color" => "Colors",
        "hyphens" => "Reading preferences",
        "quotes" => "Punctuation & encoding",
        "cleanup" => "Spacing & line breaks",
        "remove_headers" => "Page cleanup",
        "flat" => "Chapter detection",
        "find" => "Find & replace",
        "hierarchy" => "Table of contents",
        "generate_cover" => "Cover",
        "width" => "Dimensions",
        "image_format" => "Format & compression",
        "grayscale" => "Tone & contrast",
        "metadata.title" => "Book details",
        "metadata.language" => "Publication",
        "metadata.tags" => "Tags & description",
        "paper" => "Page output",
        "rtl" => "Page layout",
        "ocr" => "Scanned pages",
        _ => return None,
    })
}

fn summary(s: &State, scope: &Scope<'_>, cat: usize) -> String {
    let c = &s.studio;
    let opts = &c.options;
    let changes = scope.items(cat).filter(|i| is_set(s, key_of(i))).count()
        + usize::from(
            cat == 2
                && scope.count("chapters") > 0
                && opts["chapters"].as_array().is_some_and(|a| !a.is_empty()),
        );
    let field = |key: &str| {
        c.fields
            .get(key)
            .map(|e| e.text.trim())
            .filter(|v| !v.is_empty())
    };
    match cat {
        0 if scope.count("style") > 0 => match opts["style"].as_str() {
            Some("custom") => "Custom".into(),
            Some("optimized") => "Optimized".into(),
            _ => "Original".into(),
        },
        0 if changes == 0 && scope.count("paper") > 0 => "A4".into(),
        0 if changes == 1 && opts["paper"].is_string() => show(&opts["paper"]),
        3 if changes == 0 => {
            let profile = hanni_desktop::catalog::advanced::PROFILES
                .iter()
                .find(|v| opts["profile"] == v.0 && v.3 > 0);
            profile.map_or_else(|| "Original".into(), |p| format!("{} × {}", p.3, p.4))
        }
        4 if changes == 1 && opts["use_library"] == true => "From library".into(),
        6 => field("volume_pages").map_or_else(|| "Single volume".into(), |n| format!("{n} pages")),
        7 => if opts["ocr"] == true {
            "OCR on"
        } else {
            "OCR off"
        }
        .into(),
        _ if changes == 0 => match cat {
            1 => "Off",
            2 => "Automatic",
            4 => "Original",
            _ => "Default",
        }
        .into(),
        _ if changes == 1 => "1 change".into(),
        _ => format!("{changes} changes"),
    }
}

pub(super) fn accordion(s: &State, p: Theme, w: f32, scope: &Scope<'_>) -> El {
    let c = &s.studio;
    let mut sections = col().w(w);
    for cat in scope.categories() {
        let name = scope.name(cat);
        let open = c.advanced && c.category == cat;
        let value = summary(s, scope, cat);
        let header = button("section", name, p, move |s, tx| {
            let c = &mut s.studio;
            c.advanced = !c.advanced || c.category != cat;
            c.category = cat;
            let key = format!("section-{cat}");
            tx.scroll_into_view(if c.advanced {
                "settings-start".to_string()
            } else {
                key
            });
        })
        .key(format!("section-{cat}"))
        .w(w)
        .h(46.)
        .px(6.)
        .gap(9.)
        .description(format!(
            "{value} · {}",
            if open { "Expanded" } else { "Collapsed" }
        ))
        .child(label(if open { "▾" } else { "▸" }, 15., p.soft))
        .child(label(name, 15., if open { p.accent } else { p.ink }).grow(1.))
        .child(
            label(value, 13., if open { p.accent } else { p.soft })
                .min_w(0.)
                .shrink(),
        );
        let mut bar = row()
            .w(w)
            .center_y()
            .fill(p.paper)
            .sticky_top(0.)
            .child(header.grow(1.).min_w(0.).shrink());
        if open && let Some(reset) = reset_section(s, p, scope) {
            bar = bar.child(reset);
        }
        let mut section = col()
            .w(w)
            .key(format!("group-{cat}"))
            .child(el().w(w).h(1.).fill(p.line))
            .child(bar);
        if open {
            section = section.child(panel(s, p, w, scope));
            section = section.pb(12.);
        }
        sections = sections.child(section);
    }
    sections.child(el().w(w).h(1.).fill(p.line))
}
fn reset_section(s: &State, p: Theme, scope: &Scope<'_>) -> Option<El> {
    let cat = s.studio.category;
    let mut keys: Vec<_> = scope.items(cat).map(key_of).collect();
    if cat == 2 && scope.count("chapters") > 0 {
        keys.push("chapters");
    }
    if keys.iter().any(|k| is_set(s, k)) {
        return Some(
            action("reset-section", "Reset", p, move |s, _| {
                for &key in &keys {
                    put(&mut s.studio.options, key, None);
                    s.studio.fields.remove(key);
                }
            })
            .px(4.)
            .label(format!("Reset {}", scope.name(cat))),
        );
    }

    None
}
fn panel(s: &State, p: Theme, w: f32, scope: &Scope<'_>) -> El {
    let cat = s.studio.category;
    let list: Vec<_> = scope.items(cat).copied().collect();
    let section_count = list
        .iter()
        .map(|item| scope.count(key_of(item)))
        .max()
        .unwrap_or(0);
    let mut body = col().w(w).gap(12.);
    let mut group = col().w(w).gap(12.).key("settings-start");

    if section_count < scope.total() {
        group = group.child(note(
            &format!("Applies to {section_count} of {} books", scope.total()),
            14.,
            p.accent,
        ));
    }
    if cat == 4 {
        group = group.child(note(
            if s.studio.multiple {
                "Filled fields replace details in copies that support them."
            } else {
                "Leave fields blank to keep the book’s existing details."
            },
            14.,
            p.soft,
        ));
    }
    let mut iter = list.iter().peekable();
    while let Some(item) = iter.next() {
        let key = key_of(item);
        if let Some(title) = section(key) {
            group = group.child(label(title, 15., p.accent));
        }
        let paired = matches!(
            (key, iter.peek().map(|next| key_of(next))),
            ("font_size", Some("line_height" | "margins"))
                | ("letter_spacing", Some("word_spacing"))
                | ("indent", Some("paragraph_spacing"))
                | ("color", Some("background"))
                | ("find", Some("replace"))
                | ("width", Some("height"))
                | ("contrast", Some("gamma"))
                | ("metadata.title", Some("metadata.author"))
                | ("metadata.series", Some("metadata.volume"))
                | ("metadata.language", Some("metadata.publisher"))
                | ("metadata.date", Some("metadata.isbn"))
                | ("ocr_confidence", Some("ocr_language"))
        );
        if w >= 600.
            && paired
            && let Some(next) = iter.next()
        {
            let half = (w - 18.) / 2.;
            group = group.child(
                row()
                    .gap(18.)
                    .child(render(s, item, p, half, scope, section_count))
                    .child(render(s, next, p, half, scope, section_count)),
            );
        } else {
            group = group.child(render(s, item, p, w, scope, section_count));
        }
        body = body.child(group);
        group = col().w(w).gap(12.);
    }
    if cat == 2 && scope.count("chapters") > 0 {
        body = body.child(super::studio::chapters(
            s,
            p,
            w,
            scope.count("split_level") > 0,
        ));
    }
    body
}

#[test]
fn settings_navigation_keeps_edits_and_reset_is_local() {
    use rune::{Env, Runtime};
    for width in [320., 960.] {
        let mut s = State::default();
        s.studio.open = true;
        s.studio.target = "epub".into();
        s.studio.options = serde_json::json!({"width": 700});
        s.studio.fields = seed(&s.studio.options);
        let mut rt = Runtime::new(s, library, (width, 720.), Env::new(false, 1.));
        rt.frame(0.);
        let mut click = |key: &str| {
            let [x, y, w, h] = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing {key} at {width}"))
                .target;
            let (x, y) = (x + w / 2., y + h / 2.);
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            for _ in 0..4 {
                rt.frame(0.1);
            }
        };
        click("section-0");
        click("opt-style-custom");
        click("section-0");
        click("section-3");
        click("reset-section");
        click("section-3");
        assert!(!rt.state.studio.advanced);
        assert_eq!(rt.state.studio.page, crate::studio::Page::Start);
        assert!(rt.state.studio.open);
        assert_eq!(rt.state.studio.category, 3);
        let settings = rt.state.studio_settings();
        assert_eq!(settings["style"], "custom");
        assert!(settings.get("width").is_none());
    }
}

#[test]
fn hidden_fields_do_not_block_conversion_or_lose_edits() {
    use serde_json::json;
    let mut s = State::default();
    s.studio.target = "epub".into();
    s.studio.options = json!({"style":"custom","color":"#123456","width":700,"metadata":{"title":"A","isbn":"9780306406157"}});
    s.studio.fields = seed(&s.studio.options);
    s.studio
        .fields
        .insert("width".into(), TextEdit::new("9999"));
    assert!(validation(&s, palette(false), &Scope::new(&s)).is_some());
    s.studio.target = "txt".into();
    let scope = Scope::new(&s);
    assert!(validation(&s, palette(false), &scope).is_none());
    assert_eq!(
        scope
            .categories()
            .map(|i| scope.name(i))
            .collect::<Vec<_>>(),
        ["Text cleanup", "Metadata"]
    );
    assert_eq!(s.studio_settings(), json!({"metadata":{"title":"A"}}));
    s.studio.target = "epub".into();
    assert_eq!(s.studio.fields["width"].text, "9999");
    assert_eq!(s.studio_settings()["metadata"]["isbn"], "9780306406157");
    assert_eq!(s.studio_settings()["color"], "#123456");
}

#[test]
fn pdf_mode_switches_between_extraction_and_page_processing() {
    use serde_json::json;
    let mut settings = json!({"fixed":false,"ocr":true,"ocr_language":"spa","ocr_confidence":70,"crop":true,"paper":"A5","volume_pages":50,"chapters":[]});
    let text = for_book("pdf", "epub", &settings);
    assert_eq!(
        text,
        json!({"fixed":false,"ocr":true,"ocr_language":"spa","ocr_confidence":70,"chapters":[]})
    );
    settings["fixed"] = json!(true);
    assert_eq!(
        for_book("pdf", "epub", &settings),
        json!({"fixed":true,"crop":true})
    );
    assert_eq!(for_book("pdf", "pdf", &settings), json!({"crop":true}));
    assert_eq!(
        for_book("cbr", "cbz", &settings),
        json!({"crop":true,"volume_pages":50})
    );
    settings["ocr"] = json!(false);
    assert_eq!(for_book("pdf", "txt", &settings), json!({"ocr":false}));
}

#[test]
fn print_settings_and_ebook_styles_follow_the_output_writer() {
    use serde_json::json;
    let opts = json!({"style":"custom","font_size":150,"margins":4,"paper":"Letter","color":"#234","metadata":{"tags":["Art"],"publisher":"Press"}});
    for target in ["pdf", "rtf", "docx"] {
        assert_eq!(
            for_book("epub", target, &opts),
            json!({"font_size":150,"margins":4,"paper":"Letter"})
        );
    }
    assert_eq!(for_book("epub", "html", &opts), json!({"font_size":150}));
    for target in ["kepub", "mobi", "fb2"] {
        assert_eq!(
            for_book("epub", target, &opts),
            json!({"metadata":{"publisher":"Press"}})
        );
    }
    assert_eq!(
        for_book("epub", "azw3", &opts)["metadata"],
        opts["metadata"]
    );
}

#[test]
fn live_preview_tracks_effective_edits_and_cancels_obsolete_work() {
    use rune::{Env, Runtime};
    use std::sync::{atomic::Ordering, mpsc};
    let (send, recv) = mpsc::channel();
    let mut s = State {
        jobs: Some(send),
        selected: Some("example".into()),
        ..Default::default()
    };
    s.studio.open = true;
    s.studio.target = "epub".into();
    s.studio.options = serde_json::json!({"style":"custom"});
    let mut rt = Runtime::new(s, library, (1040., 740.), Env::new(false, 1.));
    rt.frame(0.);
    let Job::Studio(crate::studio::Work::Live {
        flag: first,
        defer: false,
        ..
    }) = recv.try_recv().unwrap()
    else {
        panic!()
    };
    rt.update(|s, _| s.studio.advanced = true);
    rt.frame(0.1);
    assert!(recv.try_recv().is_err());
    rt.update(|s, _| {
        s.studio
            .fields
            .insert("font_size".into(), TextEdit::new("140"));
    });
    rt.frame(0.1);
    assert!(first.load(Ordering::Relaxed));
    let Job::Studio(crate::studio::Work::Live {
        req,
        flag: second,
        defer: true,
    }) = recv.try_recv().unwrap()
    else {
        panic!()
    };
    assert_eq!(req.options["font_size"].as_f64(), Some(140.));
    rt.update(|s, _| s.studio.options["align"] = serde_json::json!("justify"));
    rt.frame(0.1);
    assert!(second.load(Ordering::Relaxed));
    let Job::Studio(crate::studio::Work::Live {
        req,
        flag: choice,
        defer: false,
    }) = recv.try_recv().unwrap()
    else {
        panic!()
    };
    assert_eq!(req.options["align"], "justify");
    rt.update(|s, _| s.studio.target = "pdf".into());
    rt.frame(0.1);
    assert!(choice.load(Ordering::Relaxed));
    let Job::Studio(crate::studio::Work::Live {
        req,
        flag: format,
        defer: false,
    }) = recv.try_recv().unwrap()
    else {
        panic!()
    };
    assert_eq!(req.target, "pdf");
    rt.update(|s, _| {
        s.studio
            .fields
            .insert("font_size".into(), TextEdit::new("999"));
    });
    rt.frame(0.1);
    assert!(format.load(Ordering::Relaxed));
    assert!(recv.try_recv().is_err());
}

#[test]
fn editor_preserves_search_spaces_and_checks_metadata_before_queueing() {
    use serde_json::json;
    let mut s = State::default();
    s.studio.target = "epub".into();
    s.studio.options = json!({"find":"  ","replace":" "});
    s.studio.fields = seed(&s.studio.options);
    assert_eq!(s.studio_settings(), s.studio.options);
    for (key, bad, good) in [
        ("metadata.isbn", "9780306406158", "978-0-306-40615-7"),
        ("metadata.language", "123", "es-MX"),
        ("metadata.volume", "two", "2.5"),
        ("metadata.date", "yesterday", "2026-01-03"),
    ] {
        s.studio.fields.insert(key.into(), TextEdit::new(bad));
        assert!(
            validation(&s, palette(false), &Scope::new(&s)).is_some(),
            "{key}"
        );
        s.studio.fields.insert(key.into(), TextEdit::new(good));
        assert!(
            validation(&s, palette(false), &Scope::new(&s)).is_none(),
            "{key}"
        );
    }
}

#[test]
fn paragraph_operations_only_reach_text_inputs() {
    use serde_json::json;
    let opts = json!({"chapters":[{"op":"split","text":"New part"},{"op":"rename","text":"Chapter One","title":"First"}]});
    assert_eq!(for_book("txt", "epub", &opts), opts);
    assert_eq!(for_book("pdf", "epub", &opts), opts);
    assert_eq!(
        for_book("epub", "azw3", &opts)["chapters"],
        json!([opts["chapters"][1]])
    );
    assert!(for_book("cbz", "epub", &opts).get("chapters").is_none());
}
