//! Shows a chapter in pages or as a part of its strip, with its highlights and the selection.
//! Offsets in the text are in UTF-16 units of the whole chapter, so they do not depend on its
//! look.
use super::{Done, book::Book, send, style};
use minji::{EpubChapter, EpubLayout, EpubMark, EpubTarget, Rect};
use serde_json::{Value, json};
use std::ops::Range;

/// From here on, places number the pictures instead of the text.
const PICTURE: i64 = 1_500_000_000;
/// What Minji leaves over and under the text, and what continuous reading has under a chapter.
const EDGE: f64 = 18.;
const FLOW_EDGE: f64 = 72.;
/// What two screens in a row share when scrolling by screens.
const OVERLAP: f64 = 42.;
const MAX_WORDS: usize = 4000;
const MAX_WORD_LINES: usize = 8;
const MAX_LINKS: usize = 64;
const MAX_SHOWN_TEXT: usize = 12_000;
const MAX_SELECTION: usize = 4096;
/// How far from its place a highlight can be found again.
const NEAR: usize = 1000;
/// Paper and ink of amber, green, blue, rose and the search result.
const COLORS: [([u8; 3], [u8; 3]); 5] = [
    ([0xff, 0xe1, 0x84], [0x27, 0x21, 0x13]),
    ([0x9f, 0xe1, 0xb6], [0x11, 0x29, 0x1a]),
    ([0xa5, 0xd5, 0xff], [0x10, 0x24, 0x39]),
    ([0xff, 0xb7, 0xce], [0x43, 0x18, 0x2b]),
    ([0x27, 0x66, 0x58], [0xff, 0xff, 0xff]),
];
/// The color of a passing mark, such as a search result.
const PASSING: usize = 5;

fn number(msg: &Value, key: &str) -> f64 {
    msg[key].as_f64().unwrap_or_default()
}

/// The desktop reads places as whole numbers, and does not see one written as `5.0`.
fn whole(n: f64) -> Value {
    if n.fract() == 0. {
        json!(n as i64)
    } else {
        json!(n)
    }
}

struct Sheet {
    path: String,
    /// Its number in the book.
    chapter: usize,
    /// Nothing if it cannot be shown.
    open: Option<EpubChapter>,
    pages: bool,
    /// The place of the strip at the top of the screen, or as many widths as pages before.
    pos: f64,
}

pub struct Renderer {
    book: Book,
    /// The last one is the most recently used.
    sheets: Vec<Sheet>,
}

impl Renderer {
    pub fn new(book: Book) -> Self {
        Self {
            book,
            sheets: vec![],
        }
    }

    fn open(&mut self, path: &str, layout: &EpubLayout, pages: bool) {
        if let Some(at) = self.sheets.iter().position(|sheet| sheet.path == path) {
            let mut sheet = self.sheets.remove(at);
            if let Some(chapter) = &mut sheet.open
                && chapter.layout() != layout
                && chapter.set_layout(layout).is_err()
            {
                sheet.open = None;
            }
            sheet.pages = pages;
            self.sheets.push(sheet);
            return;
        }
        let chapter = (0..self.book.chapter_count())
            .find(|chapter| self.book.chapter_name(*chapter) == Some(path));
        self.sheets.push(Sheet {
            path: path.into(),
            chapter: chapter.unwrap_or_default(),
            open: chapter.and_then(|chapter| self.book.chapter(chapter, layout).ok()),
            pages,
            pos: 0.,
        });
    }

    pub fn answer(&mut self, msg: &Value) -> Done {
        let (width, height) = (number(msg, "w"), number(msg, "h"));
        if !(120. ..=4096.).contains(&width) || !(100. ..=4096.).contains(&height) {
            return Err(4);
        }
        let layout = style::layout(&msg["style"], width, height);
        let pages = msg["style"][1] != 0;
        self.open(msg["path"].as_str().unwrap_or_default(), &layout, pages);
        // Those on screen and one at each side.
        let limit = if msg["flow"] == true {
            msg["shown"].as_u64().unwrap_or(1) as usize + 2
        } else {
            1
        };
        let extra = self.sheets.len().saturating_sub(limit);
        self.sheets.drain(..extra);

        let sheet = self.sheets.last_mut().ok_or(4)?;
        let (info, pixels) = sheet
            .answer(msg, &self.book, width, height)
            .unwrap_or_else(|| blank(msg, &layout));
        send(&info, &pixels)?;
        // The chapters that come next, so reaching them does not have to wait.
        let near = msg["near"].as_array().into_iter().flatten();
        for path in near.filter_map(Value::as_str) {
            self.open(path, &layout, pages);
        }
        Ok(())
    }
}

/// What a chapter that cannot be shown has instead: an empty page, so that the others can still
/// be reached.
fn blank(msg: &Value, layout: &EpubLayout) -> (Value, Vec<u8>) {
    if msg["op"] == "preview" {
        let info = if msg["measure"].as_str().is_some_and(|what| !what.is_empty()) {
            json!({"broken": true})
        } else {
            json!({"count": 1, "boxes": [], "selection": null})
        };
        return (info, vec![]);
    }
    let [red, green, blue] = style::paper(layout);
    let pixels = [red, green, blue, 0xff].repeat((layout.width * layout.height) as usize);
    let info = json!({"blank": [msg["section"]], "words": [], "visible": [], "copies": [],
        "moved": [], "boxes": [], "selection": null, "remaining": 0, "links": [],
        "section": msg["section"], "anchor": msg["anchor"].as_i64().unwrap_or(0).max(0),
        "shift": msg["shift"].as_i64().unwrap_or(0), "pos": 0, "size": layout.height as i64,
        "scroll": 0, "page": 1, "count": 1, "text": "", "top": true, "bottom": true});
    (info, pixels)
}

/// What part of a chapter is on screen. `from` and `to` are in its strip, and `lift` is what
/// takes them to the screen.
#[derive(Clone, Copy)]
struct Seen {
    from: f64,
    to: f64,
    lift: f64,
    width: f64,
    /// A line is in one page or in another, but never cut.
    paged: bool,
}

impl Seen {
    /// The part of a rectangle that is on screen, as left, top, width and height.
    fn cut(&self, r: Rect) -> Option<[f64; 4]> {
        let left = f64::from(r.left).max(0.);
        let right = f64::from(r.right).min(self.width);
        let (mut top, mut bottom) = (f64::from(r.top), f64::from(r.bottom));
        if self.paged {
            let middle = f64::midpoint(top, bottom);
            if middle < self.from || middle >= self.to {
                return None;
            }
        } else {
            (top, bottom) = (top.max(self.from), bottom.min(self.to));
        }
        (right > left && bottom > top).then_some([
            left,
            top - self.lift,
            right - left,
            bottom - top,
        ])
    }

    /// A rectangle of which some part is on screen.
    fn whole(&self, r: Rect) -> Option<[f64; 4]> {
        self.cut(r)?;
        let [left, top, right, bottom] = [r.left, r.top, r.right, r.bottom].map(f64::from);
        Some([left, top - self.lift, right - left, bottom - top])
    }
}

struct Selection {
    range: Range<usize>,
    /// The same in UTF-16 units.
    start: usize,
    end: usize,
    boxes: Vec<[f64; 4]>,
}

struct Mark {
    range: Range<usize>,
    start: i64,
    end: i64,
    color: usize,
}

/// A chapter with the size of the screen where it shows.
struct View<'a> {
    chapter: &'a EpubChapter,
    width: f64,
    height: f64,
    pages: bool,
    flow: bool,
    /// The height of the strip.
    tall: f64,
    step: f64,
    /// The last position.
    end: f64,
    count: i64,
}

impl<'a> View<'a> {
    fn new(chapter: &'a EpubChapter, width: f64, height: f64, pages: bool, flow: bool) -> Self {
        let below = if flow { FLOW_EDGE - EDGE } else { 0. };
        let tall = (f64::from(chapter.height()) + below).ceil();
        let plate =
            chapter.is_fixed() || chapter.pictures().len() == 1 && chapter.text().trim().is_empty();
        let step = if pages {
            width
        } else {
            (height - OVERLAP).max(1.)
        };
        let end = if pages {
            (chapter.page_count() - 1) as f64 * width
        } else if plate && !flow {
            0.
        } else {
            (tall - height).max(0.)
        };
        Self {
            chapter,
            width,
            height,
            pages,
            flow,
            tall,
            step,
            end,
            count: (end / step).ceil() as i64 + 1,
        }
    }

    /// `rows` are those of the screen that this chapter has, or nothing for all.
    fn seen(&self, pos: f64, rows: &Value) -> Seen {
        let chapter = self.chapter;
        if self.pages {
            let page = (pos / self.width).round().max(0.) as usize;
            Seen {
                from: chapter.page_top(page).unwrap_or_default().into(),
                to: chapter.page_top(page + 1).map_or(f64::INFINITY, f64::from),
                lift: chapter.page_origin(page).unwrap_or_default().into(),
                width: self.width,
                paged: true,
            }
        } else {
            Seen {
                from: pos + rows[0].as_f64().unwrap_or_default(),
                to: pos + rows[1].as_f64().unwrap_or(self.height),
                lift: pos,
                width: self.width,
                paged: false,
            }
        }
    }

    /// The whole words between two points of the screen.
    fn select(&self, pick: &Value, seen: Seen) -> Option<Selection> {
        let at: Vec<f64> = pick.as_array()?.iter().filter_map(Value::as_f64).collect();
        let [x, y, u, v] = at[..] else { return None };
        let chapter = self.chapter;
        let point = |x: f64, y: f64| {
            let y = (y + seen.lift).min(seen.to - 0.5).max(seen.from);
            (x as f32, y as f32)
        };
        let (from, to) = (point(x, y), point(u, v));
        let mut range = chapter.select(from, to);
        // A drag can end beside the text, where there is no word: then the closest letter counts.
        let letters = &chapter.text()[range.clone()];
        let middle = |(at, c): (usize, char)| {
            let at = range.start + at;
            let r = *chapter.bounds(at..at + c.len_utf8()).first()?;
            Some((
                f32::midpoint(r.left, r.right),
                f32::midpoint(r.top, r.bottom),
            ))
        };
        let seen_letter = |(_, c): &(usize, char)| !c.is_whitespace();
        let first = letters.char_indices().find(seen_letter).and_then(middle);
        let last = letters.char_indices().rfind(seen_letter).and_then(middle);
        for word in [Some(from), Some(to), first, last]
            .into_iter()
            .flatten()
            .filter_map(|(x, y)| chapter.word_at(x, y))
        {
            // Only the words that the drag touches, not one that ends where it starts.
            if range.is_empty() || word.start < range.end && word.end > range.start {
                range = range.start.min(word.start)..range.end.max(word.end);
            }
        }
        let text = &chapter.text()[range.clone()];
        let from = range.start + text.len() - text.trim_start().len();
        let range = from..from + text.trim().len();
        let [start, end] = [range.start, range.end].map(|at| chapter.utf16_at(at));
        (end > start && end - start <= MAX_SELECTION).then(|| Selection {
            boxes: self.lines(&range, seen),
            range,
            start,
            end,
        })
    }

    fn lines(&self, range: &Range<usize>, seen: Seen) -> Vec<[f64; 4]> {
        let bounds = self.chapter.bounds(range.clone());
        bounds.into_iter().filter_map(|r| seen.cut(r)).collect()
    }

    fn snap(&self, pos: f64) -> f64 {
        if self.pages {
            (pos.max(0.) / self.width).floor() * self.width
        } else {
            pos.round()
        }
    }

    fn page_of(&self, top: f64) -> f64 {
        self.chapter.page_at(top as f32) as f64 * self.width
    }

    /// Where a letter or a picture is.
    fn find(&self, at: i64) -> Option<Rect> {
        let chapter = self.chapter;
        if at >= PICTURE {
            let pictures = chapter.pictures();
            return pictures.get((at - PICTURE) as usize).copied().flatten();
        }
        let from = chapter.byte_at(at.max(0) as usize);
        let next = chapter.text()[from..].chars().next()?.len_utf8();
        chapter.bounds(from..from + next).first().copied()
    }

    /// The position that shows a letter or a picture. `shift` is how much of it is over the
    /// screen, in thousandths of its height.
    fn locate(&self, at: i64, shift: f64) -> f64 {
        let place = self.find(at).or_else(|| {
            // It is not seen: the next that is.
            let at = self.chapter.byte_at(usize::try_from(at).ok()?);
            let top = self.chapter.text_top(at)?;
            Some(Rect {
                left: 0.,
                top,
                right: 1.,
                bottom: top + 1.,
            })
        });
        let Some(r) = place else { return 0. };
        let (top, bottom) = (f64::from(r.top), f64::from(r.bottom));
        if self.pages {
            self.page_of(f64::midpoint(top, bottom))
        } else if shift == 0. {
            self.snap(top - 8.)
        } else {
            self.snap(top + shift / 1000. * (bottom - top))
        }
    }

    /// The position that shows the element with an `id`.
    fn part(&self, id: &str) -> Option<f64> {
        let top = f64::from(self.chapter.part_top(id)?);
        Some(if self.pages {
            self.page_of(top + 1.)
        } else {
            self.snap(top)
        })
    }

    /// Where an operation leads from `pos`.
    fn destination(&self, op: &str, msg: &Value, pos: f64) -> f64 {
        let part = |id: &Value| id.as_str().and_then(|id| self.part(id)).unwrap_or_default();
        let delta = number(msg, "delta");
        match op {
            "layout" => self.saved(msg),
            "last" => self.end,
            "link" => part(&msg["quote"]),
            "start" => part(&msg["fragment"]),
            "proof" => self.step * delta,
            "jump" => {
                // The same share of the chapter that the progress bar shows for a page.
                let share = delta / 10_000.;
                if self.pages {
                    self.step * ((share * self.count as f64).ceil().max(1.) - 1.)
                } else {
                    self.end * share
                }
            }
            "turn" => pos + self.step * delta,
            "scroll" if self.pages => pos + self.step * delta.signum(),
            "scroll" => pos + delta,
            _ => pos,
        }
    }

    /// The position where the reader left the book.
    fn saved(&self, msg: &Value) -> f64 {
        let anchor = msg["anchor"].as_i64().unwrap_or(-1);
        let shift = number(msg, "shift");
        let legacy = number(msg, "legacy");
        let quote = msg["quote"].as_str().unwrap_or_default();
        if anchor == 0 && shift == 0. {
            return 0.;
        }
        if anchor >= 0 {
            return self.locate(anchor, shift);
        }
        if legacy != 0. {
            return legacy;
        }
        if quote.is_empty() {
            return 0.;
        }
        let exact = self.chapter.text().find(quote);
        exact
            .or_else(|| Some(self.chapter.find(quote).first()?.start))
            .map_or(0., |at| self.locate(self.chapter.utf16_at(at) as i64, 0.))
    }

    /// The highlights of this chapter, and the ones whose text is now in another place as their
    /// section, old offsets and new ones.
    fn marks(&self, msg: &Value) -> (Vec<Mark>, Vec<Value>) {
        let chapter = self.chapter;
        let length = chapter.utf16_at(chapter.text().len()) as i64;
        let (mut marks, mut moved) = (vec![], vec![]);
        for mark in msg["marks"].as_array().into_iter().flatten() {
            let [Some(mut start), Some(mut end), Some(color)] = [0, 1, 2].map(|i| mark[i].as_i64())
            else {
                continue;
            };
            if start < 0 || end <= start || !(1..=COLORS.len() as i64).contains(&color) {
                continue;
            }
            let quote = mark[4].as_str().unwrap_or_default();
            if let Some(range) = moved_quote(chapter, start as usize, end as usize, quote) {
                let new = [range.start, range.end].map(|at| chapter.utf16_at(at) as i64);
                moved.push(json!([mark[3], start, end, new[0], new[1]]));
                [start, end] = new;
            }
            if end > length {
                continue;
            }
            marks.push(Mark {
                range: chapter.byte_at(start as usize)..chapter.byte_at(end as usize),
                start,
                end,
                color: color as usize,
            });
        }
        (marks, moved)
    }

    /// The words on screen with their places, so that the desktop can carry them to the next
    /// layout, and the range of the text that they cover.
    fn words(&self, seen: Seen) -> (Vec<Value>, Option<Range<usize>>) {
        let chapter = self.chapter;
        let text = chapter.text();
        let (mut list, mut range) = (vec![], None::<Range<usize>>);
        let Some(from) = chapter.text_at(seen.from as f32) else {
            return (list, range);
        };
        let to = Some(seen.to)
            .filter(|to| to.is_finite())
            .and_then(|to| chapter.text_at(to as f32))
            .unwrap_or(text.len())
            .max(from);
        for word in words(&text[from..to]) {
            let word = from + word.start..from + word.end;
            let id = chapter.utf16_at(word.start) * MAX_WORD_LINES;
            let mut shown = false;
            let lines = chapter.bounds(word.clone()).into_iter().enumerate();
            for (i, line) in lines.take(MAX_WORD_LINES) {
                if let Some([x, y, w, h]) = seen.whole(line) {
                    list.push(json!([id + i, x, y, w, h]));
                    shown = true;
                }
            }
            if shown {
                range = Some(range.map_or(word.start, |r| r.start)..word.end);
            }
            if list.len() > MAX_WORDS {
                break;
            }
        }
        (list, range)
    }

    fn links(&self, number: usize, book: &Book, seen: Seen) -> Vec<Value> {
        let mut links = vec![];
        let mut remaining = MAX_LINKS;
        for link in self.chapter.links() {
            if remaining == 0 {
                break;
            }
            let mut boxes = vec![];
            let mut text = String::new();
            for r in link.bounds {
                let Some(bounds) = seen.whole(r) else {
                    continue;
                };
                boxes.push(bounds);
                // Minji gives one rectangle per line. Keep a single focus
                // target and read its label from the same laid-out text.
                if text.len() < 512 {
                    let y = f32::midpoint(r.top, r.bottom);
                    let range = self.chapter.select((r.left, y), (r.right, y));
                    let line = self.chapter.copy(range).trim();
                    if !line.is_empty() {
                        if !text.is_empty() {
                            text.push(' ');
                        }
                        text.extend(line.chars().take(128));
                    }
                }
                if boxes.len() == remaining {
                    break;
                }
            }
            if boxes.is_empty() {
                continue;
            }
            let target = match book.link(number, &link.reference) {
                Some(EpubTarget::Place(to)) => json!({
                    "chapter": book.chapter_name(to.chapter),
                    "part": to.part.as_deref().unwrap_or_default()
                }),
                Some(EpubTarget::Address(address)) => json!(address),
                _ => continue,
            };
            remaining -= boxes.len();
            links.push(json!({"boxes": boxes, "text": text, "target": target}));
        }
        links
    }

    /// The entry of the contents for a position, in a file with several.
    fn section(&self, msg: &Value, pos: f64) -> Value {
        let mut section = msg["section"].clone();
        if matches!(
            msg["op"].as_str(),
            Some("scroll" | "turn" | "link" | "jump" | "show")
        ) {
            for target in msg["targets"].as_array().into_iter().flatten() {
                let top = target[1].as_str().and_then(|id| self.part(id));
                if top.is_some_and(|top| top <= pos + 1.) {
                    section = target[0].clone();
                }
            }
        }
        if section.is_null() { json!(0) } else { section }
    }

    fn page(&self, pos: f64) -> i64 {
        if pos >= self.end {
            self.count
        } else {
            ((pos / self.step).floor() as i64).max(0) + 1
        }
    }
}

/// Where the quote of a highlight is, if it is no longer at its offsets. Chromium counted a line
/// break twice in a few chapters.
fn moved_quote(
    chapter: &EpubChapter,
    start: usize,
    end: usize,
    quote: &str,
) -> Option<Range<usize>> {
    let text = chapter.text();
    let from = chapter.byte_at(start);
    let letters = |text: &str| -> String {
        text.chars()
            .filter(|c| !c.is_whitespace() && *c != '\u{ad}')
            .collect()
    };
    if quote.is_empty() || letters(&text[from..chapter.byte_at(end)]) == letters(quote) {
        return None;
    }
    let low = chapter.byte_at(start.saturating_sub(NEAR));
    let high = chapter.byte_at(end + NEAR);
    let places = text[low..high].match_indices(quote);
    let at = places
        .map(|(at, _)| low + at)
        .min_by_key(|at| at.abs_diff(from))?;
    Some(at..at + quote.len())
}

/// The words of a text, or its letters in scripts without spaces.
fn words(text: &str) -> Vec<Range<usize>> {
    let single = |c: char| {
        matches!(c, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}'
            | '\u{ff00}'..='\u{ffef}')
    };
    let (mut out, mut start) = (vec![], None);
    for (i, c) in text.char_indices() {
        if c.is_whitespace() || single(c) {
            out.extend(start.take().map(|start| start..i));
            if !c.is_whitespace() {
                out.push(i..i + c.len_utf8());
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    out.extend(start.map(|start| start..text.len()));
    out
}

impl Sheet {
    /// Nothing if the chapter cannot be shown.
    fn answer(
        &mut self,
        msg: &Value,
        book: &Book,
        width: f64,
        height: f64,
    ) -> Option<(Value, Vec<u8>)> {
        let flow = msg["flow"] == true;
        let op = msg["op"].as_str().unwrap_or_default();
        let chapter = self.open.as_mut()?;
        let view = View::new(chapter, width, height, self.pages, flow);
        let selection = view.select(&msg["pick"], view.seen(self.pos, &msg["view"]));
        let picked = selection.as_ref().map(|s| {
            let quote = &view.chapter.text()[s.range.clone()];
            json!([s.start, s.end, quote])
        });
        let boxes = selection
            .as_ref()
            .map_or(&[][..], |selection| &selection.boxes);
        if op == "preview" {
            let measure = msg["measure"].as_str().unwrap_or_default();
            let info = if msg["countOnly"] == true {
                json!({"count": view.count})
            } else if measure.is_empty() {
                json!({"boxes": boxes, "selection": picked})
            } else {
                let pos = view.destination(measure, msg, self.pos).round();
                json!({"pos": pos as i64, "size": view.tall as i64})
            };
            return Some((info, vec![]));
        }

        let mut rows = Value::Null;
        let pos = if op == "show" {
            let pos = number(msg, "pos");
            rows = json!([(-pos).max(0.), number(msg, "until").min(height)]);
            pos
        } else {
            let pos = view.destination(op, msg, self.pos);
            if pos >= view.end {
                view.end
            } else {
                view.snap(pos).clamp(0., view.end)
            }
        };
        self.pos = pos;
        let (marks, moved) = view.marks(msg);
        let info = if op == "proof" {
            let x = if self.pages { pos } else { 0. };
            json!({"page": view.page(pos), "count": view.count, "proofX": x})
        } else {
            let seen = view.seen(pos, &rows);
            let mut info = report(&view, msg, pos, seen);
            let (mut visible, mut copies) = (vec![], vec![]);
            for mark in marks.iter().filter(|mark| mark.color != PASSING) {
                let lines = view.lines(&mark.range, seen);
                if !lines.is_empty() {
                    let copy = view.chapter.copy(mark.range.clone());
                    visible.push(json!([mark.start, mark.end, lines]));
                    copies.push(json!([mark.start, mark.end, copy]));
                }
            }
            if let Some(s) = &selection {
                copies.push(json!([s.start, s.end, view.chapter.copy(s.range.clone())]));
            }
            info["visible"] = json!(visible);
            info["copies"] = json!(copies);
            info["moved"] = json!(moved);
            info["boxes"] = json!(boxes);
            info["selection"] = json!(picked);
            info["links"] = json!(view.links(self.chapter, book, seen));
            info
        };

        let mut colors: Vec<_> = marks.iter().collect();
        colors.sort_by_key(|mark| mark.color);
        let colors: Vec<_> = colors
            .into_iter()
            .map(|mark| {
                let (paper, ink) = COLORS[mark.color - 1];
                EpubMark {
                    range: mark.range.clone(),
                    paper,
                    ink,
                }
            })
            .collect();
        chapter.set_marks(&colors);
        let image = if self.pages {
            chapter.draw_page((pos / width).round() as usize)
        } else {
            chapter.draw(pos as f32, height as f32)
        };
        Some((info, image.ok()?.rgba().to_vec()))
    }
}

/// What the desktop has to know about the text on screen.
fn report(view: &View, msg: &Value, pos: f64, seen: Seen) -> Value {
    let (chapter, op) = (view.chapter, msg["op"].as_str().unwrap_or_default());
    let text = chapter.text();
    let (mut words, range) = view.words(seen);

    // The first word is the place to come back to, or a picture above it while most of it shows.
    let first = range.as_ref().map(|r| chapter.utf16_at(r.start) as i64);
    let top_of_text = first.and_then(|at| view.find(at)).map(|r| r.top);
    let mut picture = None;
    for (i, place) in chapter.pictures().into_iter().enumerate() {
        let Some(r) = place else { continue };
        let (Some(cut), Some(whole)) = (seen.cut(r), seen.whole(r)) else {
            continue;
        };
        let [x, y, w, h] = whole;
        words.push(json!([-1 - i as i64, x, y, w, h]));
        let room = seen.to.min(seen.from + view.height) - seen.from;
        let most = cut[2] * cut[3] * 2. >= w.min(view.width) * h.min(room);
        if picture.is_none() && most && top_of_text.is_none_or(|top| r.top < top) {
            picture = Some(PICTURE + i as i64);
        }
    }
    let after = match &range {
        Some(range) => range.start,
        None if picture.is_some() => chapter.text_at(seen.to as f32).unwrap_or(text.len()),
        None => 0,
    };

    let asked = msg["anchor"].as_i64().unwrap_or(-1);
    let kept = matches!(op, "layout" | "refresh" | "select") && asked >= 0;
    let found = picture.or(first);
    // A chapter without anything on screen leaves the place to the next one.
    let anchor = match found {
        None if view.flow => -1,
        _ if kept => asked,
        Some(at) if pos != 0. => at,
        _ => 0,
    };
    let mut shift = if kept { number(msg, "shift") } else { 0. };
    if !kept
        && !view.pages
        && (anchor > 0 || view.flow && anchor == 0 && pos != 0.)
        && let Some(r) = view.find(anchor)
    {
        // Zero is for a place without this detail.
        let part = (pos - f64::from(r.top)) / f64::from(r.bottom - r.top) * 1000.;
        shift = if part.round() == 0. { 1. } else { part.round() };
    }

    let shown: String = range
        .map(|range| chapter.copy(range).chars().take(MAX_SHOWN_TEXT).collect())
        .unwrap_or_default();
    let picture_only = shown.trim().is_empty() && words.iter().any(|w| w[0].as_i64() < Some(0));
    json!({
        "words": words,
        "remaining": text[after..].split_whitespace().count(),
        "section": view.section(msg, pos),
        "anchor": anchor,
        "shift": shift as i64,
        "pos": whole(pos),
        "size": view.tall as i64,
        "scroll": if view.pages { json!(0) } else { whole(pos) },
        "page": view.page(pos),
        "count": view.count,
        "text": if picture_only { "Illustration".into() } else { shown },
        "top": pos <= 0.,
        "bottom": pos >= view.end - 1.,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(body: &str) -> EpubChapter {
        let data = crate::book::tests::data(
            &["x.xhtml"],
            &[("x.xhtml", &format!("<html><body>{body}</body></html>"))],
        );
        let mut book = crate::book::read(&mut data.as_slice()).unwrap();
        book.chapter(0, &EpubLayout::default()).unwrap()
    }

    #[test]
    fn finds_a_quote_that_is_no_longer_at_its_offsets() {
        let chapter = chapter("<p>😀 One river.\n Another\u{ad} river, and one more river.</p>");
        let text = chapter.text();
        let find = |start: usize, quote: &str| {
            let end = start + quote.encode_utf16().count();
            moved_quote(&chapter, start, end, quote)
        };
        let at = |byte: usize| chapter.utf16_at(byte);
        let second = text.match_indices("river").nth(1).unwrap().0;
        assert_eq!(find(at(second), "river"), None);
        for wrong in [at(second) - 2, at(second) + 3] {
            assert_eq!(find(wrong, "river"), Some(second..second + 5));
        }
        // Spaces and what is not seen do not matter, and a quote that is not there stays.
        let first = at(text.find("river").unwrap());
        assert_eq!(
            moved_quote(&chapter, first, at(second), "river. Another"),
            None
        );
        assert_eq!(find(first, "boat"), None);
        assert_eq!(find(5000, "river"), None);
    }

    #[test]
    fn words_are_letters_in_scripts_without_spaces() {
        let text = "Two words 日本 a1";
        let found: Vec<_> = words(text).into_iter().map(|word| &text[word]).collect();
        assert_eq!(found, ["Two", "words", "日", "本", "a1"]);
    }
}
