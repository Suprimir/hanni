//! The page viewport of the reader: a stack of pages, its highlights and the selection.
use super::{
    Done,
    page::{Words, draw, size},
    send,
};
use minji::{Area, Pdf, Target};
use serde_json::{Value, json};
use std::rc::Rc;

/// Positions in a page are its vertical fraction in millionths over this number, well outside the
/// offsets used by text.
const POSITION: i64 = 1_000_000_000;
/// The most JSON for the contents. The desktop does not read answers over 1 MiB.
const MAX_CONTENTS: usize = 1_000_000;
/// The most links of a page, and the most JSON for those on a frame.
const MAX_LINKS: usize = 1000;
const MAX_LINK_DATA: usize = 256 << 10;
/// Around the pages. The desktop fills the window with the same color.
const BACKDROP: [u8; 4] = [0xe4, 0xe2, 0xdd, 0xff];
const GAP: f64 = 12.;
/// Amber, green, blue, rose and the search result.
const INKS: [[u32; 3]; 5] = [
    [0xff, 0xcb, 0x30],
    [0x42, 0xd6, 0x7e],
    [0x50, 0xb6, 0xff],
    [0xff, 0x72, 0x9e],
    [0x16, 0xbf, 0xaa],
];
const INK_ALPHA: u32 = 126;

/// In pixels of the frame.
#[derive(Clone, Copy)]
struct Bounds {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Bounds {
    fn cut(self, other: Self) -> Option<Self> {
        let cut = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (cut.left < cut.right && cut.top < cut.bottom).then_some(cut)
    }

    /// How far a point is on each side: zero if it is inside.
    fn distance(self, (x, y): (f64, f64)) -> (f64, f64) {
        (
            (self.left - x).max(x - self.right).max(0.),
            (self.top - y).max(y - self.bottom).max(0.),
        )
    }

    fn json(self) -> Value {
        json!([
            self.left,
            self.top,
            self.right - self.left,
            self.bottom - self.top
        ])
    }
}

/// A part of a page that goes to another place of the document or to an address.
struct Link {
    areas: Vec<minji::Rect>,
    text: String,
    target: Value,
}

struct Cached {
    page: usize,
    words: Rc<Words>,
    links: Rc<Vec<Link>>,
    /// The whole page at one zoom, or None if it could not be drawn.
    image: Option<(f64, Option<minji::Image>)>,
}

/// A page on the frame.
struct Layer {
    page: usize,
    size: (f64, f64),
    zoom: f64,
    bounds: Bounds,
    words: Rc<Words>,
    links: Rc<Vec<Link>>,
}

impl Layer {
    /// From points of the page to pixels.
    fn place(&self, r: minji::Rect) -> Bounds {
        let [left, top, right, bottom] =
            [r.left, r.top, r.right, r.bottom].map(|v| f64::from(v) * self.zoom);
        Bounds {
            left: self.bounds.left + left,
            top: self.bounds.top + top,
            right: self.bounds.left + right,
            bottom: self.bounds.top + bottom,
        }
    }

    /// From fractions of the page to pixels.
    fn place_area(&self, [x, y, w, h]: [f64; 4]) -> Bounds {
        let b = self.bounds;
        let [width, height] = [b.right - b.left, b.bottom - b.top];
        Bounds {
            left: b.left + x * width,
            top: b.top + y * height,
            right: b.left + (x + w) * width,
            bottom: b.top + (y + h) * height,
        }
    }
}

struct Selection {
    page: usize,
    range: std::ops::Range<usize>,
    text: String,
    area: Vec<[f64; 4]>,
    boxes: Vec<Value>,
}

pub struct View<'a> {
    pdf: &'a Pdf,
    /// The two pages used last. Larger ones than a window are drawn in part instead.
    cache: Vec<Cached>,
    index: usize,
    offset: f64,
    pan: i64,
    layers: Vec<Layer>,
    width: usize,
    height: usize,
    frame: Vec<u8>,
    report: Value,
}

fn number(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
}

impl<'a> View<'a> {
    pub fn new(pdf: &'a Pdf) -> Self {
        Self {
            pdf,
            cache: vec![],
            index: 0,
            offset: 0.,
            pan: 0,
            layers: vec![],
            width: 0,
            height: 0,
            frame: vec![],
            report: json!({}),
        }
    }

    pub fn answer(&mut self, request: &Value) -> Done {
        match request["op"].as_str() {
            Some("preview") => {
                let picked = self.select(&request["pick"]);
                let info = match picked {
                    Some(s) => json!({
                        "boxes": s.boxes,
                        "selection": [s.range.start, s.range.end, s.text],
                    }),
                    None => json!({"boxes": []}),
                };
                send(&info, &[])
            }
            Some("select") => {
                let mut info = self.report.clone();
                if let Some(s) = self.select(&request["pick"]) {
                    info["selection"] = json!([s.range.start, s.range.end, s.text]);
                    info["area"] = json!(s.area);
                    info["pickPage"] = json!(s.page);
                    info["boxes"] = json!(s.boxes);
                }
                send(&info, &self.frame)
            }
            Some("contents") => send(&json!({"headings": self.contents()}), &[]),
            op => {
                self.paint(op.unwrap_or_default(), request).ok_or(4)?;
                send(&self.report, &self.frame)
            }
        }
    }

    /// The contents of the document: title, level and place, a page with fractions of it.
    fn contents(&self) -> Vec<Value> {
        let mut room = MAX_CONTENTS;
        let headings = self.pdf.contents().unwrap_or_default().into_iter();
        headings
            .map(|heading| {
                let place = heading.place.and_then(|place| self.place(place));
                let title: String = heading.title.chars().take(300).collect();
                json!([title, heading.level, place])
            })
            .take_while(|heading| {
                let len = heading.to_string().len() + 1;
                let fits = len <= room;
                room = room.saturating_sub(len);
                fits
            })
            .collect()
    }

    fn window(&self) -> Bounds {
        Bounds {
            left: 0.,
            top: 0.,
            right: self.width as f64,
            bottom: self.height as f64,
        }
    }

    /// The letters between two points of the frame, or the word at one, if there is text there.
    fn select(&self, points: &Value) -> Option<Selection> {
        let [ax, ay, bx, by] = serde_json::from_value::<[f64; 4]>(points.clone()).ok()?;
        let (a, b) = ((ax, ay), (bx, by));
        let layer = self
            .layers
            .iter()
            .find(|layer| layer.bounds.distance(a) == (0., 0.))?;
        let range = if a == b {
            let (range, bounds) = layer
                .words
                .iter()
                .map(|(range, word, _)| (range, layer.place(word.bounds)))
                .filter(|(_, bounds)| bounds.cut(self.window()).is_some())
                .min_by(|one, other| {
                    // Being in the same line matters more than being close.
                    let far = |bounds: Bounds| {
                        let (x, y) = bounds.distance(a);
                        x * x + y * y * 9.
                    };
                    far(one.1).total_cmp(&far(other.1))
                })?;
            let (x, y) = bounds.distance(a);
            if x.max(y) > 3. {
                return None;
            }
            range.clone()
        } else {
            let on_page = |(x, y): (f64, f64)| {
                let at = |v: f64| (v / layer.zoom) as f32;
                (at(x - layer.bounds.left), at(y - layer.bounds.top))
            };
            layer.words.between(on_page(a), on_page(b))?
        };
        if range.len() > 4096 {
            return None;
        }
        let boxes = layer.words.boxes(range.clone());
        Some(Selection {
            page: layer.page,
            text: layer.words.text(range.clone()),
            area: layer.words.area(range.clone(), layer.size),
            boxes: boxes
                .into_iter()
                .filter_map(|r| layer.place(r).cut(self.window()))
                .map(Bounds::json)
                .collect(),
            range,
        })
    }

    fn blit(&mut self, x: i64, y: i64, image: &minji::Image) {
        let (w, h) = (i64::from(image.width()), i64::from(image.height()));
        let (left, right) = (x.max(0), (x + w).min(self.width as i64));
        if left >= right {
            return;
        }
        let len = (right - left) as usize * 4;
        for row in y.max(0)..(y + h).min(self.height as i64) {
            let from = ((row - y) * w + left - x) as usize * 4;
            let to = (row as usize * self.width + left as usize) * 4;
            self.frame[to..to + len].copy_from_slice(&image.rgba()[from..from + len]);
        }
    }

    fn fill(&mut self, area: Bounds, paint: impl Fn(&mut [u8])) {
        let Some(area) = area.cut(self.window()) else {
            return;
        };
        let [left, top, right, bottom] =
            [area.left, area.top, area.right, area.bottom].map(|v| v.round() as usize);
        for row in top..bottom {
            let row = row * self.width;
            self.frame[(row + left) * 4..(row + right) * 4]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|pixel| paint(pixel));
        }
    }

    /// Draw the part of a page that is on the frame. False leaves it blank.
    fn draw(&mut self, cached: &mut Cached, bounds: Bounds, zoom: f64) -> bool {
        let Some(clip) = bounds.cut(self.window()) else {
            return true;
        };
        let (x, y) = (bounds.left.round() as i64, bounds.top.round() as i64);
        let [w, h] = [bounds.right - bounds.left, bounds.bottom - bounds.top];
        let whole = w * h <= 8e6 && w < 12_000. && h < 12_000.;
        if whole || matches!(cached.image, Some((z, None)) if z == zoom) {
            if cached.image.as_ref().is_none_or(|(z, _)| *z != zoom) {
                cached.image = Some((zoom, draw(self.pdf, cached.page, zoom, None)));
            }
            if let Some((_, Some(image))) = &cached.image {
                self.blit(x, y, image);
                return true;
            }
        } else {
            let (left, top) = (x.max(0), y.max(0));
            let right = (x + w.round() as i64).min(self.width as i64);
            let bottom = (y + h.round() as i64).min(self.height as i64);
            if left >= right || top >= bottom {
                return true;
            }
            let part = Area {
                x: (left - x) as u32,
                y: (top - y) as u32,
                width: (right - left) as u32,
                height: (bottom - top) as u32,
            };
            if let Some(image) = draw(self.pdf, cached.page, zoom, Some(part)) {
                self.blit(left, top, &image);
                return true;
            }
            // Do not try again on every scroll.
            cached.image = Some((zoom, None));
        }
        self.fill(clip, |pixel| pixel.fill(0xff));
        false
    }

    fn cached(&mut self, page: usize) -> Cached {
        match self.cache.iter().position(|c| c.page == page) {
            Some(at) => self.cache.remove(at),
            None => {
                let words = Words::read(self.pdf, page).unwrap_or_default();
                Cached {
                    page,
                    links: Rc::new(self.links(page, &words)),
                    words: Rc::new(words),
                    image: None,
                }
            }
        }
    }

    fn links(&self, page: usize, words: &Words) -> Vec<Link> {
        let links = self.pdf.links(page).unwrap_or_default().into_iter();
        links
            .take(MAX_LINKS)
            .filter_map(|link| {
                let target = match link.target {
                    Target::Place(place) => json!(self.place(place)?),
                    Target::Address(address) => json!(address),
                    _ => return None,
                };
                let inside = |r: minji::Rect| {
                    let (x, y) = (
                        f32::midpoint(r.left, r.right),
                        f32::midpoint(r.top, r.bottom),
                    );
                    let mut areas = link.areas.iter();
                    areas.any(|a| (a.left..a.right).contains(&x) && (a.top..a.bottom).contains(&y))
                };
                let covered = words.iter().filter(|(_, word, _)| inside(word.bounds));
                let covered: Vec<_> = covered.map(|(.., text)| text).take(20).collect();
                Some(Link {
                    text: covered.join(" ").chars().take(120).collect(),
                    areas: link.areas,
                    target,
                })
            })
            .collect()
    }

    /// A page with fractions of it.
    fn place(&self, place: minji::Place) -> Option<(usize, f64, f64)> {
        let (w, h) = size(self.pdf, place.page)?;
        Some((place.page, f64::from(place.x) / w, f64::from(place.y) / h))
    }

    fn paint(&mut self, op: &str, q: &Value) -> Option<()> {
        let (wide, high) = (number(&q["w"]), number(&q["h"]));
        if !(120..=4096).contains(&wide) || !(100..=4096).contains(&high) {
            return None;
        }
        let (w, h) = (wide as f64, high as f64);
        let style = &q["style"];
        let fit = number(&style[1]) == 1;
        let zoom = number(&style[2]) as f64 / 100.;
        let pdf = self.pdf;
        let count = pdf.page_count();
        let mut index = usize::try_from(number(&q["section"])).ok()?;
        if !(0.1..=3.).contains(&zoom) || index >= count {
            return None;
        }
        let (anchor, delta) = (number(&q["anchor"]), number(&q["delta"]));
        if index != self.index || matches!(op, "start" | "last") {
            self.offset = 0.;
            self.pan = 0;
        }
        let scale = |size: (f64, f64)| {
            let width = (w - 20.) / size.0;
            if fit {
                width.min((h - 16.) / size.1)
            } else {
                width * zoom
            }
        };
        let height = |page| {
            let size = size(pdf, page)?;
            Some((size.1 * scale(size)).max(1.) + GAP)
        };
        match op {
            "layout" => {
                self.pan = number(&style[3]);
                if anchor >= POSITION {
                    self.offset = (anchor - POSITION) as f64 * height(index)? / 1e6
                }
            }
            "last" => self.offset = (height(index)? - h).max(0.),
            "scroll" => self.offset += delta as f64,
            "pan" => self.pan = self.pan.saturating_add(delta),
            _ => {}
        }
        if fit {
            self.offset = 0.
        }
        while self.offset < 0. && index > 0 {
            index -= 1;
            self.offset += height(index)?
        }
        while index + 1 < count && self.offset >= height(index)? {
            self.offset -= height(index)?;
            index += 1
        }
        self.offset = self.offset.max(0.);
        self.index = index;
        (self.width, self.height) = (wide as usize, high as usize);
        self.frame = BACKDROP.repeat(self.width * self.height);
        self.layers.clear();

        let (mut visible, mut blank, mut text) = (vec![], vec![], String::new());
        let (mut y, mut first) = (0., 1.);
        for page in index..count.min(index + 32) {
            if y >= h || fit && page > index {
                break;
            }
            let size = size(pdf, page)?;
            let z = scale(size);
            let (pw, ph) = (size.0 * z, size.1 * z);
            let mut cached = self.cached(page);
            if page == index {
                first = ph + GAP;
                if op == "layout" {
                    self.aim(q, &cached.words, (pw, ph), z, anchor);
                }
                let end = if page + 1 == count { h } else { 1. };
                self.offset = if fit {
                    0.
                } else {
                    self.offset.clamp(0., (first - end).max(0.))
                };
                y = if fit { (h - ph) / 2. } else { 6. - self.offset };
                self.pan = self.pan.clamp(0, ((pw - w + GAP) as i64).max(0));
            }
            let x = if pw <= w {
                (w - pw) / 2.
            } else {
                6. - self.pan as f64
            };
            let bounds = Bounds {
                left: x,
                top: y,
                right: x + pw,
                bottom: y + ph,
            };
            if !self.draw(&mut cached, bounds, z) {
                blank.push(page)
            }
            let layer = Layer {
                page,
                size,
                zoom: z,
                bounds,
                words: cached.words.clone(),
                links: cached.links.clone(),
            };
            for (_, word, part) in layer.words.iter() {
                if text.len() > 48_000 {
                    break;
                }
                if layer.place(word.bounds).cut(self.window()).is_some() {
                    text.push_str(part);
                    text.push(' ');
                }
            }
            for mark in q["marks"].as_array().into_iter().flatten() {
                if number(&mark[3]) == page as i64
                    && let Some(shown) = self.mark(&layer, mark)
                {
                    visible.push(shown)
                }
            }
            self.layers.push(layer);
            self.cache.push(cached);
            if self.cache.len() > 2 {
                self.cache.remove(0);
            }
            y += ph + GAP;
        }
        let mut links = vec![];
        let mut room = MAX_LINK_DATA;
        for layer in &self.layers {
            for link in layer.links.iter() {
                let boxes = link.areas.iter();
                let boxes: Vec<_> = boxes
                    .filter_map(|r| layer.place(*r).cut(self.window()))
                    .map(Bounds::json)
                    .collect();
                if boxes.is_empty() {
                    continue;
                }
                let link = json!({"boxes": boxes, "text": link.text, "target": link.target});
                let len = link.to_string().len();
                if len <= room {
                    room -= len;
                    links.push(link)
                }
            }
        }
        let page_width = self.layers[0].bounds.right - self.layers[0].bounds.left;
        let placed: Vec<_> = self
            .layers
            .iter()
            .map(|layer| {
                let b = layer.bounds;
                json!([
                    layer.page,
                    b.left,
                    b.top,
                    b.right - b.left,
                    b.bottom - b.top
                ])
            })
            .collect();
        self.report = json!({
            "words": placed,
            "section": index,
            "pan": self.pan,
            "widthPercent": (page_width * 100. / (w - 20.)).round() as i64,
            "anchor": POSITION + (self.offset / first * 1e6).round() as i64,
            // The heading being read is the last one before this place, a little under the top.
            "at": index as f64 + if fit { 0.999 } else { ((self.offset + 40.) / first).min(0.999) },
            "top": self.offset < 1.,
            "bottom": fit || index + 1 == count && self.offset + h >= first - 1.,
            "page": index + 1,
            "pickPage": index,
            "count": count,
            "visible": visible,
            "blank": blank,
            "links": links,
            "pageText": self.layers[0].words.page_text(),
            "text": text.chars().take(12_000).collect::<String>(),
            "boxes": [],
        });
        Some(())
    }

    /// Move to the place that a layout asks for, with some room above and to the left: a target in
    /// fractions of the page, or an offset of its text.
    fn aim(&mut self, q: &Value, words: &Words, (pw, ph): (f64, f64), z: f64, anchor: i64) {
        let target = serde_json::from_value::<[f64; 4]>(q["target"].clone())
            .map(|[x, y, ..]| (x * pw, y * ph))
            .ok()
            .or_else(|| {
                let offset = usize::try_from(anchor).ok().filter(|_| anchor < POSITION)?;
                let (_, word, _) = words.iter().find(|(at, ..)| at.end > offset)?;
                Some((
                    f64::from(word.bounds.left) * z,
                    f64::from(word.bounds.top) * z,
                ))
            });
        if let Some((x, y)) = target {
            self.offset = y - 32.;
            self.pan = (x - self.width as f64 / 3.) as i64;
        } else if anchor < POSITION {
            self.offset = 0.;
        }
    }

    /// Color a highlight: start, end, color, page and its area. The answer repeats the area, since
    /// marks saved with another text engine can share offsets with other words.
    fn mark(&mut self, layer: &Layer, mark: &Value) -> Option<Value> {
        let color = usize::try_from(number(&mark[2])).ok()?;
        let ink = INKS.get(color.checked_sub(1)?)?;
        let [start, end] = [0, 1].map(|i| usize::try_from(number(&mark[i])).unwrap_or_default());
        let area = serde_json::from_value::<Vec<[f64; 4]>>(mark[4].clone()).unwrap_or_default();
        let boxes: Vec<_> = if area.is_empty() {
            let boxes = layer.words.boxes(start..end);
            boxes.into_iter().map(|r| layer.place(r)).collect()
        } else {
            area.into_iter().map(|a| layer.place_area(a)).collect()
        };
        let boxes: Vec<_> = boxes
            .into_iter()
            .filter_map(|b| b.cut(self.window()))
            .collect();
        if boxes.is_empty() {
            return None;
        }
        for &area in &boxes {
            self.fill(area, |pixel| {
                for (value, ink) in pixel.iter_mut().zip(ink) {
                    let part = 255 * (255 - INK_ALPHA) + ink * INK_ALPHA;
                    *value = (u32::from(*value) * part / (255 * 255)) as u8
                }
            });
        }
        // A search result is not a saved highlight.
        (color != 5).then(|| {
            let boxes: Vec<_> = boxes.into_iter().map(Bounds::json).collect();
            json!([start, end, boxes, layer.page, mark[4]])
        })
    }
}
