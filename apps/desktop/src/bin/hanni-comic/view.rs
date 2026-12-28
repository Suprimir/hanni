//! The reader's viewport: one page, two together, or a strip with all of them.
use crate::{Res, book::Book, send, send_image, thumbs};
use minji::Area;
use serde_json::{Value, json};
use std::io::{Read, Seek};

/// A place inside of a page is this number plus its millionths.
const POSITION: i64 = 1_000_000_000;
const BACKGROUND: [u8; 4] = [30, 31, 33, 255];

/// Pixels of the frame.
#[derive(Clone, Copy)]
struct Rect {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
}

/// Where the pages go, before drawing any of them.
struct Screen {
    section: usize,
    zoom: i64,
    pan: i64,
    /// How much of the first page is above the screen, from 0 to 1.
    fraction: f64,
    is_end: bool,
    placed: Vec<(usize, Rect)>,
}

pub struct View<R> {
    book: Book<R>,
}

fn int(value: &Value) -> i64 {
    value.as_i64().unwrap_or(0)
}

impl<R: Read + Seek> View<R> {
    pub fn new(book: Book<R>) -> Self {
        Self { book }
    }

    pub fn answer(&mut self, q: &Value) -> Res<()> {
        let op = q["op"].as_str().unwrap_or_default();
        let section = usize::try_from(int(&q["section"])).map_err(|_| 4)?;
        if section >= self.book.len() {
            return Err(4);
        }
        match op {
            "pixels" => return send_image(&self.book.legible(section)?),
            "thumb" => return thumbs(&mut self.book, section),
            _ => {}
        }
        let (w, h) = (int(&q["w"]), int(&q["h"]));
        if !(120..=4096).contains(&w) || !(100..=4096).contains(&h) {
            return Err(4);
        }
        let is_fit = int(&q["style"][1]) == 1;
        let screen = if is_fit {
            self.fit(q, section, w, h)?
        } else {
            self.strip(q, section, w, h)?
        };
        let mut frame = Frame {
            w,
            h,
            rgba: BACKGROUND.repeat((w * h) as usize),
        };
        for &(page, rect) in &screen.placed {
            frame.put(&mut self.book, page, rect)?;
        }
        let i = screen.section;
        let placed = screen
            .placed
            .iter()
            .map(|(page, r)| json!([page, [r.x, r.y, r.w, r.h]]))
            .collect::<Vec<_>>();
        let info = json!({
            "section": i,
            "page": i + 1,
            "count": self.book.len(),
            "widthPercent": screen.zoom,
            "pan": screen.pan,
            "anchor": POSITION + (screen.fraction * 1e6).round() as i64,
            "top": screen.fraction == 0.,
            "bottom": screen.is_end,
            "text": self.book.name(i),
            // For text and highlights.
            "placed": placed,
            "boxes": [],
        });
        send(&info, &frame.rgba)?;
        // Turning the page or scrolling usually goes forward, and then it does not have to wait.
        let shown: Vec<_> = screen.placed.iter().map(|(page, _)| *page).collect();
        let next = shown.iter().max().map_or(i, |last| last + 1);
        if next < self.book.len() && op != "pan" {
            self.book.prepare(next, &shown);
        }
        Ok(())
    }

    /// Width divided by height.
    fn ratio(&mut self, page: usize) -> Res<f64> {
        let (w, h) = self.book.size(page)?;
        Ok(f64::from(w) / f64::from(h))
    }

    /// A whole page, or two together.
    fn fit(&mut self, q: &Value, i: usize, w: i64, h: i64) -> Res<Screen> {
        let style = &q["style"];
        let is_reverse = int(&style[4]) == 1;
        // The cover and the last page go alone.
        let is_spread = int(&style[5]) == 1 && i > 0 && i + 1 < self.book.len();
        let (wide, high) = (w as f64, h as f64);
        let ratio = self.ratio(i)?;
        let other = if is_spread { self.ratio(i + 1)? } else { 0. };
        let height = (high - 12.).min((wide - 16.) / (ratio + other));
        let left = (wide - height * (ratio + other)) / 2.;
        let right = left + height * (ratio + other);
        let middle = left + height * if is_reverse { other } else { ratio };
        // Both pages meet in the same pixel.
        let rect = |from: f64, to: f64| Rect {
            x: from.round() as i64,
            y: ((high - height) / 2.).round() as i64,
            w: (to.round() as i64 - from.round() as i64).max(1),
            h: (height.round() as i64).max(1),
        };
        let placed = match (is_spread, is_reverse) {
            (false, _) => vec![(i, rect(left, right))],
            (true, false) => vec![(i, rect(left, middle)), (i + 1, rect(middle, right))],
            (true, true) => vec![(i, rect(middle, right)), (i + 1, rect(left, middle))],
        };
        Ok(Screen {
            section: i,
            zoom: ((ratio * height * 100. / wide).round() as i64).max(1),
            pan: 0,
            fraction: 0.,
            is_end: true,
            placed,
        })
    }

    /// All the pages with the same width, without space between them.
    fn strip(&mut self, q: &Value, mut i: usize, w: i64, h: i64) -> Res<Screen> {
        let count = self.book.len();
        let op = q["op"].as_str().unwrap_or_default();
        let delta = int(&q["delta"]);
        let zoom = int(&q["style"][2]).clamp(10, 300);
        let (wide, high) = (w as f64, h as f64);
        let width = (wide * zoom as f64 / 100.).round();
        let mut tall = |page: usize| -> Res<f64> {
            let (w, h) = self.book.size(page)?;
            Ok((width * f64::from(h) / f64::from(w)).round().max(1.))
        };
        let limit = (((width - wide) / 2.).ceil() as i64).max(0);
        let moved = if op == "pan" { delta } else { 0 };
        let pan = int(&q["style"][3])
            .saturating_add(moved)
            .clamp(-limit, limit);

        let mut offset = match op {
            "last" => tall(i)? - high,
            _ => tall(i)? * ((int(&q["anchor"]) as f64 - POSITION as f64) / 1e6).clamp(0., 1.),
        };
        if op == "scroll" {
            offset += delta as f64;
        }
        while offset < 0. && i > 0 {
            i -= 1;
            offset += tall(i)?;
        }
        while i + 1 < count && offset >= tall(i)? {
            offset -= tall(i)?;
            i += 1;
        }
        offset = offset.max(0.);
        // The last screen is full, if there is enough. A page that begins exactly at the lower
        // edge is not seen.
        let (mut below, mut end) = (-offset, i);
        while end < count && below < high {
            below += tall(end)?;
            end += 1;
        }
        if below < high && matches!(op, "scroll" | "last") {
            offset -= high - below;
            while offset < 0. && i > 0 {
                i -= 1;
                offset += tall(i)?;
            }
            offset = offset.max(0.);
        }
        if i == count - 1 {
            offset = offset.min((tall(i)? - high).max(0.));
        }

        let mut placed = vec![];
        let mut rect = Rect {
            x: ((wide - width) / 2.).floor() as i64 - pan,
            y: -offset.round() as i64,
            w: width as i64,
            h: 0,
        };
        for page in i..count {
            if rect.y >= h {
                break;
            }
            rect.h = tall(page)? as i64;
            placed.push((page, rect));
            rect.y += rect.h;
        }
        Ok(Screen {
            section: i,
            zoom,
            pan,
            fraction: offset / tall(i)?,
            is_end: end == count && below <= high + 0.5,
            placed,
        })
    }
}

struct Frame {
    w: i64,
    h: i64,
    rgba: Vec<u8>,
}

impl Frame {
    /// Draws the part of a page that is inside of the frame.
    fn put<R: Read + Seek>(&mut self, book: &mut Book<R>, page: usize, rect: Rect) -> Res<()> {
        let (left, right) = (rect.x.max(0), (rect.x + rect.w).min(self.w));
        let (top, bottom) = (rect.y.max(0), (rect.y + rect.h).min(self.h));
        if left >= right || top >= bottom {
            return Ok(());
        }
        let area = Area {
            x: (left - rect.x) as u32,
            y: (top - rect.y) as u32,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        };
        let image = book
            .page(page)?
            .draw_area(rect.w as u32, rect.h as u32, area)
            .map_err(|_| 3)?;
        let row = area.width as usize * 4;
        for (k, line) in image.rgba().chunks_exact(row).enumerate() {
            let at = ((top as usize + k) * self.w as usize + left as usize) * 4;
            let to = &mut self.rgba[at..at + row];
            if line.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255) {
                to.copy_from_slice(line);
                continue;
            }
            for (to, from) in to
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(line.as_chunks::<4>().0)
            {
                let alpha = u32::from(from[3]);
                for c in 0..3 {
                    let mixed = u32::from(from[c]) * alpha + u32::from(to[c]) * (255 - alpha);
                    to[c] = ((mixed + 127) / 255) as u8;
                }
            }
        }
        Ok(())
    }
}
