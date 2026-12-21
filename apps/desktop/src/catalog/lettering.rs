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
            })
            .collect();
        Self {
            version: VERSION,
            languages: languages.into(),
            blocks,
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
}

impl Lettering {
    /// `hash` is the archive's SHA-256: identical copies share their text.
    pub fn new(root: &Path, hash: &str) -> Self {
        Self {
            dir: root.join("text").join(hash),
            pages: Mutex::default(),
            placed: Mutex::default(),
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
        let text = PageText::new(languages, found, page.w.into(), page.h.into());
        let count = text.blocks.len();
        self.save(index, text)?;
        Ok(count)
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
                Some(text) => query.scan(index, &text, &mut found),
                None => found.skipped += 1,
            }
        }
        found
    }

    /// Whether every page shown last has been read.
    pub fn ready(&self) -> bool {
        let placed = self.placed.lock().unwrap().clone();
        !placed.is_empty() && placed.iter().all(|(i, _)| self.page(*i).is_some())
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
        info["recognized"] = json!(!texts.is_empty() && texts.iter().all(Option::is_some));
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
                },
                Block {
                    lines: vec![vec![word("NO!", 0.7, 0.1)]],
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
