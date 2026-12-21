//! Find lettering on a comic page. A sparse pass locates candidate words, then each speech
//! bubble is isolated from the art and read again on its own.
use super::super::{Error, Result};
use super::{ocr, raster::Raster, text::Word};
use crate::addons::Engine;
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

/// Lines of words, in page pixels.
pub type Block = Vec<Vec<Word>>;
type Scored = (Word, f32);

const PAPER: u8 = 225;
const MIN_CONFIDENCE: f32 = 40.;
/// Accept doubtful words in a bubble; the block as a whole is still checked.
const BUBBLE_CONFIDENCE: f32 = 25.;
const MAX_GUESSES: usize = 24;
const WORKERS: usize = 4;

struct Bubble {
    x: f64,
    y: f64,
    page: Raster,
    /// Words the sparse pass already found here, in page pixels.
    seeds: Vec<Scored>,
    /// Proposed by its shape alone, so its text needs a more confident reading.
    guess: bool,
}

fn letters(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphabetic()).count()
}

/// Paper-colored area reachable from a word. Labels are shared so that
/// each area is only filled once, however many words it contains.
struct Areas<'a> {
    page: &'a Raster,
    labels: Vec<u32>,
    boxes: Vec<[usize; 4]>, // inclusive left, top, right, bottom
}

impl Areas<'_> {
    fn fill(&mut self, start: usize) {
        let w = self.page.w as usize;
        let id = self.boxes.len() as u32 + 1;
        let mut bounds = [usize::MAX, usize::MAX, 0, 0];
        let mut stack = vec![start];
        self.labels[start] = id;
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x),
                bounds[3].max(y),
            ];
            let near = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then_some(i + 1),
                i.checked_sub(w),
                Some(i + w).filter(|&n| n < self.labels.len()),
            ];
            for n in near.into_iter().flatten() {
                if self.labels[n] == 0 && self.page.data[n] > PAPER {
                    self.labels[n] = id;
                    stack.push(n);
                }
            }
        }
        self.boxes.push(bounds);
    }

    /// The paper area touching most of the pixels around a word.
    fn around(&mut self, word: &Word) -> Option<u32> {
        let (w, h) = (self.page.w as usize, self.page.h as usize);
        let left = (word.x as usize).saturating_sub(4);
        let top = (word.y as usize).saturating_sub(4);
        let right = ((word.x + word.w) as usize + 4).min(w);
        let bottom = ((word.y + word.h) as usize + 4).min(h);
        let mut votes: HashMap<u32, usize> = HashMap::new();
        for y in top..bottom {
            for x in left..right {
                let i = y * w + x;
                if self.page.data[i] <= PAPER {
                    continue;
                }
                if self.labels[i] == 0 {
                    self.fill(i);
                }
                *votes.entry(self.labels[i]).or_default() += 1;
            }
        }
        votes.into_iter().max_by_key(|v| v.1).map(|v| v.0)
    }

    /// Cut out one area with its lettering, leaving white outside its outline.
    fn bubble(&self, id: u32) -> Option<Bubble> {
        const PAD: usize = 20;
        let w = self.page.w as usize;
        let [left, top, right, bottom] = self.boxes[id as usize - 1];
        let (bw, bh) = (right - left + 1, bottom - top + 1);
        // A page gutter or a pale background is not a bubble.
        if bw < 40 || bh < 40 || bw * bh * 5 > self.labels.len() {
            return None;
        }
        let inside = |i: usize| self.labels[(top + i / bw) * w + left + i % bw] == id;
        let mut outside = vec![false; bw * bh];
        let mut stack = Vec::new();
        let border = (0..bw)
            .flat_map(|x| [x, (bh - 1) * bw + x])
            .chain((0..bh).flat_map(|y| [y * bw, y * bw + bw - 1]));
        for i in border {
            if !outside[i] && !inside(i) {
                outside[i] = true;
                stack.push(i);
            }
        }
        while let Some(i) = stack.pop() {
            let x = i % bw;
            let near = [
                (x > 0).then(|| i - 1),
                (x + 1 < bw).then_some(i + 1),
                i.checked_sub(bw),
                Some(i + bw).filter(|&n| n < outside.len()),
            ];
            for n in near.into_iter().flatten() {
                if !outside[n] && !inside(n) {
                    outside[n] = true;
                    stack.push(n);
                }
            }
        }
        let filled = outside.iter().filter(|&&v| !v).count();
        if filled * 100 < bw * bh * 45 {
            return None;
        }
        let mut page = Raster::white((bw + PAD * 2) as u32, (bh + PAD * 2) as u32, 1);
        for (i, _) in outside.iter().enumerate().filter(|(_, out)| !**out) {
            let (x, y) = (i % bw, i / bw);
            page.data[(y + PAD) * (bw + PAD * 2) + x + PAD] =
                self.page.data[(top + y) * w + left + x];
        }
        Some(Bubble {
            x: left as f64 - PAD as f64,
            y: top as f64 - PAD as f64,
            page,
            seeds: vec![],
            guess: false,
        })
    }

    /// Smooth, mostly white areas holding a little ink: bubbles with a word or two,
    /// which the sparse pass tends to skip.
    fn guesses(&mut self, known: &HashMap<u32, Option<Bubble>>) -> Vec<Bubble> {
        for i in 0..self.labels.len() {
            if self.labels[i] == 0 && self.page.data[i] > PAPER {
                self.fill(i);
            }
        }
        let mut found = Vec::new();
        for id in 1..=self.boxes.len() as u32 {
            let [left, top, right, bottom] = self.boxes[id as usize - 1];
            let (bw, bh) = (right - left + 1, bottom - top + 1);
            if known.contains_key(&id) || bw < 60 || bh < 60 || bw > bh * 4 || bh > bw * 4 {
                continue;
            }
            let Some(mut bubble) = self.bubble(id) else {
                continue;
            };
            let ink = bubble.page.data.iter().filter(|&&v| v < 128).count();
            let paper = (top..=bottom)
                .flat_map(|y| (left..=right).map(move |x| (x, y)))
                .filter(|(x, y)| self.labels[y * self.page.w as usize + x] == id)
                .count();
            if paper * 100 >= bw * bh * 55 && ink * 100 >= paper && ink * 100 <= paper * 35 {
                bubble.guess = true;
                found.push((paper, bubble));
            }
        }
        found.sort_by_key(|b| std::cmp::Reverse(b.0));
        found.into_iter().take(MAX_GUESSES).map(|b| b.1).collect()
    }
}

/// Group words by proximity, so touching bubbles stay separate selections.
fn cluster(words: Vec<Scored>) -> Vec<Vec<Scored>> {
    let mut heights: Vec<f64> = words
        .iter()
        .filter(|w| letters(&w.0.text) > 0)
        .map(|w| w.0.h)
        .collect();
    heights.sort_by(f64::total_cmp);
    let Some(&unit) = heights.get(heights.len() / 2) else {
        return vec![];
    };
    let mut groups: Vec<Vec<Scored>> = Vec::new();
    for word in words {
        let near = |other: &Scored| {
            let (a, b) = (&word.0, &other.0);
            let dx = (a.x - b.x - b.w).max(b.x - a.x - a.w);
            let dy = (a.y - b.y - b.h).max(b.y - a.y - a.h);
            (dy < 0. && dx < unit) || (dx < 0. && dy < unit * 0.9)
        };
        let (mut joined, rest): (Vec<_>, Vec<_>) =
            groups.into_iter().partition(|g| g.iter().any(near));
        let mut group: Vec<_> = joined.drain(..).flatten().collect();
        groups = rest;
        group.push(word);
        groups.push(group);
    }
    groups
}

fn lines(mut words: Vec<Scored>) -> Block {
    let center = |w: &Word| w.y + w.h / 2.;
    words.sort_by(|a, b| center(&a.0).total_cmp(&center(&b.0)));
    let mut lines: Block = Vec::new();
    for (word, _) in words {
        if let Some(line) = lines.last_mut() {
            let middle = line.iter().map(center).sum::<f64>() / line.len() as f64;
            let height = line.iter().map(|w| w.h).fold(word.h, f64::max);
            if (center(&word) - middle).abs() < height * 0.5 {
                line.push(word);
                continue;
            }
        }
        lines.push(vec![word]);
    }
    for line in &mut lines {
        line.sort_by(|a, b| a.x.total_cmp(&b.x));
    }
    lines
}

/// Art often resembles one or two stray letters. Require either enough
/// lettering or a very confident reading.
fn plausible(words: &[Scored], strict: bool) -> bool {
    // Doubtful words come along with a good block but cannot sink or save it.
    let sure: Vec<_> = words.iter().filter(|w| w.1 >= MIN_CONFIDENCE).collect();
    let sizes = || sure.iter().map(|w| letters(&w.0.text));
    let count: usize = sizes().sum();
    let longest = sizes().max().unwrap_or(0);
    let mean = sure.iter().map(|w| w.1).sum::<f32>() / sure.len().max(1) as f32;
    // Two bare letters are usually hatching; "HM?" and "NO!" are not.
    let spoken = count >= 3 || sure.iter().any(|w| w.0.text.contains(['!', '?', '.']));
    if longest < 2 || !spoken {
        false
    } else if strict {
        (count >= 6 && mean >= 75.) || mean >= 85.
    } else {
        (count >= 4 && mean >= 60.) || mean >= 80.
    }
}

/// Undo two frequent misreadings of comic lettering: a question mark as 2, and the
/// English pronoun with serifs as T.
fn repair(text: &str, english: bool) -> String {
    let mut text = text.to_owned();
    if let Some(start) = text.strip_suffix('2')
        && (start.ends_with("..")
            || start.chars().count() >= 3
                && start
                    .chars()
                    .all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '’')))
    {
        text = format!("{start}?");
    }
    if english && (text == "T" || ["T'", "T’", "T‘"].iter().any(|p| text.starts_with(p))) {
        text.replace_range(..1, "I");
    }
    text
}

fn overlap(a: &Word, b: &Word) -> f64 {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    if w <= 0. || h <= 0. {
        return 0.;
    }
    w * h / (a.w * a.h).min(b.w * b.h).max(1.)
}

/// Lettering that touches an outline can split one bubble into overlapping areas.
/// Keep the most complete reading of each text.
fn distinct(mut groups: Vec<Vec<Scored>>) -> Vec<Vec<Scored>> {
    groups.sort_by_key(|g| std::cmp::Reverse(g.iter().map(|w| letters(&w.0.text)).sum::<usize>()));
    let mut kept: Vec<Vec<Scored>> = Vec::new();
    for group in groups {
        let repeated = group
            .iter()
            .filter(|w| {
                kept.iter()
                    .flatten()
                    .any(|other| overlap(&w.0, &other.0) > 0.4)
            })
            .count();
        if repeated * 2 < group.len() {
            kept.push(group);
        }
    }
    kept
}

fn clean(words: Vec<Scored>) -> Vec<Scored> {
    words
        .into_iter()
        .filter(|(word, confidence)| {
            if *confidence < MIN_CONFIDENCE {
                return letters(&word.text) >= 2;
            }
            word.text.chars().any(char::is_alphanumeric)
                || word
                    .text
                    .chars()
                    .all(|c| matches!(c, '.' | '!' | '?' | '…' | '-' | '—'))
        })
        .collect()
}

pub fn read(
    engine: &Engine,
    page: &Raster,
    languages: &str,
    cancel: &AtomicBool,
) -> Result<Vec<Block>> {
    let page = page.to_gray();
    let seeds: Vec<_> = ocr::words(engine, &page, languages, "11", MIN_CONFIDENCE, cancel)?
        .into_iter()
        .filter(|w| letters(&w.0.text) >= 2)
        .collect();
    let mut areas = Areas {
        labels: vec![0; page.data.len()],
        page: &page,
        boxes: vec![],
    };
    let mut bubbles: HashMap<u32, Option<Bubble>> = HashMap::new();
    let mut loose = Vec::new();
    for seed in seeds {
        let bubble = areas.around(&seed.0).and_then(|id| {
            bubbles
                .entry(id)
                .or_insert_with(|| areas.bubble(id))
                .as_mut()
        });
        match bubble {
            Some(bubble) => bubble.seeds.push(seed),
            None => loose.push(seed),
        }
    }
    let guesses = areas.guesses(&bubbles);
    let bubbles: Vec<_> = bubbles.into_values().flatten().chain(guesses).collect();
    let next = AtomicUsize::new(0);
    let output = Mutex::new(Vec::new());
    std::thread::scope(|scope| -> Result<()> {
        let workers: Vec<_> = (0..WORKERS.min(bubbles.len()))
            .map(|_| {
                scope.spawn(|| -> Result<()> {
                    while let Some(b) = bubbles.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let (page, limit) = (&b.page, BUBBLE_CONFIDENCE);
                        let mut words = ocr::words(engine, page, languages, "6", limit, cancel)?;
                        for (word, _) in &mut words {
                            word.x += b.x;
                            word.y += b.y;
                        }
                        for seed in &b.seeds {
                            if !words.iter().any(|w| overlap(&w.0, &seed.0) > 0.2) {
                                words.push(seed.clone());
                            }
                        }
                        let groups = cluster(clean(words))
                            .into_iter()
                            .filter(|words| plausible(words, b.guess));
                        output.lock().unwrap().extend(groups);
                    }
                    Ok(())
                })
            })
            .collect();
        for worker in workers {
            worker
                .join()
                .map_err(|_| Error::Ocr("recognition failed".into()))??;
        }
        Ok(())
    })?;
    let english = languages.split('+').next() == Some("eng");
    let mut groups = output.into_inner().unwrap();
    groups.extend(
        cluster(clean(loose))
            .into_iter()
            .filter(|words| plausible(words, true)),
    );
    let mut blocks: Vec<Block> = distinct(groups).into_iter().map(lines).collect();
    for word in blocks.iter_mut().flatten().flatten() {
        word.text = repair(&word.text, english);
    }
    blocks.sort_by(|a, b| {
        let at = |block: &Block| (block[0][0].y, block[0][0].x);
        at(a).partial_cmp(&at(b)).unwrap()
    });
    Ok(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(x: f64, y: f64, text: &str) -> Scored {
        (
            Word {
                x,
                y,
                w: text.len() as f64 * 10.,
                h: 20.,
                text: text.into(),
            },
            90.,
        )
    }

    #[test]
    fn neighboring_bubbles_become_separate_blocks_with_ordered_lines() {
        let groups = cluster(vec![
            word(200., 10., "ANOTHER"),
            word(60., 0., "ARE"),
            word(10., 0., "WHY"),
            word(30., 28., "YOU?"),
            word(205., 38., "BUBBLE"),
        ]);
        assert_eq!(groups.len(), 2);
        let block = groups
            .into_iter()
            .map(lines)
            .find(|b| b[0][0].text == "WHY")
            .unwrap();
        assert_eq!(block[0][1].text, "ARE");
        assert_eq!(block[1][0].text, "YOU?");
    }

    #[test]
    fn a_bubble_is_cut_from_the_art_and_a_page_background_is_not() {
        let mut page = Raster::white(400, 400, 1);
        // Art with a white bubble, one black letter inside it.
        for y in 50..350 {
            for x in 50..350 {
                let bubble = (120..220).contains(&x) && (120..200).contains(&y);
                let letter = (160..170).contains(&x) && (150..165).contains(&y);
                page.data[y * 400 + x] = if bubble && !letter { 255 } else { 40 };
            }
        }
        let mut areas = Areas {
            labels: vec![0; page.data.len()],
            page: &page,
            boxes: vec![],
        };
        let at = |x: f64, y: f64| Word {
            x,
            y,
            w: 10.,
            h: 15.,
            text: "I".into(),
        };
        let id = areas.around(&at(160., 150.)).unwrap();
        let bubble = areas.bubble(id).unwrap();
        assert_eq!((bubble.page.w, bubble.page.h), (140, 120));
        assert_eq!(bubble.page.luma_at(0, 0), 255);
        assert_eq!(bubble.page.luma_at(62, 52), 40);
        let gutter = areas.around(&at(10., 10.)).unwrap();
        assert!(areas.bubble(gutter).is_none());
    }

    #[test]
    fn repairs_question_marks_and_the_english_pronoun_only() {
        for (from, to) in [
            ("RIGHT2", "RIGHT?"),
            ("SAWA-TARI-SAN2", "SAWA-TARI-SAN?"),
            ("YOU...2", "YOU...?"),
            ("T'LL", "I'LL"),
            ("T", "I"),
            ("CO2", "CO2"),
            ("R2D2", "R2D2"),
            ("12", "12"),
            ("THE", "THE"),
        ] {
            assert_eq!(repair(from, true), to);
        }
        assert_eq!(repair("T", false), "T");
    }

    #[test]
    fn stray_marks_in_the_art_are_not_text() {
        let mut noise = vec![word(0., 0., "S"), word(12., 0., "7")];
        noise[0].1 = 45.;
        assert!(!plausible(&noise, false));
        assert!(plausible(&[word(0., 0., "HM?")], false));
        let copies = distinct(vec![
            vec![word(0., 0., "GIANT")],
            vec![word(0., -30., "SOME"), word(1., 1., "GIANT")],
            vec![word(300., 0., "HM?")],
        ]);
        assert_eq!(copies.len(), 2);
        assert_eq!(copies[0].len(), 2);
        assert!(clean(vec![word(0., 0., "|"), word(0., 0., "\\")]).is_empty());
        assert_eq!(clean(vec![word(0., 0., "...")]).len(), 1);
    }
}
