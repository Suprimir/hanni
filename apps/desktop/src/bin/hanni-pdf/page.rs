//! The words of a page and its drawing.
use minji::{Area, Image, PageText, Pdf, Rect, Word};
use std::ops::Range;
use unicode_normalization::char::is_combining_mark;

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

    /// The page in document order, retaining line breaks even when zoomed.
    pub fn page_text(&self) -> &str {
        let end = self.source.words()[..self.offsets.len()]
            .last()
            .map_or(0, |word| word.range.end);
        &self.source.text()[..end]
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

    /// Where an offset of a word is in `source`.
    fn byte(&self, word: usize, offset: usize) -> usize {
        let range = self.source.words()[word].range.clone();
        let mut left = offset.saturating_sub(self.offsets[word].start);
        for (at, c) in self.source.text()[range.clone()].char_indices() {
            if left == 0 {
                return range.start + at;
            }
            left = left.saturating_sub(c.len_utf16());
        }
        range.end
    }

    /// The offset of a place in `source`. Between two words it is the start of the second.
    fn offset(&self, byte: usize) -> usize {
        let words = &self.source.words()[..self.offsets.len()];
        let i = words.partition_point(|word| word.range.end < byte);
        let (Some(word), Some(at)) = (words.get(i), self.offsets.get(i)) else {
            return self.offsets.last().map_or(0, |at| at.end);
        };
        let before = &self.source.text()[word.range.start..byte.max(word.range.start)];
        at.start + before.encode_utf16().count()
    }

    /// The letters between two points of the page, as when dragging from one to the other.
    pub fn between(&self, from: (f32, f32), to: (f32, f32)) -> Option<Range<usize>> {
        let found = self.source.select(from, to);
        let text = self.source.text();
        // A letter and the accents after it go together.
        let accent = |at: &usize| text[*at..].chars().next().is_some_and(is_combining_mark);
        let start = (0..=found.start)
            .rev()
            .filter(|&at| text.is_char_boundary(at))
            .find(|at| !accent(at))?;
        let end = (found.end..=text.len())
            .filter(|&at| text.is_char_boundary(at))
            .find(|at| !accent(at))?;
        let range = self.offset(start)..self.offset(end);
        // Without the spaces at both ends.
        let touched = self.offsets.get(self.touched(&range))?;
        let range = range.start.max(touched.first()?.start)..range.end.min(touched.last()?.end);
        (!range.is_empty()).then_some(range)
    }

    /// The text of a range of offsets.
    pub fn text(&self, range: Range<usize>) -> String {
        let words = self.touched(&range).map(|word| {
            let (start, end) = (self.byte(word, range.start), self.byte(word, range.end));
            &self.source.text()[start..end]
        });
        words.collect::<Vec<_>>().join(" ")
    }

    /// One box per line for a range of offsets, in points.
    pub fn boxes(&self, range: Range<usize>) -> Vec<Rect> {
        let words = self.touched(&range);
        if words.is_empty() {
            return vec![];
        }
        let start = self.byte(words.start, range.start);
        self.source
            .bounds(start..self.byte(words.end - 1, range.end))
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
