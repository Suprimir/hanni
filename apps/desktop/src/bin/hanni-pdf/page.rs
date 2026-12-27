//! The words of a page and its drawing.
use minji::{Area, Image, PageText, Pdf, Rect, Word};
use std::ops::Range;

/// The most text of a page, in UTF-16 units.
const MAX_TEXT: usize = 200_000;

/// Width and height in points.
pub fn size(pdf: &Pdf, page: usize) -> Option<(f64, f64)> {
    let (w, h) = pdf.page_size(page).ok()?;
    let sane = |v: f32| (1. ..=100_000.).contains(&v);
    (sane(w) && sane(h)).then_some((w.into(), h.into()))
}

/// Words joined by one space. Offsets count UTF-16 units, as the notebook stores them.
#[derive(Default)]
pub struct Words {
    source: PageText,
    /// The offsets of each word of `source`. Shorter than its list if the page has too much text.
    offsets: Vec<Range<usize>>,
}

impl Words {
    pub fn read(pdf: &Pdf, page: usize) -> Option<Self> {
        let source = pdf.text(page).ok()?;
        let mut offsets = Vec::with_capacity(source.words().len());
        let mut end = 0;
        for word in source.words() {
            let start = if offsets.is_empty() { 0 } else { end + 1 };
            end = start + source.text()[word.range.clone()].encode_utf16().count();
            offsets.push(start..end);
            if end > MAX_TEXT {
                break;
            }
        }
        Some(Self { source, offsets })
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Range<usize>, &Word, &str)> {
        self.offsets
            .iter()
            .zip(self.source.words())
            .map(|(at, word)| (at, word, &self.source.text()[word.range.clone()]))
    }

    fn touched(&self, range: &Range<usize>) -> Range<usize> {
        let first = self.offsets.partition_point(|at| at.end <= range.start);
        let last = self.offsets.partition_point(|at| at.start < range.end);
        first..last.max(first)
    }

    /// The whole words that a range of offsets touches.
    pub fn text(&self, range: Range<usize>) -> String {
        let words = &self.source.words()[self.touched(&range)];
        let words: Vec<_> = words
            .iter()
            .map(|word| &self.source.text()[word.range.clone()])
            .collect();
        words.join(" ")
    }

    /// One box per line for the words that a range of offsets touches, in points.
    pub fn boxes(&self, range: Range<usize>) -> Vec<Rect> {
        match &self.source.words()[self.touched(&range)] {
            [] => vec![],
            [first, .., last] => self.source.bounds(first.range.start..last.range.end),
            [word] => self.source.bounds(word.range.clone()),
        }
    }

    /// The same as fractions of the page: left, top, width and height. The notebook keeps these.
    pub fn area(&self, range: Range<usize>, (w, h): (f64, f64)) -> Vec<[f64; 4]> {
        self.boxes(range)
            .into_iter()
            .map(|r| {
                let [l, t, r, b] = [r.left, r.top, r.right, r.bottom].map(f64::from);
                [l / w, t / h, (r - l) / w, (b - t) / h]
            })
            .collect()
    }
}

/// Draw a page, or a part of it, over white.
pub fn draw(pdf: &Pdf, page: usize, scale: f64, area: Option<Area>) -> Option<Image> {
    match area {
        Some(area) => pdf.page_area(page, scale as f32, area),
        None => pdf.page(page, scale as f32),
    }
    .ok()
}

/// Draw a whole page as large as fits in a box.
pub fn fitted(pdf: &Pdf, page: usize, w: f64, h: f64) -> Option<Image> {
    let size = size(pdf, page)?;
    draw(pdf, page, (w / size.0).min(h / size.1), None)
}
