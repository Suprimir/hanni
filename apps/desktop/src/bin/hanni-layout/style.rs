//! The look that the reader chose, as Minji takes it.
use minji::{EpubLayout, EpubStyle, ReaderStyle};
use serde_json::Value;

/// Light, sepia and dark.
const THEMES: [([u8; 3], [u8; 3]); 3] = [
    ([0xff, 0xfe, 0xfa], [0x28, 0x2b, 0x26]),
    ([0xf6, 0xea, 0xd1], [0x39, 0x2f, 0x21]),
    ([0x20, 0x25, 0x22], [0xee, 0xea, 0xe2]),
];
/// The least space beside the text and the widest that it can be, from small to large margins.
const MARGINS: [(f64, f64); 3] = [(16., 960.), (40., 760.), (76., 610.)];
const LINE_HEIGHTS: [f32; 3] = [1.25, 1.55, 1.9];
const LETTER_SPACES: [f32; 3] = [0., 0.04, 0.09];

/// The options are, in order: the design of the book, pages, size of the letter, without serifs,
/// margins, theme, height of the lines and space between letters.
pub fn layout(options: &Value, width: f64, height: f64) -> EpubLayout {
    let option = |i: usize| options[i].as_u64().unwrap_or_default() as usize;
    let choice = |i: usize| option(i).min(2);
    let (side, widest) = MARGINS[choice(4)];
    let (paper, ink) = THEMES[choice(5)];
    let style = if option(0) != 0 {
        EpubStyle::Book { font_size: 16. }
    } else {
        EpubStyle::Reader(ReaderStyle {
            font_size: option(2) as f32,
            sans_serif: option(3) != 0,
            line_height: LINE_HEIGHTS[choice(6)],
            letter_spacing: LETTER_SPACES[choice(7)],
            hyphens: false,
            paragraph_space: Some(0.65),
            paper,
            ink,
        })
    };
    EpubLayout {
        width: width as f32,
        height: height as f32,
        margin: side.min(width / 5.).max((width - widest) / 2.) as f32,
        scale: 1.,
        style,
    }
}

/// The color of a page without anything on it.
pub fn paper(layout: &EpubLayout) -> [u8; 3] {
    match &layout.style {
        EpubStyle::Reader(style) => style.paper,
        _ => [0xff; 3],
    }
}
