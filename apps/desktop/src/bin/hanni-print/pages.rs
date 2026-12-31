//! Shares the lines and images of a book out among pages.
use crate::{
    Request,
    block::{Block, Run},
    text::{Line, Setter, Style},
};
use krilla::{
    Document,
    annotation::{LinkAnnotation, Target},
    color::rgb,
    destination::XyzDestination,
    geom::{PathBuilder, Point, Rect, Size, Transform},
    image::Image,
    metadata::Metadata,
    outline::{Outline, OutlineNode},
    page::PageSettings,
    paint::Fill,
};
use std::collections::HashMap;

const MM: f32 = 72.0 / 25.4;
/// A pixel of an image, at 96 per inch.
const PIXEL: f32 = 0.75;

/// By number, with their width and height.
type Images = HashMap<usize, (Image, f32, f32)>;
type Place = (usize, f32);

enum Item {
    Line(Line),
    Image(Image, Size),
    Rule(f32),
}
impl Item {
    fn height(&self) -> f32 {
        match self {
            Self::Line(l) => l.height,
            Self::Image(_, size) => size.height(),
            Self::Rule(h) => *h,
        }
    }
}

/// What a block becomes: the space around it and its parts, which can end up in several pages.
struct Flow {
    before: f32,
    after: f32,
    items: Vec<Item>,
    /// Whether it needs to share a page with what follows.
    heading: bool,
    /// The destinations that start here.
    marks: Vec<usize>,
}
impl Flow {
    /// The least that has to go together at the start: two lines, or three if there are no more.
    fn lead(&self) -> f32 {
        let n = if self.items.len() <= 3 { 3 } else { 2 };
        self.items.iter().take(n).map(Item::height).sum()
    }
}

struct Press {
    document: Document,
    size: PageSettings,
    width: f32,
    height: f32,
    margin: f32,
    font: f32,
    setter: Setter,
    page: Vec<(f32, Item)>,
    pages: usize,
    /// How much of the page is in use, and the space that the last block wants below.
    used: f32,
    gap: f32,
    /// Headings wait here to share a page with what follows.
    waiting: Vec<Flow>,
    /// Page and height of each destination being measured.
    places: Vec<Option<Place>>,
    /// Absent during the first pass that locates forward links.
    targets: Option<Vec<Option<Place>>>,
}

impl Press {
    fn room(&self) -> f32 {
        self.height - 2.0 * self.margin
    }
    fn column(&self) -> f32 {
        self.width - 2.0 * self.margin
    }

    fn finish_page(&mut self) {
        let items = std::mem::take(&mut self.page);
        self.pages += 1;
        self.used = 0.0;
        self.gap = 0.0;
        let Some(targets) = &self.targets else { return };
        // The title has no number, nor do pages without a margin for it.
        let number = (self.pages > 1 && self.margin >= 10.0 * MM).then(|| {
            let run = Run {
                text: self.pages.to_string(),
                ..Run::default()
            };
            let style = Style {
                size: self.font * 0.8,
                center: true,
                ..Style::default()
            };
            self.setter
                .lines(&[run], style, self.width - 2.0 * self.margin)
        });
        let mut page = self.document.start_page_with(self.size.clone());
        for (y, item) in &items {
            let Item::Line(line) = item else { continue };
            for link in &line.links {
                let Some(&Some((number, top))) = targets.get(link.target) else {
                    continue;
                };
                if let Some(rect) = Rect::from_xywh(
                    self.margin + link.left,
                    self.margin + y,
                    link.right - link.left,
                    line.height,
                ) {
                    let at = XyzDestination::new(number, Point::from_xy(0.0, top));
                    let target = Target::Destination(at.into());
                    page.add_annotation(LinkAnnotation::new(rect, target).into());
                }
            }
        }
        let mut surface = page.surface();
        for (y, item) in items {
            let y = y + self.margin;
            match item {
                Item::Line(line) => line.draw(&mut surface, self.margin, y),
                Item::Image(image, size) => {
                    let x = (self.width - size.width()) / 2.0;
                    surface.push_transform(&Transform::from_translate(x, y));
                    surface.draw_image(image, size);
                    surface.pop();
                }
                Item::Rule(h) => {
                    let mut path = PathBuilder::new();
                    let w = self.width - 2.0 * self.margin;
                    if let Some(r) = Rect::from_xywh(self.margin, y, w, h) {
                        path.push_rect(r);
                    }
                    if let Some(path) = path.finish() {
                        surface.set_stroke(None);
                        surface.set_fill(Some(Fill {
                            paint: rgb::Color::new(150, 150, 150).into(),
                            ..Fill::default()
                        }));
                        surface.draw_path(&path);
                    }
                }
            }
        }
        for line in number.iter().flatten() {
            let y = self.height - (self.margin + line.height) / 2.0;
            line.draw(&mut surface, self.margin, y);
        }
        surface.finish();
        page.finish();
    }

    fn add(&mut self, flow: Flow) {
        if flow.heading {
            self.waiting.push(flow);
            return;
        }
        let mut together = std::mem::take(&mut self.waiting);
        together.push(flow);
        let (mut need, mut gap) = (0.0, self.gap);
        for (i, f) in together.iter().enumerate() {
            if self.used > 0.0 || i > 0 {
                need += f.before.max(gap);
            }
            need += if i + 1 == together.len() {
                f.lead()
            } else {
                f.items.iter().map(Item::height).sum()
            };
            gap = f.after;
        }
        if self.used > 0.0 && self.used + need > self.room() {
            self.finish_page();
        }
        for f in together {
            self.place(f);
        }
    }

    fn place(&mut self, flow: Flow) {
        if self.used > 0.0 {
            self.used += flow.before.max(self.gap);
        }
        let mut items = flow.items.into_iter().peekable();
        let mut marks = flow.marks;
        let mut first = true;
        while items.peek().is_some() {
            // How many fit. No page ends with the first line of a block or starts with the last.
            let rest = items.len();
            let mut take = 0;
            let mut end = self.used;
            // `clone` is not possible for images, so the heights are read as they are taken.
            let mut now = Vec::new();
            while let Some(item) = items.peek() {
                if end + item.height() > self.room() + 0.01 && (self.used > 0.0 || take > 0) {
                    break;
                }
                end += item.height();
                take += 1;
                now.extend(items.next());
            }
            let mut keep = take;
            if take < rest {
                if rest - keep == 1 && keep > 0 {
                    keep -= 1;
                }
                if first && keep == 1 {
                    keep = 0;
                }
                if keep == 0 && self.used == 0.0 {
                    keep = take;
                }
            }
            let back = now.split_off(keep);
            for item in now {
                for mark in marks.drain(..) {
                    self.places[mark] = Some((self.pages, self.used + self.margin));
                }
                let h = item.height();
                self.page.push((self.used, item));
                self.used += h;
            }
            first &= keep == 0;
            if take < rest {
                self.finish_page();
            }
            items = back
                .into_iter()
                .chain(items)
                .collect::<Vec<_>>()
                .into_iter()
                .peekable();
        }
        self.gap = flow.after;
    }

    /// Ends the page, if it has something.
    fn break_page(&mut self) {
        for f in std::mem::take(&mut self.waiting) {
            self.place(f);
        }
        if self.used > 0.0 {
            self.finish_page();
        }
    }

    fn text(&mut self, runs: &[Run], style: Style) -> Vec<Item> {
        let width = self.column();
        self.setter
            .lines(runs, style, width)
            .into_iter()
            .map(Item::Line)
            .collect()
    }

    fn block(&mut self, block: &Block, images: &Images) -> Option<Flow> {
        let em = self.font;
        let mut flow = Flow {
            before: em * 0.8,
            after: em * 0.8,
            items: Vec::new(),
            heading: false,
            marks: Vec::new(),
        };
        match block {
            Block::Heading(level, runs) => {
                let scale = [2.0, 1.5, 1.2, 1.1, 1.0, 1.0][usize::from(level.clamp(&1, &6) - 1)];
                flow.before = em * scale;
                flow.after = em * 0.6;
                let style = Style {
                    size: em * scale,
                    bold: true,
                    ..Style::default()
                };
                flow.items = self.text(runs, style);
                flow.heading = true;
            }
            Block::Para {
                runs,
                indent,
                quote,
            } => {
                let start = (f32::from(*indent) * em * 1.5).min(self.column() / 2.0);
                let style = Style {
                    size: em,
                    italic: *quote,
                    start,
                    end: if *quote { em * 1.5 } else { 0.0 },
                    ..Style::default()
                };
                flow.items = self.text(runs, style);
            }
            Block::Pre(text) => {
                let style = Style {
                    size: em * 0.95,
                    ..Style::default()
                };
                for line in text.trim_end().lines() {
                    let run = Run {
                        text: tabs(line),
                        mono: true,
                        ..Run::default()
                    };
                    flow.items.extend(self.text(&[run], style));
                }
            }
            Block::Image { id, .. } => {
                let (image, w, h) = images.get(id)?;
                let scale = (self.column() / w).min(self.room() * 0.7 / h).min(PIXEL);
                let size = Size::from_wh((w * scale).max(1.0), (h * scale).max(1.0))?;
                flow.items.push(Item::Image(image.clone(), size));
            }
            Block::Rule => {
                flow.before = em * 1.2;
                flow.after = em * 1.2;
                flow.items.push(Item::Rule(0.7));
            }
        }
        (!flow.items.is_empty()).then_some(flow)
    }

    fn title(&mut self, book: &Request) {
        self.used = self.room() * 0.25;
        for (text, size, bold) in [
            (book.title.clone(), 2.0, true),
            (book.authors.join(", "), 1.2, false),
        ] {
            let style = Style {
                size: self.font * size,
                bold,
                italic: !bold,
                center: true,
                ..Style::default()
            };
            let run = Run {
                text,
                ..Run::default()
            };
            if !run.text.is_empty() {
                let items = self.text(&[run], style);
                self.place(Flow {
                    before: 0.0,
                    after: self.font,
                    items,
                    heading: false,
                    marks: Vec::new(),
                });
            }
        }
        self.finish_page();
    }
}

/// Code uses columns of 8 letters.
fn tabs(line: &str) -> String {
    let (mut out, mut column) = (String::new(), 0);
    for c in line.chars() {
        let n = if c == '\t' { 8 - column % 8 } else { 1 };
        out.extend(std::iter::repeat_n(if c == '\t' { ' ' } else { c }, n));
        column += n;
    }
    if out.is_empty() { " ".into() } else { out }
}

/// Level, title, chapter and block.
type Entry = (u8, String, usize, usize);

/// Each entry goes inside the last one before it that is more important.
fn outline(entries: &[Entry], places: &[Option<Place>]) -> Outline {
    let mut open: Vec<(u8, OutlineNode)> = Vec::new();
    let mut out = Outline::new();
    let mut close = |open: &mut Vec<(u8, OutlineNode)>, level: u8| {
        while open.last().is_some_and(|(l, _)| *l >= level) {
            let Some((_, node)) = open.pop() else { break };
            match open.last_mut() {
                Some((_, parent)) => parent.push_child(node),
                None => out.push_child(node),
            }
        }
    };
    for ((level, title, ..), place) in entries.iter().zip(places) {
        let Some((page, y)) = *place else { continue };
        close(&mut open, *level);
        let at = XyzDestination::new(page, Point::from_xy(0.0, y));
        open.push((*level, OutlineNode::new(title.clone(), at)));
    }
    close(&mut open, 0);
    out
}

fn decode(data: Vec<u8>) -> Option<Image> {
    let read = match data.get(..4)? {
        [0x89, b'P', b'N', b'G'] => Image::from_png,
        [0xff, 0xd8, ..] => Image::from_jpeg,
        b"GIF8" => Image::from_gif,
        b"RIFF" => Image::from_webp,
        _ => return None,
    };
    read(data.into(), true).ok()
}

/// Krilla reads the images at the end, and one that is damaged spoils the PDF.
fn readable(image: &Image) -> bool {
    let mut document = Document::new();
    let mut page = document.start_page();
    if let Some(size) = Size::from_wh(1.0, 1.0) {
        page.surface().draw_image(image.clone(), size);
    }
    page.finish();
    document.finish().is_ok()
}

pub fn write(book: &Request, images: Vec<(usize, u32, u32, Vec<u8>)>) -> Option<Vec<u8>> {
    let mut images = images
        .into_iter()
        .filter_map(|(id, w, h, data)| Some((id, (decode(data)?, w as f32, h as f32))))
        .collect();
    set(book, &images).or_else(|| {
        images.retain(|_, (image, ..)| readable(image));
        set(book, &images)
    })
}

fn set(book: &Request, images: &Images) -> Option<Vec<u8>> {
    let (width, height) = (book.width * MM, book.height * MM);
    let mut press = Press {
        document: Document::new(),
        size: PageSettings::from_wh(width, height)?,
        width,
        height,
        margin: book.margin * MM,
        font: book.font,
        setter: Setter::new(&book.language)?,
        page: Vec::new(),
        pages: 0,
        used: 0.0,
        gap: 0.0,
        waiting: Vec::new(),
        places: Vec::new(),
        targets: None,
    };
    // Krilla needs the destination when closing the source page. Measure first
    // for books with links, keeping only coordinates between passes.
    if book.targets.iter().any(Option::is_some) {
        paginate(&mut press, book, images, book.targets.iter().copied());
    }
    press.targets = Some(std::mem::take(&mut press.places));
    let entries = book
        .outline
        .iter()
        .map(|&(_, _, chapter, block)| Some((chapter, block)));
    paginate(&mut press, book, images, entries);
    let mut meta = Metadata::new()
        .title(book.title.clone())
        .authors(book.authors.clone())
        .creator("Hanni".into());
    if !book.language.is_empty() {
        meta = meta.language(book.language.clone());
    }
    press.document.set_metadata(meta);
    press
        .document
        .set_outline(outline(&book.outline, &press.places));
    press.document.finish().ok()
}

fn paginate(
    press: &mut Press,
    book: &Request,
    images: &Images,
    destinations: impl Iterator<Item = Option<(usize, usize)>>,
) {
    press.pages = 0;
    // A title already printed as the opening paragraph needs no separate
    // title-only sheet. Keep the sheet when it also carries author credits.
    let starts_with_title = match book.chapters.iter().flatten().next() {
        Some(Block::Heading(_, runs) | Block::Para { runs, .. }) => {
            let text: String = runs.iter().map(|r| r.text.as_str()).collect();
            text.split_whitespace().eq(book.title.split_whitespace())
        }
        _ => false,
    };
    if !starts_with_title || !book.authors.is_empty() {
        press.title(book);
    }
    let mut starts: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (i, destination) in destinations.enumerate() {
        press.places.push(None);
        if let Some(key) = destination {
            starts.entry(key).or_default().push(i);
        }
    }
    // Blocks that show nothing leave their entries to the next one.
    let mut marks = Vec::new();
    for (c, chapter) in book.chapters.iter().enumerate() {
        for (b, block) in chapter.iter().enumerate() {
            marks.extend(starts.remove(&(c, b)).unwrap_or_default());
            if let Some(mut flow) = press.block(block, images) {
                flow.marks = std::mem::take(&mut marks);
                press.add(flow);
            }
        }
        press.break_page();
    }
}
