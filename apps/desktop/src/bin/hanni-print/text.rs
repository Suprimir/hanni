//! Turns text with styles into lines of a width, with the fonts of the system.
use crate::block::Run;
use krilla::{
    color::rgb,
    geom::{Point, Transform},
    num::NormalizedF32,
    paint::{Fill, Stroke},
    surface::Surface,
    text::{Font, GlyphId, KrillaGlyph, Tag},
};
use parley::{
    Alignment, AlignmentOptions, FontContext, FontFamily, FontFamilyName, FontStyle, FontWeight,
    GenericFamily, Language, Layout, LayoutContext, LineHeight, OverflowWrap, StyleProperty,
};
use std::{collections::HashMap, rc::Rc};

const LINE: f32 = 1.4;

/// Usual fonts with serifs for Chinese, Japanese and Korean on Linux, Windows and macOS.
const JAPANESE: [&str; 5] = [
    "Noto Serif CJK JP",
    "Source Han Serif",
    "Yu Mincho",
    "Hiragino Mincho ProN",
    // Windows always has it, unlike Yu Mincho, and would use the narrow one for menus.
    "Yu Gothic",
];
const SIMPLIFIED: [&str; 4] = [
    "Noto Serif CJK SC",
    "Source Han Serif SC",
    "SimSun",
    "Songti SC",
];
const TRADITIONAL: [&str; 4] = [
    "Noto Serif CJK TC",
    "Source Han Serif TC",
    "PMingLiU",
    "Songti TC",
];
const KOREAN: [&str; 4] = [
    "Noto Serif CJK KR",
    "Source Han Serif K",
    "Batang",
    "AppleMyungjo",
];

/// Instead of Times and Courier, which place the accents of Vietnamese badly.
const MACOS: [&str; 2] = ["Times New Roman", "Menlo"];
/// For signs such as ✓, that the fonts for text may not have.
const SYMBOLS: [&str; 3] = ["Apple Symbols", "Zapf Dingbats", "Segoe UI Symbol"];

/// These languages share characters that each one draws in its own way. The letters that only one
/// has decide, and then the language of the book.
fn asian(text: &str, language: &str) -> &'static [&'static str] {
    let has = |from: char, to: char| text.chars().any(|c| (from..=to).contains(&c));
    if has('\u{3041}', '\u{30ff}') {
        &JAPANESE
    } else if has('\u{ac00}', '\u{d7a3}') {
        &KOREAN
    } else if !has('\u{2e80}', '\u{9fff}') && !has('\u{20000}', '\u{3ffff}') {
        &[]
    } else if language.starts_with("ja") {
        &JAPANESE
    } else if language.starts_with("ko") {
        &KOREAN
    } else if ["zh-tw", "zh-hk", "zh-mo", "zh-hant"]
        .iter()
        .any(|l| language.starts_with(l))
    {
        &TRADITIONAL
    } else {
        &SIMPLIFIED
    }
}

#[derive(Clone, Copy, Default)]
pub struct Style {
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub center: bool,
    /// Space at the side where the text starts, and at the other one.
    pub start: f32,
    pub end: f32,
}

/// Letters of one font, from left to right.
struct Piece {
    font: Font,
    size: f32,
    x: f32,
    glyphs: Vec<KrillaGlyph>,
    text: Rc<str>,
    /// For fonts without their own bold or italic.
    bold: bool,
    skew: Option<f32>,
}

pub struct Line {
    pub height: f32,
    baseline: f32,
    pieces: Vec<Piece>,
    pub links: Vec<Link>,
}

pub struct Link {
    pub target: usize,
    pub left: f32,
    pub right: f32,
}

impl Line {
    pub fn draw(&self, surface: &mut Surface, x: f32, y: f32) {
        for p in &self.pieces {
            let at = Point::from_xy(x + p.x, y + self.baseline);
            surface.set_stroke(p.bold.then(|| Stroke {
                paint: rgb::Color::black().into(),
                width: p.size / 30.0,
                ..Stroke::default()
            }));
            surface.set_fill(Some(Fill {
                paint: rgb::Color::black().into(),
                opacity: NormalizedF32::ONE,
                rule: Default::default(),
            }));
            // A slanted copy of the letters keeps its place on the baseline.
            let slant = p.skew.map_or(0.0, |degrees| degrees.to_radians().tan());
            surface.push_transform(&Transform::from_row(1.0, 0.0, -slant, 1.0, at.x, at.y));
            surface.draw_glyphs(
                Point::from_xy(0.0, 0.0),
                &p.glyphs,
                p.font.clone(),
                &p.text,
                p.size,
                false,
            );
            surface.pop();
        }
    }
}

pub struct Setter {
    fonts: FontContext,
    layouts: LayoutContext<Option<usize>>,
    /// By file, number inside the file and variations.
    used: HashMap<(u64, u32, String), Option<Font>>,
    language: String,
    locale: Option<Language>,
    /// The first fonts of the system of each kind. On Linux the rest of the list has any other.
    serif: Option<String>,
    mono: Option<String>,
    emoji: Option<String>,
}

/// The emojis go before the rest of the fonts, as many have some without colors.
fn family<'a>(
    first: [&'a Option<String>; 2],
    asian: &[&'a str],
    rest: GenericFamily,
) -> FontFamily<'a> {
    let first = first.into_iter().flatten().map(String::as_str);
    let names = first.chain(asian.iter().copied());
    let names = names.map(FontFamilyName::named);
    let symbols = SYMBOLS.map(FontFamilyName::named);
    FontFamily::List(names.chain([rest.into()]).chain(symbols).collect())
}

impl Setter {
    pub fn new(language: &str) -> Option<Self> {
        let mut fonts = FontContext::new();
        // Without fonts the pages would be empty.
        fonts.collection.family_names().next()?;
        let [serif, mono] = MACOS.map(|name| {
            let found = cfg!(target_os = "macos") && fonts.collection.family_id(name).is_some();
            found.then(|| name.to_owned())
        });
        let mut first = |generic| {
            let id = fonts.collection.generic_families(generic).next()?;
            fonts.collection.family_name(id).map(str::to_owned)
        };
        Some(Self {
            serif: serif.or_else(|| first(GenericFamily::Serif)),
            mono: mono.or_else(|| first(GenericFamily::Monospace)),
            emoji: first(GenericFamily::Emoji),
            fonts,
            layouts: LayoutContext::new(),
            used: HashMap::new(),
            language: language.trim().to_ascii_lowercase(),
            // The letters of these languages have no other shapes, and with a language that it does
            // not know fontique asks the system for fonts again in every sentence.
            locale: Language::parse(language.trim())
                .ok()
                .filter(|l| !["en", "es", "fr", "de", "it", "pt"].contains(&l.language())),
        })
    }

    pub fn lines(&mut self, runs: &[Run], style: Style, width: f32) -> Vec<Line> {
        let text: Rc<str> = runs
            .iter()
            .map(|r| r.text.as_str())
            .collect::<String>()
            .into();
        let asian = asian(&text, &self.language);
        let serif = family([&self.serif, &self.emoji], asian, GenericFamily::Serif);
        let mono = family([&self.mono, &self.emoji], asian, GenericFamily::Monospace);
        let mut b = self
            .layouts
            .ranged_builder(&mut self.fonts, &text, 1.0, false);
        b.push_default(serif);
        b.push_default(StyleProperty::FontSize(style.size));
        b.push_default(LineHeight::Absolute(style.size * LINE));
        b.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        b.push_default(StyleProperty::Locale(self.locale));
        if style.bold {
            b.push_default(FontWeight::BOLD);
        }
        if style.italic {
            b.push_default(FontStyle::Italic);
        }
        let mut at = 0;
        for run in runs {
            let range = at..at + run.text.len();
            at = range.end;
            if range.is_empty() {
                continue;
            }
            if run.link.is_some() {
                b.push(StyleProperty::Brush(run.link), range.clone());
            }
            if run.bold {
                b.push(FontWeight::BOLD, range.clone());
            }
            if run.italic {
                b.push(FontStyle::Italic, range.clone());
            }
            if run.mono {
                b.push(mono.clone(), range.clone());
                b.push(StyleProperty::FontSize(style.size * 0.9), range);
            }
        }
        let mut layout: Layout<Option<usize>> = b.build(&text);
        let align = if style.center {
            Alignment::Center
        } else {
            Alignment::Start
        };
        layout.set_alignment(align, AlignmentOptions::default());
        layout.break_all_lines(Some(width - style.start - style.end));
        let left = if layout.is_rtl() {
            style.end
        } else {
            style.start
        };
        layout
            .lines()
            .map(|line| {
                let m = line.metrics();
                let mut x = left + m.offset;
                let mut links = Vec::new();
                Line {
                    height: m.block_max_coord - m.block_min_coord,
                    baseline: m.baseline - m.block_min_coord,
                    pieces: line
                        .runs()
                        .filter_map(|run| self.piece(&run, &text, &mut x, &mut links))
                        .collect(),
                    links,
                }
            })
            .collect()
    }

    fn piece(
        &mut self,
        run: &parley::Run<'_, Option<usize>>,
        text: &Rc<str>,
        x: &mut f32,
        links: &mut Vec<Link>,
    ) -> Option<Piece> {
        let start = *x;
        let size = run.font_size();
        let mut glyphs: Vec<KrillaGlyph> = Vec::new();
        // The letters joined to another one, which has the drawing of all.
        let mut joined: Option<std::ops::Range<usize>> = None;
        let mut first = 0;
        for cluster in run.visual_clusters() {
            let mut range = cluster.text_range();
            if cluster.is_ligature_continuation() {
                if run.is_rtl() {
                    let end = joined.map_or(range.end, |j| j.end);
                    joined = Some(range.start..end);
                } else {
                    for g in &mut glyphs[first..] {
                        g.text_range.end = range.end;
                    }
                }
                continue;
            }
            if let Some(j) = joined.take() {
                range.end = j.end;
            }
            if cluster.is_hard_line_break() {
                continue;
            }
            first = glyphs.len();
            let left = *x;
            for g in cluster.glyphs() {
                *x += g.advance;
                glyphs.push(KrillaGlyph::new(
                    GlyphId::new(g.id),
                    g.advance / size,
                    g.x / size,
                    // Parley measures down, and krilla up.
                    -g.y / size,
                    0.0,
                    range.clone(),
                    None,
                ));
            }
            // Follow the visual order, including bidi text and changes of font.
            if let Some(target) = cluster.style().brush
                && *x > left
            {
                if let Some(last) = links.last_mut()
                    && last.target == target
                    && last.right == left
                {
                    last.right = *x;
                } else {
                    links.push(Link {
                        target,
                        left,
                        right: *x,
                    });
                }
            }
        }
        if glyphs.is_empty() {
            return None;
        }
        let synthesis = run.synthesis();
        let font = run.font();
        let variations: Vec<_> = synthesis
            .variation_settings()
            .map(|(tag, value)| (Tag::new(&tag.to_bytes()), value))
            .collect();
        let key = (font.data.id(), font.index, format!("{variations:?}"));
        let font = self
            .used
            .entry(key)
            .or_insert_with(|| {
                let (data, _) = font.data.clone().into_raw_parts();
                Font::new_variable(data.into(), font.index, &variations)
            })
            .clone()?;
        Some(Piece {
            font,
            size,
            x: start,
            glyphs,
            text: text.clone(),
            bold: synthesis.embolden(),
            skew: synthesis.skew(),
        })
    }
}
