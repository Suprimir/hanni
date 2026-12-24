//! A text layer for comics, stored beside the library and never inside the archive.
//! Coordinates are fractions of a page, so they hold at every zoom and page layout.
use super::{
    Error, Result,
    notebook::{Mark, Matches, fold},
    plates::{self, Block as Found},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
};

/// Left, top, width, height.
pub type Area = [f32; 4];
const VERSION: u8 = 1;
/// The comic helper encodes a position in a page as this plus a fraction in millionths.
const POSITION: i32 = 1_000_000_000;
const MAX_QUOTE: usize = 4096;

#[derive(Clone, Serialize, Deserialize)]
struct Word {
    text: String,
    area: Area,
}

#[derive(Clone, Serialize, Deserialize)]
struct Block {
    lines: Vec<Vec<Word>>,
    /// Written or corrected by the reader, so recognition must not replace it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    edited: bool,
}

#[derive(Serialize, Deserialize)]
struct PageText {
    version: u8,
    languages: String,
    blocks: Vec<Block>,
}

fn union(areas: impl IntoIterator<Item = Area>) -> Area {
    let [l, t, r, b] = areas.into_iter().fold(
        [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        |[l, t, r, b], [x, y, w, h]| [l.min(x), t.min(y), r.max(x + w), b.max(y + h)],
    );
    [l, t, r - l, b - t]
}

impl Word {
    fn inside(&self, areas: &[Area]) -> bool {
        let [x, y, w, h] = self.area;
        areas.iter().any(|&[l, t, aw, ah]| {
            // A little slack absorbs rounding.
            contains(
                [l - 1e-4, t - 1e-4, aw + 2e-4, ah + 2e-4],
                x + w / 2.,
                y + h / 2.,
            )
        })
    }
}

fn hyphenated(text: &str) -> bool {
    text.ends_with('-') && !text.ends_with("--") && text != "-"
}

/// Lay words over the lines the old ones took, each in proportion to its length.
fn spread(old: &[(usize, Word)], new: &[&str]) -> Vec<(usize, Word)> {
    // Break again at a hyphen when the old word was broken there.
    let pieces: Vec<&str> = if old.len() > new.len() {
        new.iter()
            .flat_map(|w| w.split_inclusive('-'))
            .collect::<Vec<_>>()
    } else {
        new.to_vec()
    };
    let slots: Vec<(usize, Area)> = old
        .chunk_by(|a, b| a.0 == b.0)
        .map(|line| match line {
            // Exact, so repeated corrections cannot drift.
            [(i, word)] => (*i, word.area),
            _ => (line[0].0, union(line.iter().map(|w| w.1.area))),
        })
        .collect();
    let size = |text: &str| text.chars().count() as f32 + 1.;
    let total: f32 = pieces.iter().map(|w| size(w)).sum();
    let width: f32 = slots.iter().map(|s| s.1[2]).sum();
    let mut lines: Vec<Vec<&str>> = vec![vec![]; slots.len()];
    let mut done = 0.;
    for word in pieces {
        let middle = (done + size(word) / 2.) / total * width;
        done += size(word);
        let mut end = 0.;
        let line = slots.iter().position(|s| {
            end += s.1[2];
            middle < end
        });
        lines[line.unwrap_or(slots.len() - 1)].push(word);
    }
    let mut out = Vec::new();
    for ((line, [x, y, w, h]), words) in slots.into_iter().zip(lines) {
        let total: f32 = words.iter().map(|w| size(w)).sum();
        let mut at = x;
        for word in words {
            let step = w * size(word) / total;
            out.push((
                line,
                Word {
                    text: word.into(),
                    area: [at, y, step, h],
                },
            ));
            at += step;
        }
    }
    out
}

/// Lines of text the reader typed for an area without any.
fn typed([x, y, w, h]: Area, text: &str) -> Block {
    let words: Vec<&str> = text.split_whitespace().collect();
    // Letters are about 0.6 as wide as a line is tall, on a page 1.45 times taller
    // than wide.
    let letters = text.chars().count() as f32;
    let rows = (0.6 * letters * h * 1.45 / w.max(1e-4)).sqrt().ceil() as usize;
    let rows = rows.clamp(1, words.len().max(1));
    let blank = |i: usize| Word {
        text: String::new(),
        area: [x, y + h * i as f32 / rows as f32, w, h / rows as f32],
    };
    let slots: Vec<_> = (0..rows).map(|i| (i, blank(i))).collect();
    let words = spread(&slots, &words);
    Block {
        lines: words
            .chunk_by(|a, b| a.0 == b.0)
            .map(|line| line.iter().map(|w| w.1.clone()).collect())
            .collect(),
        edited: true,
    }
}

/// Map a page fraction to the frame that shows the page at `page`.
fn place([x, y, w, h]: Area, page: Area) -> Area {
    [
        page[0] + x * page[2],
        page[1] + y * page[3],
        w * page[2],
        h * page[3],
    ]
}

fn contains([l, t, w, h]: Area, x: f32, y: f32) -> bool {
    x >= l && y >= t && x < l + w && y < t + h
}

/// Join lines without splitting names or words hyphenated by the letterer.
fn quote<'a>(lines: impl IntoIterator<Item = Vec<&'a Word>>) -> String {
    let mut out = String::new();
    for word in lines.into_iter().flatten() {
        let hyphenated = out.ends_with('-') && !out.ends_with("--") && !out.ends_with(" -");
        if !out.is_empty() && !hyphenated {
            out.push(' ');
        }
        out.push_str(&word.text);
    }
    out.chars().take(MAX_QUOTE).collect()
}

impl Block {
    fn area(&self) -> Area {
        union(self.lines.iter().flatten().map(|w| w.area))
    }

    fn words(&self) -> impl Iterator<Item = (usize, &Word)> {
        let lines = self.lines.iter().enumerate();
        lines.flat_map(|(i, line)| line.iter().map(move |w| (i, w)))
    }

    /// First and last word whose center lies in one of the areas.
    fn span(&self, areas: &[Area]) -> Option<(usize, usize)> {
        let mut inside = self
            .words()
            .enumerate()
            .filter(|(_, (_, w))| w.inside(areas))
            .map(|(i, _)| i);
        let first = inside.next()?;
        Some((first, inside.last().unwrap_or(first)))
    }

    /// Replace a range of words. Unchanged words keep their exact place.
    fn correct(&mut self, first: usize, last: usize, text: &str) {
        let words: Vec<(usize, Word)> = self.words().map(|(i, w)| (i, w.clone())).collect();
        // A word hyphenated across lines reads as one, both here and in the text field.
        let old: Vec<&[(usize, Word)]> = words[first..=last]
            .chunk_by(|a, _| hyphenated(&a.1.text))
            .collect();
        let new: Vec<&str> = text.split_whitespace().collect();
        let same = |(a, b): &(&&[(usize, Word)], &&str)| {
            quote(std::iter::once(a.iter().map(|w| &w.1).collect())) == **b
        };
        let mut head = old.iter().zip(&new).take_while(same).count();
        let rest = old.len().min(new.len()) - head;
        let mut tail = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(rest)
            .take_while(same)
            .count();
        // An added word shares the place of a neighbor.
        if old.len() == head + tail && new.len() > old.len() {
            if head > 0 {
                head -= 1;
            } else {
                tail -= 1;
            }
        }
        let (old_mid, new_mid) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
        let mut out = words[..first].to_vec();
        out.extend(old[..head].concat());
        if old_mid.len() == new_mid.len() {
            for (place, word) in old_mid.iter().zip(new_mid) {
                out.extend(spread(place, &[*word]));
            }
        } else {
            out.extend(spread(&old_mid.concat(), new_mid));
        }
        out.extend(old[old.len() - tail..].concat());
        out.extend_from_slice(&words[last + 1..]);
        self.lines = out
            .chunk_by(|a, b| a.0 == b.0)
            .map(|line| line.iter().map(|w| w.1.clone()).collect())
            .collect();
        self.edited = true;
    }
}

impl PageText {
    fn new(languages: &str, found: Vec<Found>, w: f64, h: f64) -> Self {
        let round = |v: f64| ((v.clamp(0., 1.) * 1e5).round() / 1e5) as f32;
        let blocks = found
            .into_iter()
            .map(|lines| Block {
                lines: lines
                    .into_iter()
                    .map(|line| {
                        line.into_iter()
                            .map(|word| Word {
                                area: [
                                    round(word.x / w),
                                    round(word.y / h),
                                    round(word.w / w),
                                    round(word.h / h),
                                ],
                                text: word.text,
                            })
                            .collect()
                    })
                    .collect(),
                edited: false,
            })
            .collect();
        Self {
            version: VERSION,
            languages: languages.into(),
            blocks,
        }
    }

    /// Pages with only typed text have not been recognized.
    fn read(&self) -> bool {
        !self.languages.is_empty()
    }

    /// Bring over what the reader wrote, in place of the same text recognized again.
    fn keep_edits(&mut self, old: &PageText) {
        let edits: Vec<_> = old.blocks.iter().filter(|b| b.edited).cloned().collect();
        let places: Vec<Area> = edits
            .iter()
            .flat_map(|b| &b.lines)
            .map(|line| union(line.iter().map(|w| w.area)))
            .collect();
        for block in &mut self.blocks {
            for line in &mut block.lines {
                line.retain(|w| !w.inside(&places));
            }
            block.lines.retain(|line| !line.is_empty());
        }
        self.blocks.retain(|b| !b.lines.is_empty());
        self.blocks.extend(edits);
    }

    /// The text a mark covers: a block and its first and last word.
    fn target(&self, areas: &[Area]) -> Option<(usize, usize, usize)> {
        self.blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| b.span(areas).map(|(first, last)| (i, first, last)))
            .max_by_key(|(_, first, last)| last - first)
    }

    fn correct(&mut self, areas: &[Area], text: &str) {
        match self.target(areas) {
            Some((i, first, last)) => {
                self.blocks[i].correct(first, last, text);
                self.blocks.retain(|b| !b.lines.is_empty());
            }
            None if !text.trim().is_empty() && !areas.is_empty() => {
                self.blocks.push(typed(union(areas.iter().copied()), text));
            }
            None => {}
        }
    }

    fn text(&self) -> String {
        self.blocks
            .iter()
            .map(|b| quote(b.lines.iter().map(|l| l.iter().collect())))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Debug, PartialEq)]
struct Pick {
    page: usize,
    area: Vec<Area>,
    quote: String,
}

impl Pick {
    /// Notes are matched by a start and end. For comics these come from the marked area
    /// instead of the text, so reading the page again cannot move or orphan a note. The
    /// start is also a valid reading position for returning to the note.
    fn range(&self) -> (i32, i32) {
        let [x, y, w, h] = union(self.area.iter().copied());
        let part = |v: f32, scale: f32| (v.clamp(0., 1.) * scale).round() as i32;
        let start = POSITION + part(y, 1e6);
        let end = start + part(x, 999.) * 1_000_000 + part(x + w, 999.) * 1000 + part(y + h, 999.);
        (start, end)
    }
}

/// `points` holds the start and end of a drag in frame pixels. Equal points take the
/// whole bubble. With `area` the drag marks a rectangle of the page instead.
fn pick(
    points: [f32; 4],
    area: bool,
    placed: &[(usize, Area)],
    text: impl Fn(usize) -> Option<Arc<PageText>>,
) -> Option<Pick> {
    let [ax, ay, bx, by] = points;
    let &(page, bounds) = placed.iter().find(|(_, r)| contains(*r, ax, ay))?;
    let text = text(page);
    let blocks = text.as_ref().map_or(&[][..], |t| &t.blocks);
    let target = blocks.iter().filter(|_| !area).find(|b| {
        let [x, y, w, h] = place(b.area(), bounds);
        contains([x - 5., y - 5., w + 10., h + 10.], ax, ay)
    });
    if let Some(block) = target {
        let last = block.lines.iter().map(Vec::len).sum::<usize>() - 1;
        let nearest = |px: f32, py: f32| {
            let distance = |w: &Word| {
                let [x, y, w, h] = place(w.area, bounds);
                let dx = (x - px).max(px - x - w).max(0.);
                let dy = (y - py).max(py - y - h).max(0.);
                dx * dx + dy * dy * 9.
            };
            block
                .lines
                .iter()
                .flatten()
                .enumerate()
                .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
                .map_or(0, |v| v.0)
        };
        let (lo, hi) = if (ax, ay) == (bx, by) {
            (0, last)
        } else {
            let (a, b) = (nearest(ax, ay), nearest(bx, by));
            (a.min(b), a.max(b))
        };
        let mut index = 0;
        let chosen: Vec<Vec<&Word>> = block
            .lines
            .iter()
            .map(|line| {
                line.iter()
                    .filter(|_| {
                        index += 1;
                        (lo..=hi).contains(&(index - 1))
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|line| !line.is_empty())
            .collect();
        return Some(Pick {
            page,
            area: chosen
                .iter()
                .map(|line| union(line.iter().map(|w| w.area)))
                .collect(),
            quote: quote(chosen),
        });
    }
    if !area {
        return None;
    }
    let [l, t, w, h] = bounds;
    let (bx, by) = (bx.clamp(l, l + w), by.clamp(t, t + h));
    if (ax - bx).abs() < 6. || (ay - by).abs() < 6. {
        return None;
    }
    let area = [
        (ax.min(bx) - l) / w,
        (ay.min(by) - t) / h,
        (ax - bx).abs() / w,
        (ay - by).abs() / h,
    ];
    let inside = blocks.iter().flat_map(|b| &b.lines).map(|line| {
        line.iter()
            .filter(|word| {
                let [x, y, w, h] = word.area;
                contains(area, x + w / 2., y + h / 2.)
            })
            .collect()
    });
    Some(Pick {
        page,
        quote: quote(inside),
        area: vec![area],
    })
}

/// What to look for, reduced to letters and digits. Lettering is hyphenated freely and OCR
/// misplaces spaces and apostrophes, so none of those decide a match.
struct Query {
    letters: String,
    /// The reader typed several words, so a match may run across words.
    several: bool,
}

fn plain(text: &str) -> impl Iterator<Item = char> {
    text.chars().flat_map(fold).filter(|c| c.is_alphanumeric())
}

impl Query {
    fn new(text: &str) -> Self {
        Self {
            letters: plain(text).collect(),
            several: text
                .trim_matches(|c: char| !c.is_alphanumeric())
                .contains(|c: char| !c.is_alphanumeric()),
        }
    }

    fn scan(&self, page: usize, text: &PageText, found: &mut Matches) {
        if self.letters.is_empty() {
            return;
        }
        for block in &text.blocks {
            let words: Vec<(usize, &Word)> = block
                .lines
                .iter()
                .enumerate()
                .flat_map(|(line, words)| words.iter().map(move |w| (line, w)))
                .collect();
            let mut letters = String::new();
            let mut owner = Vec::new();
            for (i, (_, word)) in words.iter().enumerate() {
                letters.extend(plain(&word.text));
                owner.resize(letters.len(), i);
            }
            let mut from = 0;
            while let Some(at) = letters[from..].find(&self.letters).map(|i| i + from) {
                let end = at + self.letters.len();
                let (first, last) = (owner[at], owner[end - 1]);
                // "heart" is not in "THE ARTIST", but it is in "HE-" "ART".
                if !self.several && !words[first..last].iter().all(|w| w.1.text.ends_with('-')) {
                    from = at + letters[at..].chars().next().map_or(1, char::len_utf8);
                    continue;
                }
                from = end;
                found.total += 1;
                if found.hits.len() >= 200 {
                    continue;
                }
                let part = |range: &[(usize, &Word)]| {
                    quote(std::iter::once(range.iter().map(|w| w.1).collect()))
                };
                let hit = Pick {
                    page,
                    area: words[first..=last]
                        .chunk_by(|a, b| a.0 == b.0)
                        .map(|line| union(line.iter().map(|w| w.1.area)))
                        .collect(),
                    quote: part(&words[first..=last]),
                };
                let (start, finish) = hit.range();
                found.hits.push(Mark {
                    section: page,
                    start,
                    end: finish,
                    quote: hit.quote,
                    note: part(&words[first.saturating_sub(12)..(last + 19).min(words.len())]),
                    color: 1,
                    area: hit.area,
                });
            }
        }
    }
}

fn tint(frame: &mut [u8], width: usize, [x, y, w, h]: Area, color: u8) {
    const INK: [[u32; 3]; 5] = [
        [0xff, 0xcb, 0x30],
        [0x42, 0xd6, 0x7e],
        [0x50, 0xb6, 0xff],
        [0xff, 0x72, 0x9e],
        [0xff, 0x9a, 0x3c], // The search result just opened.
    ];
    let Some(ink) = INK.get((color as usize).wrapping_sub(1)) else {
        return;
    };
    let height = frame.len() / 4 / width;
    let span = |a: f32, len: f32, max: usize| {
        (a.max(0.).round() as usize).min(max)..((a + len).max(0.).round() as usize).min(max)
    };
    for row in span(y, h, height) {
        for col in span(x, w, width) {
            let pixel = &mut frame[(row * width + col) * 4..][..3];
            // Multiply keeps the lettering and line art legible.
            for (c, ink) in pixel.iter_mut().zip(ink) {
                *c = (u32::from(*c) * (255 * 129 + ink * 126) / (255 * 255)) as u8;
            }
        }
    }
}

/// Shared by every clone of an open comic.
pub(super) struct Lettering {
    dir: PathBuf,
    pages: Mutex<HashMap<usize, Option<Arc<PageText>>>>,
    placed: Mutex<Vec<(usize, Area)>>,
    /// Held while a page is read, changed and stored again.
    writing: Mutex<()>,
}

impl Lettering {
    /// `hash` is the archive's SHA-256: identical copies share their text.
    pub fn new(root: &Path, hash: &str) -> Self {
        Self {
            dir: root.join("text").join(hash),
            pages: Mutex::default(),
            placed: Mutex::default(),
            writing: Mutex::default(),
        }
    }

    fn page(&self, index: usize) -> Option<Arc<PageText>> {
        self.pages
            .lock()
            .unwrap()
            .entry(index)
            .or_insert_with(|| {
                let path = self.dir.join(format!("{index}.json"));
                // A damaged or newer file only means the page must be read again.
                let size = path.metadata().ok()?.len();
                let data = (size <= 4 << 20).then(|| std::fs::read(path).ok())??;
                serde_json::from_slice::<PageText>(&data)
                    .ok()
                    .filter(|p| p.version == VERSION)
                    .filter(|p| {
                        p.blocks.iter().all(|b| {
                            !b.lines.is_empty()
                                && b.lines.iter().all(|l| {
                                    !l.is_empty()
                                        && l.iter()
                                            .all(|w| w.area.iter().all(|v| (0. ..=1.).contains(v)))
                                })
                        })
                    })
                    .map(Arc::new)
            })
            .clone()
    }

    fn save(&self, index: usize, page: PageText) -> Result<()> {
        use std::io::Write;
        std::fs::create_dir_all(&self.dir)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.dir)?;
        file.write_all(&serde_json::to_vec(&page).map_err(|_| Error::Invalid)?)?;
        file.persist(self.dir.join(format!("{index}.json")))
            .map_err(|e| e.error)?;
        self.pages
            .lock()
            .unwrap()
            .insert(index, Some(Arc::new(page)));
        Ok(())
    }

    pub fn recognize(
        &self,
        index: usize,
        page: &plates::Raster,
        languages: &str,
        cancel: &AtomicBool,
    ) -> Result<usize> {
        let engine = crate::addons::Engine::prepare(languages).map_err(Error::Ocr)?;
        let found = plates::lettering(&engine, page, languages, cancel)?;
        let mut text = PageText::new(languages, found, page.w.into(), page.h.into());
        let _writing = self.writing.lock().unwrap();
        if let Some(old) = self.page(index) {
            text.keep_edits(&old);
        }
        let count = text.blocks.len();
        self.save(index, text)?;
        Ok(count)
    }

    /// Replace the text under a mark, or write it where there is none. Empty text
    /// removes it.
    pub fn correct(&self, index: usize, areas: &[Area], text: &str) -> Result<()> {
        let _writing = self.writing.lock().unwrap();
        let old = self.page(index);
        let mut page = PageText {
            version: VERSION,
            languages: old.as_ref().map_or(String::new(), |p| p.languages.clone()),
            blocks: old.map_or(vec![], |p| p.blocks.clone()),
        };
        page.correct(areas, text);
        self.save(index, page)
    }

    /// The text that `correct` would replace.
    pub fn correctable(&self, index: usize, areas: &[Area]) -> String {
        let page = self.page(index);
        page.and_then(|p| {
            let (i, first, last) = p.target(areas)?;
            let words = p.blocks[i].words().skip(first).take(last - first + 1);
            Some(quote(std::iter::once(words.map(|w| w.1).collect())))
        })
        .unwrap_or_default()
    }

    /// All the text under a mark, to refresh its quote.
    pub fn quote(&self, index: usize, areas: &[Area]) -> String {
        self.page(index).map_or(String::new(), |p| {
            quote(
                p.blocks
                    .iter()
                    .flat_map(|b| &b.lines)
                    .map(|line| line.iter().filter(|w| w.inside(areas)).collect()),
            )
        })
    }

    /// Whether this page was already read with these languages.
    pub fn has(&self, index: usize, languages: &str) -> bool {
        self.page(index).is_some_and(|p| p.languages == languages)
    }

    pub fn find(&self, pages: usize, query: &str) -> Matches {
        let query = Query::new(query);
        let mut found = Matches::default();
        for index in 0..pages {
            match self.page(index) {
                Some(text) => {
                    query.scan(index, &text, &mut found);
                    found.skipped += usize::from(!text.read());
                }
                None => found.skipped += 1,
            }
        }
        found
    }

    /// Whether every page shown last has been read.
    pub fn ready(&self) -> bool {
        let placed = self.placed.lock().unwrap().clone();
        !placed.is_empty()
            && placed
                .iter()
                .all(|(i, _)| self.page(*i).is_some_and(|p| p.read()))
    }

    /// Frame positions of the text on the pages shown last.
    pub fn outlines(&self) -> Vec<Area> {
        let placed = self.placed.lock().unwrap().clone();
        placed
            .into_iter()
            .filter_map(|(i, bounds)| Some((self.page(i)?, bounds)))
            .flat_map(|(page, bounds)| {
                page.blocks
                    .iter()
                    .map(|b| place(b.area(), bounds))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn select(&self, msg: &Value, info: &mut Value) {
        let points = serde_json::from_value::<[f32; 4]>(msg["pick"].clone()).ok();
        let placed = self.placed.lock().unwrap().clone();
        let picked = points.and_then(|p| pick(p, msg["area"] == true, &placed, |i| self.page(i)));
        let Some(p) = picked else {
            info["boxes"] = json!([]);
            return;
        };
        let bounds = placed.iter().find(|v| v.0 == p.page).unwrap().1;
        let (start, end) = p.range();
        info["boxes"] = json!(p.area.iter().map(|a| place(*a, bounds)).collect::<Vec<_>>());
        info["selection"] = json!([start, end, p.quote]);
        info["pickPage"] = json!(p.page);
        info["area"] = json!(p.area);
    }

    /// Reply to a drag without rendering the page again.
    pub fn preview(&self, msg: &Value) -> Value {
        let mut info = json!({});
        self.select(msg, &mut info);
        info
    }

    /// Add highlights, the selection and page text to a frame from the comic helper.
    pub fn annotate(&self, msg: &Value, info: &mut Value, frame: &mut [u8]) -> Result<()> {
        let placed: Vec<(usize, Area)> =
            serde_json::from_value(info["placed"].take()).map_err(|_| Error::Comic)?;
        self.placed.lock().unwrap().clone_from(&placed);
        info["words"] = json!(
            placed
                .iter()
                .map(|(i, [x, y, w, h])| json!([i, x, y, w, h]))
                .collect::<Vec<_>>()
        );
        let width = msg["w"].as_u64().unwrap_or(1).max(1) as usize;
        let mut visible = Vec::new();
        for mark in msg["marks"].as_array().into_iter().flatten() {
            let Ok(area) = serde_json::from_value::<Vec<Area>>(mark[4].clone()) else {
                continue;
            };
            let Some((page, bounds)) = placed.iter().find(|p| mark[3] == p.0) else {
                continue;
            };
            let boxes: Vec<_> = area.into_iter().map(|a| place(a, *bounds)).collect();
            for &area in &boxes {
                tint(frame, width, area, mark[2].as_u64().unwrap_or(0) as u8);
            }
            if mark[2] == 5 {
                continue; // A search result is not a saved highlight.
            }
            visible.push(json!([mark[0], mark[1], boxes, page]));
        }
        info["visible"] = json!(visible);
        info["texts"] = json!(self.outlines());
        let texts: Vec<_> = placed.iter().map(|(i, _)| self.page(*i)).collect();
        info["recognized"] =
            json!(!texts.is_empty() && texts.iter().all(|t| t.as_ref().is_some_and(|t| t.read())));
        info["pages"] = json!(placed.iter().map(|p| p.0).collect::<Vec<_>>());
        let text = texts
            .iter()
            .flatten()
            .map(|t| t.text())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if !text.is_empty() {
            info["text"] = json!(text);
        }
        if msg["op"] == "select" {
            self.select(msg, info);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Arc<PageText> {
        let word = |text: &str, x: f32, y: f32| Word {
            text: text.into(),
            area: [x, y, 0.1, 0.02],
        };
        Arc::new(PageText {
            version: VERSION,
            languages: "eng".into(),
            blocks: vec![
                Block {
                    lines: vec![
                        vec![word("ASK", 0.1, 0.1), word("WAGURI-", 0.22, 0.1)],
                        vec![word("SAN", 0.1, 0.13), word("NOW", 0.22, 0.13)],
                    ],
                    edited: false,
                },
                Block {
                    lines: vec![vec![word("NO!", 0.7, 0.1)]],
                    edited: false,
                },
            ],
        })
    }

    const PLACED: [(usize, Area); 2] = [(3, [0., 0., 500., 1000.]), (4, [500., 0., 500., 1000.])];

    fn at(points: [f32; 4]) -> Option<Pick> {
        pick(points, false, &PLACED, |i| (i == 3).then(page))
    }

    fn area(points: [f32; 4]) -> Option<Pick> {
        pick(points, true, &PLACED, |i| (i == 3).then(page))
    }

    #[test]
    fn drags_select_words_only_inside_the_first_bubble() {
        let words = at([120., 110., 60., 140.]).unwrap();
        assert_eq!(words.quote, "WAGURI-SAN");
        assert_eq!((words.page, words.area.len()), (3, 2));
        // Ending over the neighboring bubble cannot pull its text in.
        let across = at([60., 110., 400., 110.]).unwrap();
        assert_eq!(across.quote, "ASK WAGURI-");
        let all = at([60., 110., 60., 110.]).unwrap();
        assert_eq!(all.quote, "ASK WAGURI-SAN NOW");
    }

    #[test]
    fn art_can_be_marked_without_recognized_text() {
        let art = area([600., 500., 1200., 700.]).unwrap();
        assert_eq!((art.page, art.quote.as_str()), (4, ""));
        assert_eq!(art.area, [[0.2, 0.5, 0.8, 0.2]]);
        assert!(area([600., 500., 600., 500.]).is_none());
        assert!(area([600., 500., 603., 700.]).is_none());
        // Without asking for an area, a stray drag over the art does nothing.
        assert!(at([600., 500., 1200., 700.]).is_none());
        // A rectangle around bubbles quotes the words it covers.
        assert_eq!(
            area([10., 50., 490., 300.]).unwrap().quote,
            "ASK WAGURI-SAN NOW NO!"
        );
        // An area may also start on top of a word.
        assert_eq!(area([60., 110., 110., 300.]).unwrap().area.len(), 1);
    }

    #[test]
    fn search_ignores_hyphens_spacing_and_case_but_not_word_limits() {
        let search = |query: &str| {
            let mut found = Matches::default();
            Query::new(query).scan(3, &page(), &mut found);
            found
        };
        let name = search("waguri san");
        assert_eq!((name.total, name.hits[0].section), (1, 3));
        assert_eq!(name.hits[0].quote, "WAGURI-SAN");
        assert_eq!(name.hits[0].area.len(), 2);
        assert_eq!(name.hits[0].note, "ASK WAGURI-SAN NOW");
        assert_eq!(search("Wagurisan").total, 1);
        assert_eq!(search("wagúri").hits[0].quote, "WAGURI-");
        assert_eq!(search("san now").total, 1);
        // Letters that only meet across a space are not a word.
        assert_eq!(search("sannow").total, 0);
        assert_eq!(search("now no").total, 0);
        assert_eq!(search("?!").total, 0);
        // A result is the same mark a drag over those words would create.
        let drag = at([120., 110., 60., 140.]).unwrap().range();
        assert_eq!((name.hits[0].start, name.hits[0].end), drag);
    }

    #[test]
    fn corrections_keep_the_other_words_in_place() {
        let whole = at([60., 110., 60., 110.]).unwrap().area;
        let fix = |text: &str| {
            let mut page = Arc::into_inner(page()).unwrap();
            page.correct(&whole, text);
            page
        };
        let line = |p: &PageText, i: usize| -> Vec<String> {
            p.blocks[0].lines[i]
                .iter()
                .map(|w| w.text.clone())
                .collect()
        };
        // One word replaced in place, with the line break of the hyphenated name kept.
        let p = fix("ASK WAGURI-SAN HOW");
        assert_eq!(line(&p, 0), ["ASK", "WAGURI-"]);
        assert_eq!(line(&p, 1), ["SAN", "HOW"]);
        assert_eq!(p.blocks[0].lines[1][1].area, [0.22, 0.13, 0.1, 0.02]);
        assert!(p.blocks[0].edited && !p.blocks[1].edited);
        let p = fix("ASK KAORUKO-SAN NOW");
        assert_eq!(line(&p, 0), ["ASK", "KAORUKO-"]);
        assert_eq!(line(&p, 1), ["SAN", "NOW"]);
        // A word split in two shares the old place.
        let p = fix("ASK WAGURI-SAN NO W");
        assert_eq!(line(&p, 1), ["SAN", "NO", "W"]);
        let [a, b] = [&p.blocks[0].lines[1][1].area, &p.blocks[0].lines[1][2].area];
        assert!(a[0] >= 0.21 && a[0] < b[0] && b[0] + b[2] <= 0.3201);
        assert_eq!(
            fix("ASK WAGURI-SAN RIGHT NOW").text(),
            "ASK WAGURI-SAN RIGHT NOW\nNO!"
        );
        assert_eq!(
            fix("PLEASE ASK WAGURI-SAN NOW").text(),
            "PLEASE ASK WAGURI-SAN NOW\nNO!"
        );
        assert_eq!(fix("NOW").text(), "NOW\nNO!");
        assert_eq!(
            fix("something else entirely, much longer").text(),
            "something else entirely, much longer\nNO!"
        );
        assert_eq!(fix(" ").text(), "NO!");
    }

    #[test]
    fn typed_text_survives_recognition_and_updates_quotes() {
        let dir = tempfile::tempdir().unwrap();
        let layer = Lettering::new(dir.path(), "abc");
        let bubble = [[0.4, 0.4, 0.1, 0.1]];
        layer.correct(0, &bubble, "...HUH? WHAT NOW").unwrap();
        assert_eq!(layer.correctable(0, &bubble), "...HUH? WHAT NOW");
        assert!(!layer.has(0, "eng"));
        let found = layer.find(1, "huh");
        assert_eq!((found.total, found.skipped), (1, 1));

        let mut again = Arc::into_inner(page()).unwrap();
        again.blocks.push(Block {
            lines: vec![vec![Word {
                text: "HUN2".into(),
                area: [0.42, 0.41, 0.05, 0.02],
            }]],
            edited: false,
        });
        again.keep_edits(&layer.page(0).unwrap());
        assert_eq!(again.text(), "ASK WAGURI-SAN NOW\nNO!\n...HUH? WHAT NOW");
        layer.save(0, again).unwrap();

        let now = [[0.22, 0.13, 0.1, 0.02]];
        layer.correct(0, &now, "HOW").unwrap();
        let reopened = Lettering::new(dir.path(), "abc");
        assert_eq!(reopened.quote(0, &now), "HOW");
        let all = at([60., 110., 60., 110.]).unwrap().area;
        assert_eq!(reopened.quote(0, &all), "ASK WAGURI-SAN HOW");
    }

    #[test]
    fn note_ranges_depend_on_the_area_and_stay_valid_positions() {
        let whole = at([60., 110., 60., 110.]).unwrap().range();
        let first = at([60., 110., 61., 110.]).unwrap().range();
        assert_eq!(whole.0, POSITION + 100_000);
        assert_eq!(whole.0, first.0);
        assert_ne!(whole.1, first.1);
        let edge = Pick {
            page: 0,
            area: vec![[1., 1., 0., 0.]],
            quote: String::new(),
        };
        assert!(edge.range().1 > edge.range().0);
    }

    #[test]
    fn text_survives_reopening_and_damaged_files_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Lettering::new(dir.path(), "abc");
        assert!(open().page(0).is_none());
        open().save(0, Arc::into_inner(page()).unwrap()).unwrap();
        assert_eq!(open().page(0).unwrap().text(), "ASK WAGURI-SAN NOW\nNO!");
        std::fs::write(dir.path().join("text/abc/0.json"), b"{").unwrap();
        assert!(open().page(0).is_none());
    }

    #[test]
    fn highlights_follow_the_page_and_tint_the_frame() {
        let dir = tempfile::tempdir().unwrap();
        let layer = Lettering::new(dir.path(), "abc");
        let mut frame = vec![255; 10 * 10 * 4];
        let mut info = json!({"placed":[[2,[0.,0.,10.,10.]]],"text":"2.png"});
        let msg = json!({"op":"layout","w":10,"h":10,"marks":[
            [5,6,1,2,[[0.5,0.5,0.5,0.5]]], [7,8,1,1,[[0.,0.,1.,1.]]]
        ]});
        layer.annotate(&msg, &mut info, &mut frame).unwrap();
        assert_eq!(info["visible"], json!([[5, 6, [[5., 5., 5., 5.]], 2]]));
        assert_eq!(info["recognized"], false);
        assert_eq!(frame[..4], [255; 4]);
        assert!(frame[(7 * 10 + 7) * 4 + 2] < 200);
    }
}
