//! One layout worker per open book.
// Only one viewport is in flight; resize and trackpad events are coalesced.
use crate::{
    Job, State,
    reader::{Panel, Request},
};
use hanni_desktop::catalog::{
    fixed::Heading,
    publisher::{Destination, Location, Publisher},
    reading::{AUTO_THEME, Images, page_theme},
};
use rune::{AppHandle, LiveRegion, Pixels, Tx};
use serde_json::{Value, json};
use std::{io::Write, path::PathBuf, process::Stdio, sync::mpsc};
use uuid::Uuid;

const PAGE_ERROR: &str = "Could not display that page. Try again or jump to another page.";
const BLANK_PAGE: &str = "Hanni could not draw a page of this PDF, so it is blank.";
const BLANK_CHAPTER: &str = "Hanni could not open this chapter, so it is blank.";

/// A recognition of the whole comic, running while the user reads.
pub struct Volume {
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub done: usize,
    pub languages: String,
}

/// Text recognition for the comic pages on screen.
#[derive(Default)]
pub struct Lettering {
    pub pages: Vec<usize>,
    pub recognized: bool,
    /// Set while a recognition runs. Dropping the reader cancels it.
    pub job: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub volume: Option<Volume>,
    /// Texts on the current frame.
    pub texts: Vec<[f32; 4]>,
    pub over_text: bool,
    /// Shown briefly after a recognition, until `outlines_due` on the app clock.
    pub outlines: Vec<[f32; 4]>,
    pub outlines_due: Option<f64>,
    pub message: String,
    pub setup: bool,
}
impl Lettering {
    /// Whether a click or drag at this point selects text. Uses the same margin as the
    /// selection itself.
    pub fn at(&self, x: f32, y: f32) -> bool {
        self.texts
            .iter()
            .any(|&[l, t, w, h]| x >= l - 5. && y >= t - 5. && x < l + w + 5. && y < t + h + 5.)
    }
    pub fn cancel(&self) {
        if let Some(job) = &self.job {
            job.store(true, std::sync::atomic::Ordering::Relaxed)
        }
    }
}
impl Lettering {
    pub fn cancel_volume(&self) {
        if let Some(volume) = &self.volume {
            volume
                .cancel
                .store(true, std::sync::atomic::Ordering::Relaxed)
        }
    }
}
impl Drop for Lettering {
    fn drop(&mut self) {
        self.cancel();
        self.cancel_volume()
    }
}

pub enum PanelJump {
    Contents,
    Match(usize),
}

pub struct Layout {
    pub lettering: Lettering,
    pub fixed: bool,
    pub comic: bool,
    pub width_percent: i32,
    pub page_number: rune::TextEdit,
    pub thumb_start: usize,
    pub thumbs: Vec<Pixels>,
    pub id: Uuid,
    pub key: String,
    pub tools: crate::tools::Tools,
    send: mpsc::Sender<Value>,
    pub sections: Vec<Destination>,
    pub pos: Location,
    displayed: Location,
    /// See `Publisher::shift`.
    pub shift: i32,
    pub pixels: Option<Pixels>,
    /// Size of the viewport `pixels` was drawn for.
    pub frame: [u32; 2],
    /// Color at the edge of that page, to fill the space around it meanwhile.
    pub backdrop: u32,
    /// Set by a change that should carry the page to its new layout, not by a window resize.
    pub glide: bool,
    pub motion: Option<crate::motion::Motion>,
    /// The pointer is close to the left or right edge of the page.
    pub edge: Option<bool>,
    /// Point of the progress bar under the pointer, from 0 to 1.
    pub seek: Option<f32>,
    pub text: String,
    pub text_mode: bool,
    pub page_text: rune::TextEdit,
    pub page: usize,
    pub count: usize,
    pub full: bool,
    pub top: bool,
    pub bottom: bool,
    /// Section, anchor and shift.
    pub history: Vec<[i32; 3]>,
    pub size: [u32; 2],
    app_dark: bool,
    busy: bool,
    pub(crate) pending: Option<(&'static str, i32)>,
    legacy: i32,
    quote: String,
    /// The place in a PDF page to show next, in fractions of it.
    pub target: Option<[f32; 4]>,
    /// Links on the visible pages or continuous strip.
    pub page_links: Vec<crate::links::Link>,
    /// The one under the pointer.
    pub over_link: Option<usize>,
    /// The web address that was pressed, until the reader opens it or not.
    pub address: Option<crate::links::Address>,
    /// The contents of a PDF. They arrive after its first page, and many have none.
    pub headings: Vec<Heading>,
    /// Show the pages of a PDF in the panel, instead of its contents.
    pub show_pages: bool,
    /// The heading that was pressed, until the page moves. It can be too close to the end of the
    /// book to reach the top of the window, or share its place with others.
    pub chosen: Option<usize>,
    /// A side panel requested a destination. Its page is known only after layout.
    pub panel_jump: Option<PanelJump>,
    /// Page and fraction of it near the top of the window.
    at: f64,
}
impl Layout {
    fn new(book: &mut Publisher, send: mpsc::Sender<Value>) -> Self {
        let fixed = matches!(book.book, Images::Fixed(_));
        let comic = matches!(&book.book, Images::Fixed(doc) if doc.comic);
        Self {
            lettering: Default::default(),
            fixed,
            comic,
            width_percent: 100,
            page_number: Default::default(),
            thumb_start: 0,
            thumbs: vec![],
            id: Uuid::new_v4(),
            key: book.key.clone(),
            tools: crate::tools::Tools::new(std::mem::take(&mut book.notebook)),
            send,
            sections: book.sections.clone(),
            pos: book.location,
            displayed: book.location,
            shift: book.shift,
            pixels: None,
            frame: [0; 2],
            backdrop: 0,
            glide: false,
            motion: None,
            edge: None,
            seek: None,
            text: String::new(),
            text_mode: false,
            page_text: Default::default(),
            page: 1,
            count: 1,
            full: false,
            top: true,
            bottom: false,
            history: vec![],
            size: [0, 0],
            app_dark: false,
            busy: false,
            pending: None,
            legacy: book.legacy,
            quote: std::mem::take(&mut book.quote),
            target: None,
            page_links: vec![],
            over_link: None,
            address: None,
            headings: vec![],
            show_pages: false,
            chosen: None,
            panel_jump: None,
            at: 0.,
        }
    }
    pub fn start(mut book: Publisher, ui: AppHandle<State>) -> Option<Self> {
        let (send, receive) = mpsc::channel();
        let layout = Self::new(&mut book, send);
        let id = layout.id;
        let fixed = layout.fixed;
        let comic = layout.comic;
        let path = if fixed {
            // The reader already owns the verified file.
            hanni_desktop::catalog::fixed::helper(comic)?;
            None
        } else {
            Some(hanni_desktop::catalog::helpers::layout()?)
        };
        std::thread::spawn(move || {
            if render(path, book, receive, id, &ui).is_err() {
                ui.update(move |s, tx| {
                    if let Some(r) = &mut s.reader
                        && r.layout.as_ref().is_some_and(|l| l.id == id)
                    {
                        if r.layout.take().unwrap().full {
                            tx.set_full_screen(false)
                        }
                        if fixed {
                            s.reader = None;
                            s.status = if comic {
                                "Comic page unavailable. Check the archive and image codecs."
                            } else {
                                "PDF page unavailable. Check the file."
                            }
                            .into();
                            tx.announce(s.status.clone(), LiveRegion::Assertive);
                            tx.focus("read", true);
                            return;
                        }
                        r.error = Some("CSS engine unavailable. Using simplified text.");
                        s.display_passage(tx);
                    }
                });
            }
        });
        Some(layout)
    }
    pub fn rtl(&self) -> bool {
        self.comic && self.pos[6] == 1
    }
    pub fn spread_start(&self, index: usize) -> usize {
        if self.spread() && index > 0 {
            (index - 1) / 2 * 2 + 1
        } else {
            index
        }
    }
    pub fn spread(&self) -> bool {
        self.comic && self.pos[3] == 1 && self.pos[7] == 1
    }
    pub fn last_displayed(&self) -> usize {
        if self.spread() && self.section() > 0 {
            (self.section() + 1).min(self.sections.len() - 1)
        } else {
            self.section()
        }
    }
    fn update_page_text(&mut self, info: &Value) {
        self.text = info["text"].as_str().unwrap_or_default().into();
        // A PDF viewport can span pages or show only a few words at high zoom.
        let content = info["pageText"].as_str().unwrap_or(&self.text);
        self.page_text = rune::TextEdit::new(content);
        self.page_text.set_caret(0);
    }

    fn report_panel_jump(&mut self, panel: Panel, mac_accessibility: bool, tx: &mut Tx) {
        match (self.panel_jump.take(), panel) {
            (Some(PanelJump::Contents), Panel::Contents) => {}
            (Some(PanelJump::Match(index)), Panel::Find) => {
                // Move from the activated result only if the user hasn't moved on.
                if mac_accessibility && tx.focus_within(&format!("result-{index}")) {
                    tx.focus("book-page", true);
                }
            }
            _ => return,
        }
        // Keep Rune's window announcement in sync with the rendered page.
        tx.announce(self.page_label(), LiveRegion::Polite);
    }

    pub fn page_label(&self) -> String {
        if self.last_displayed() > self.section() {
            return format!(
                "Pages {}–{} of {}",
                self.section() + 1,
                self.last_displayed() + 1,
                self.sections.len()
            );
        }
        let page = format!("Page {} of {}", self.page, self.count);
        if self.fixed {
            page
        } else {
            format!("{} · {page}", self.sections[self.section()].2)
        }
    }
    /// Whether chapters follow each other on the screen, without a page turn between them.
    fn flow(&self) -> bool {
        !self.fixed && self.pos[3] == 0
    }
    /// Whether there is anything before and after what is on screen.
    pub fn around(&self) -> (bool, bool) {
        let path = &self.sections[self.section()].0;
        if self.fixed {
            let strip = self.comic && self.pos[3] == 0;
            return (
                self.section() > 0 || strip && !self.top,
                if strip {
                    !self.bottom
                } else {
                    self.last_displayed() + 1 < self.sections.len()
                },
            );
        }
        if self.flow() {
            return (!self.top, !self.bottom);
        }
        (
            *path != self.sections[0].0 || !self.top,
            *path != self.sections.last().unwrap().0 || !self.bottom,
        )
    }
    /// Contents entries that share the document of this one, as a half-open range.
    fn document(&self, index: usize) -> (usize, usize) {
        let path = &self.sections[index].0;
        let same = |s: &&Destination| s.0 == *path;
        (
            index - self.sections[..index].iter().rev().take_while(same).count(),
            index + self.sections[index..].iter().take_while(same).count(),
        )
    }
    /// How much of the book has been reached. Sections of a book count the same.
    pub fn progress(&self) -> f32 {
        let total = self.sections.len() as f32;
        if self.fixed {
            return (self.last_displayed() + 1) as f32 / total;
        }
        // The last chapter can be too short to ever reach the top of the screen.
        if self.flow() && self.bottom {
            return 1.;
        }
        let (first, end) = self.document(self.section());
        let read = self.page as f32 / self.count.max(1) as f32;
        (first as f32 + (end - first) as f32 * read) / total
    }
    fn page_at(&self, share: f32) -> usize {
        let total = self.sections.len();
        ((share * total as f32).ceil() as usize).clamp(1, total) - 1
    }
    pub fn seek_label(&self, share: f32) -> String {
        if self.fixed {
            return format!(
                "Page {} of {}",
                self.page_at(share) + 1,
                self.sections.len()
            );
        }
        let index = self.page_at(share);
        let percent = format!("{:.0}%", share * 100.);
        // The place of each entry inside a shared document is not known until it is open.
        match self.document(index) {
            (first, end) if end - first == 1 => {
                format!("{} · {percent}", self.sections[index].2)
            }
            _ => percent,
        }
    }
    /// Go to a point of the progress bar. Back returns from it.
    pub fn seek_to(&mut self, share: f32) {
        let index = self.page_at(share);
        self.history.push([self.pos[0], self.pos[1], self.shift]);
        if self.fixed {
            self.visit(index, false);
            return;
        }
        let (first, end) = self.document(index);
        let inside = (share * self.sections.len() as f32 - first as f32) / (end - first) as f32;
        self.pos[0] = first as i32;
        self.pos[1] = -1;
        self.request("jump", (inside.clamp(0., 1.) * 10000.).round() as i32);
    }
    /// Whether the panel has the contents of a PDF, instead of pages.
    pub fn shows_headings(&self) -> bool {
        !self.show_pages && !self.headings.is_empty()
    }
    /// The heading being read, by its place: some documents do not have them in order.
    pub fn heading(&self) -> Option<usize> {
        if self.chosen.is_some() {
            return self.chosen;
        }
        let places = self.headings.iter().enumerate().filter_map(|(i, h)| {
            let (page, _, y) = h.place?;
            Some((i, page as f64 + f64::from(y).min(0.999)))
        });
        places
            .filter(|(_, at)| *at <= self.at)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
    pub fn section(&self) -> usize {
        self.pos[0] as usize
    }
    pub fn resize(&mut self, w: f32, h: f32, app_dark: bool) {
        let size = [
            (w.round() as u32).clamp(120, 4096),
            (h.round() as u32).clamp(100, 4096),
        ];
        let recolor = !self.fixed
            && self.pos[2] == 0
            && self.pos[7] == i32::from(AUTO_THEME)
            && self.app_dark != app_dark;
        self.app_dark = app_dark;
        if size != self.size || recolor {
            self.size = size;
            self.request("layout", 0);
        }
    }
    pub fn request(&mut self, op: &'static str, delta: i32) {
        if self.size[0] == 0 {
            return;
        }
        if !matches!(op, "preview" | "select") {
            self.dismiss();
            self.clear_selection();
            // Outlines and messages describe the frame being replaced.
            self.lettering.outlines.clear();
            self.lettering.outlines_due = None;
            if self.lettering.job.is_none() {
                self.lettering.message.clear();
            }
        }
        if self.busy {
            match (&mut self.pending, op) {
                (Some((other, _)), "preview") if *other != "preview" => {}
                (Some(("scroll", old)), "scroll") => *old = old.saturating_add(delta),
                (Some(("start" | "last" | "link" | "jump", _)), "layout") => {}
                _ => self.pending = Some((op, delta)),
            }
            return;
        }
        let (path, fragment, _) = &self.sections[self.section()];
        let [w, h] = self.size;
        if op == "preview" {
            let msg = json!({"op":op,"path":path,"w":w,"h":h,"pick":self.tools.pick,"area":self.tools.area});
            self.busy = self.send.send(msg).is_ok();
            return;
        }
        let targets: Vec<_> = self
            .sections
            .iter()
            .enumerate()
            .filter(|(_, s)| s.0 == *path && !s.1.is_empty())
            .map(|(i, s)| (i, &s.1))
            .collect();
        if matches!(op, "start" | "last" | "turn" | "scroll" | "link" | "jump") {
            self.tools.flash = None;
            self.chosen = None;
        }
        let mut marks: Vec<_> = self
            .tools
            .book
            .marks
            .iter()
            .filter(|m| {
                m.color != 0
                    // An old highlight whose words were not found: its offsets are of no use.
                    && (!self.fixed || self.comic || !m.area.is_empty())
                    && (self.fixed
                        || self.flow() && m.section < self.sections.len()
                        || self.sections.get(m.section).is_some_and(|s| s.0 == *path))
            })
            .map(|m| {
                if m.area.is_empty() {
                    json!([m.start, m.end, m.color, m.section, m.quote])
                } else {
                    json!([m.start, m.end, m.color, m.section, m.area])
                }
            })
            .collect();
        if let Some(m) = &self.tools.flash {
            marks.push(if m.area.is_empty() {
                json!([m.start, m.end, 5, self.section(), m.quote])
            } else {
                json!([m.start, m.end, 5, m.section, m.area])
            })
        }
        let pick = if op == "select" {
            self.tools.pick.take()
        } else {
            None
        };
        // The same slot controls spreads for comics. Only resolve reflowable pages.
        let mut style = self.pos;
        if !self.fixed {
            style[7] = page_theme(style[7] as u8, self.app_dark).into();
        }
        let msg = json!({"marks":marks,"pick":pick,"area":self.tools.area,"targets":targets,"w":w,"h":h,"path":path,"fragment":fragment,"style":&style[2..],"anchor":self.pos[1],"shift":self.shift,
            "glide":std::mem::take(&mut self.glide) && op == "layout",
            "legacy":self.legacy,"quote":self.quote,"target":self.target.take(),"op":op,"delta":delta,"section":self.section()});
        self.legacy = 0;
        self.quote.clear();
        self.busy = self.send.send(msg).is_ok();
    }
    // A rapid sequence of turns can already have a newer destination queued.
    // Only roll back if this was the last request.
    fn failed_turn(&mut self) -> bool {
        self.busy = false;
        if let Some((op, delta)) = self.pending.take() {
            self.request(op, delta);
            return false;
        }
        self.panel_jump = None;
        self.pos = self.displayed;
        true
    }

    pub fn visit(&mut self, index: usize, last: bool) {
        if index >= self.sections.len() {
            return;
        }
        self.pos[0] = self.spread_start(index) as i32;
        self.pos[1] = -1;
        self.request(if last { "last" } else { "start" }, 0);
    }
    pub fn advance(&mut self, delta: i32, scroll: bool) {
        if delta == 0 {
            return;
        }
        let direction = delta.signum();
        if self.fixed {
            if self.spread() {
                let page = if direction > 0 {
                    self.last_displayed() + 1
                } else {
                    self.section().saturating_sub(2)
                };
                self.visit(page, false)
            } else if self.comic && self.pos[3] == 0 && !scroll {
                self.request("scroll", direction * (self.size[1] as i32 * 9 / 10))
            } else if scroll && self.pos[3] == 0 {
                self.request("scroll", delta)
            } else if let Some(page) = self.section().checked_add_signed(direction as isize) {
                self.visit(page, false)
            }
            return;
        }
        if self.flow() {
            if scroll {
                self.request("scroll", delta)
            } else {
                self.request("turn", direction)
            }
            return;
        }
        if !self.busy && ((delta < 0 && self.top) || (delta > 0 && self.bottom)) {
            // Several TOC anchors can share one spine document. Never loop
            // back into it after reaching its final viewport.
            let mut i = self.section();
            while let Some(next) = i.checked_add_signed(direction as isize) {
                if next >= self.sections.len() {
                    break;
                }
                if self.sections[next].0 != self.sections[i].0 {
                    self.visit(next, delta < 0);
                    break;
                }
                i = next;
            }
        } else if !scroll || !self.busy {
            self.request("turn", direction)
        }
    }
    pub fn comic_pages(&mut self, double: bool) {
        self.pos[7] = i32::from(double);
        self.set(3, 1);
    }
    pub fn set(&mut self, index: usize, value: i32) {
        self.glide = true;
        if self.fixed {
            match index {
                6 if self.comic => self.pos[index] = value.clamp(0, 1),
                4 => {
                    self.pos[3] = 0;
                    self.pos[4] = value.clamp(10, 300);
                }
                3 => {
                    self.pos[3] = value;
                    self.pos[4] = 100;
                    self.pos[5] = 0;
                }
                _ => return,
            }
            self.pos[0] = self.spread_start(self.section()) as i32;
            self.request("layout", 0);
            return;
        }
        if index >= 4 && index != 6 {
            self.pos[2] = 0;
        }
        self.pos[index] = value;
        self.request("layout", 0);
    }
    pub fn back(&mut self) {
        if let Some([section, anchor, shift]) = self.history.pop() {
            self.tools.flash = None;
            self.chosen = None;
            self.pos[0] = self.spread_start(section as usize) as i32;
            self.pos[1] = anchor;
            self.shift = shift;
            self.request("layout", 0);
        }
    }
    pub fn follow_chapter(&mut self, index: usize, part: String) {
        self.history.push([self.pos[0], self.pos[1], self.shift]);
        self.pos[0] = index as i32;
        self.pos[1] = -1;
        self.quote = part;
        self.request("link", 0);
    }
    pub fn click(&mut self, x: f32) {
        if self.full || self.pos[3] == 1 {
            self.advance(
                if (x < self.size[0] as f32 * if self.comic { 0.5 } else { 0.4 }) ^ self.rtl() {
                    -1
                } else {
                    1
                },
                false,
            );
        }
    }
}
fn render(
    path: Option<PathBuf>,
    book: Publisher,
    receive: mpsc::Receiver<Value>,
    id: Uuid,
    ui: &AppHandle<State>,
) -> Result<(), Box<dyn std::error::Error>> {
    let Some(path) = path else {
        let Images::Fixed(doc) = &book.book else {
            return Err("Missing layout engine".into());
        };
        if doc.comic {
            return render_frames(receive, id, ui, [true, true], |msg| {
                Ok(doc.comic_frame(msg)?)
            });
        }
        let mut view = hanni_desktop::catalog::fixed::PdfView::new(doc.clone());
        return render_frames(receive, id, ui, [true, false], |msg| Ok(view.frame(msg)?));
    };
    let mut child = hanni_desktop::helper_command(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        book.stream(&mut input)?;
        let mut flow = crate::flow::Flow::new(&book.sections);
        drop(book);
        render_frames(receive, id, ui, [false, false], |msg| {
            let mut ask = |msg: &Value| -> RenderResult<(Value, Vec<u8>)> {
                writeln!(input, "{msg}")?;
                Ok(hanni_desktop::catalog::publisher::read_frame(
                    &mut output,
                    msg,
                )?)
            };
            flow.frame(msg, &mut ask)
        })
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}

type RenderResult<T> = Result<T, Box<dyn std::error::Error>>;

fn render_frames(
    receive: mpsc::Receiver<Value>,
    id: Uuid,
    ui: &AppHandle<State>,
    [fixed, comic]: [bool; 2],
    mut frame: impl FnMut(&Value) -> RenderResult<(Value, Vec<u8>)>,
) -> RenderResult<()> {
    let mut has_frame = false;
    let mut last: Option<crate::motion::Drawn> = None;
    for msg in receive {
        let (info, rgba) = match frame(&msg) {
            Ok(frame) => frame,
            // The book can be read without its contents.
            Err(_) if msg["op"] == "contents" => continue,
            Err(_) if fixed && has_frame => {
                ui.update(move |s, tx| {
                    if let Some(r) = &mut s.reader
                        && let Some(l) = &mut r.layout
                        && l.id == id
                        && l.failed_turn()
                    {
                        r.error = Some(PAGE_ERROR);
                        tx.announce(PAGE_ERROR, LiveRegion::Assertive);
                        tx.instant();
                    }
                });
                continue;
            }
            Err(error) => return Err(error),
        };
        if msg["op"] == "preview" {
            let boxes = serde_json::from_value::<Vec<[f32; 4]>>(info["boxes"].clone())?;
            ui.update(move |s, tx| {
                if let Some(l) = s.layout_mut()
                    && l.id == id
                {
                    l.busy = false;
                    if l.tools.dragging {
                        l.tools.preview = boxes;
                    }
                    if let Some((op, n)) = l.pending.take() {
                        l.request(op, n)
                    }
                    tx.instant();
                }
            });
            continue;
        }
        if msg["op"] == "contents" {
            let headings = serde_json::from_value::<Vec<Heading>>(info["headings"].clone());
            ui.update(move |s, tx| {
                if let Some(l) = s.layout_mut()
                    && l.id == id
                {
                    l.headings = headings.unwrap_or_default();
                    let pages = l.sections.len();
                    for heading in &mut l.headings {
                        heading.place = heading.place.filter(|place| place.0 < pages);
                    }
                    if l.headings.iter().all(|heading| heading.place.is_none()) {
                        l.headings.clear();
                    }
                    tx.instant();
                }
            });
            continue;
        }
        let [w, h] = ["w", "h"].map(|key| msg[key].as_u64().unwrap() as u32);
        has_frame = true;
        let corner = (w as usize - 1) * 4;
        // Comics and PDFs keep the color around the page that their renderers use. The corner
        // could be any part of the drawing.
        let backdrop = match (fixed, comic) {
            (true, true) => 0x1e1f21,
            (true, false) => 0xe4e2dd,
            _ => rgba[corner..corner + 3]
                .iter()
                .fold(0, |color, v| color << 8 | u32::from(*v)),
        };
        let text = if fixed { vec![] } else { rgba.clone() };
        let pixels = Pixels::from_rgba(w, h, rgba);
        let drawn = crate::motion::Drawn::new([w, h], pixels.clone(), text, &info);
        let motion = last
            .as_ref()
            .filter(|_| msg["glide"] == true)
            .and_then(|old| crate::motion::Motion::new(old, &drawn, fixed, backdrop));
        last = Some(drawn);
        ui.update(move |s, tx| {
            let page_active = s.reader.as_ref().is_some_and(|r| r.page_active());
            if let Some(r) = &mut s.reader
                && let Some(l) = &mut r.layout
                && l.id == id
            {
                l.busy = false;
                if msg["section"] == l.pos[0]
                    && !matches!(l.pending, Some(("start" | "last" | "link" | "jump", _)))
                {
                    if let Some(section) = info["section"].as_u64().map(|v| v as usize)
                        && section < l.sections.len()
                        && (l.fixed
                            || l.flow()
                            || l.sections[section].0 == l.sections[l.section()].0)
                    {
                        l.pos[0] = section as i32;
                    }
                    l.pos[1] = info["anchor"].as_i64().unwrap_or(0) as i32;
                    l.shift = info["shift"].as_i64().unwrap_or(0) as i32;
                    if l.fixed {
                        l.width_percent = info["widthPercent"].as_i64().unwrap_or(100) as i32;
                        l.pos[5] = info["pan"].as_i64().unwrap_or(0) as i32;
                    }
                    l.top = info["top"] == true;
                    l.bottom = info["bottom"] == true;
                    l.page = info["page"].as_u64().unwrap_or(1) as usize;
                    l.count = info["count"].as_u64().unwrap_or(1) as usize;
                    l.over_link = None;
                    l.page_links =
                        serde_json::from_value(info["links"].clone()).unwrap_or_default();
                    l.at = info["at"].as_f64().unwrap_or(0.);
                    if l.fixed && !l.comic && l.pixels.is_none() {
                        let _ = l.send.send(json!({"op": "contents"}));
                    }
                    l.pixels = Some(pixels);
                    l.frame = [w, h];
                    l.backdrop = backdrop;
                    let before = l.motion.take();
                    l.motion =
                        motion
                            .filter(|_| !s.reduce_motion && !l.text_mode)
                            .map(|mut motion| {
                                if let Some(before) = before {
                                    motion.follow(&before, tx.clock())
                                }
                                motion
                            });
                    l.displayed = l.pos;
                    if matches!(r.error, Some(PAGE_ERROR | crate::links::ADDRESS_ERROR))
                        && msg["op"] != "layout"
                    {
                        r.error = None;
                    }
                    let blank = if l.fixed { BLANK_PAGE } else { BLANK_CHAPTER };
                    if info["blank"].as_array().is_some_and(|v| !v.is_empty()) {
                        if r.error.is_none() {
                            r.error = Some(blank);
                            tx.announce(blank, LiveRegion::Assertive);
                        }
                    } else if r.error == Some(blank) {
                        r.error = None;
                    }
                    if l.tools.follow(&info["moved"])
                        && let Some(jobs) = &s.jobs
                    {
                        let _ = jobs.send(Job::Read(Request::Notebook(
                            l.key.clone(),
                            l.tools.book.clone(),
                        )));
                    }
                    l.tools.visible = info["visible"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| {
                            let page = v[3].as_u64().map_or(l.section(), |n| n as usize);
                            if page >= l.sections.len() {
                                return None;
                            }
                            Some(crate::tools::Shown {
                                start: v[0].as_i64()? as i32,
                                end: v[1].as_i64()? as i32,
                                boxes: serde_json::from_value(v[2].clone()).ok()?,
                                section: page,
                                area: serde_json::from_value(v[4].clone()).unwrap_or_default(),
                            })
                        })
                        .collect();
                    l.tools.copies =
                        serde_json::from_value(info["copies"].clone()).unwrap_or_default();
                    l.tools.hover = None;
                    if l.comic {
                        l.lettering.recognized = info["recognized"] == true;
                        l.lettering.texts =
                            serde_json::from_value(info["texts"].clone()).unwrap_or_default();
                        l.lettering.over_text = false;
                        l.lettering.pages =
                            serde_json::from_value(info["pages"].clone()).unwrap_or_default();
                    }
                    l.tools.minutes =
                        (info["remaining"].as_u64().unwrap_or(0) as usize).div_ceil(220);
                    if msg["op"] == "select" && l.pending.is_none() && page_active {
                        if let Some(sel) = info["selection"].as_array() {
                            let mark = hanni_desktop::catalog::notebook::Mark {
                                section: info["pickPage"]
                                    .as_u64()
                                    .map(|n| n as usize)
                                    .filter(|&i| i < l.sections.len())
                                    .unwrap_or(l.section()),
                                start: sel[0].as_i64().unwrap_or(0) as i32,
                                end: sel[1].as_i64().unwrap_or(0) as i32,
                                quote: sel[2].as_str().unwrap_or_default().into(),
                                color: 1,
                                note: String::new(),
                                area: serde_json::from_value(info["area"].clone())
                                    .unwrap_or_default(),
                            };
                            l.tools.preview =
                                serde_json::from_value(info["boxes"].clone()).unwrap_or_default();
                            if let Some(i) = l.tools.visible.iter().position(|shown| {
                                if l.fixed && !l.comic {
                                    return shown.section == mark.section
                                        && shown.covers(&l.tools.preview);
                                }
                                (shown.start, shown.end) == (mark.start, mark.end)
                                    && (!l.fixed || shown.section == mark.section)
                            }) {
                                l.open_visible(i, tx);
                            } else {
                                tx.announce(
                                    if mark.quote.is_empty() {
                                        "Area selected".into()
                                    } else {
                                        format!("Selection: {}", mark.quote)
                                    },
                                    LiveRegion::Polite,
                                );
                                l.tools.edit(mark, None);
                                l.tools.popup = true;
                                tx.focus("Amber", true);
                            }
                        } else {
                            let hint = if l.comic {
                                "Drag further to mark an area."
                            } else {
                                "Select up to 4096 characters"
                            };
                            if l.comic && l.lettering.job.is_none() {
                                l.lettering.message = hint.into();
                            }
                            tx.announce(hint, LiveRegion::Polite);
                        }
                    }
                    if matches!(
                        msg["op"].as_str(),
                        Some("turn" | "start" | "last" | "scroll")
                    ) && page_active
                    {
                        if msg["op"] != "scroll" {
                            l.tools.book.turns = l.tools.book.turns.saturating_add(1);
                        }
                        if msg["op"] != "scroll" || l.tools.last.elapsed().as_secs() >= 15 {
                            l.tools.record(r.panel);
                            if let Some(jobs) = &s.jobs {
                                let _ = jobs.send(Job::Read(Request::Notebook(
                                    l.key.clone(),
                                    l.tools.book.clone(),
                                )));
                            }
                        }
                    }
                    l.update_page_text(&info);
                    if l.pending.is_none() {
                        if let Some(jobs) = &s.jobs {
                            let _ = jobs.send(Job::Read(Request::SaveLayout(
                                l.key.clone(),
                                l.pos,
                                (!l.fixed).then_some(l.shift),
                            )));
                        }
                        if l.panel_jump.is_some()
                            && page_active
                            && matches!(r.panel, Panel::Contents | Panel::Find)
                        {
                            l.report_panel_jump(r.panel, crate::reader::mac_accessibility(tx), tx);
                        } else if l.text_mode {
                            tx.scroll_to_y("page-text-scroll", 0.);
                            tx.focus("page-text", true);
                            tx.announce(l.page_label(), LiveRegion::Polite);
                        } else if r.panel == Panel::Text
                            && !l.tools.popup
                            && msg["op"] != "scroll"
                            && msg["op"] != "pan"
                        {
                            tx.focus("book-page", true);
                            tx.announce(l.page_label(), LiveRegion::Polite);
                        }
                    }
                }
                if let Some((op, n)) = l.pending.take() {
                    l.request(op, n)
                }
                if msg["op"] == "turn" && !s.reduce_motion {
                    tx.animated()
                } else {
                    tx.instant()
                }
            }
        });
    }
    Ok(())
}
impl State {
    pub fn layout_mut(&mut self) -> Option<&mut Layout> {
        self.reader.as_mut()?.layout.as_mut()
    }
    /// Let the outlines of recognized text fade out once they have been seen.
    pub(crate) fn poll_outlines(&mut self, now: f64, tx: &mut Tx) -> bool {
        let still = self.reduce_motion;
        let Some(l) = self.layout_mut() else {
            return false;
        };
        let l = &mut l.lettering;
        if l.outlines_due.is_none_or(|due| now < due) {
            return false;
        }
        l.outlines_due = None;
        if l.job.is_none() {
            l.message.clear();
        }
        if still {
            l.outlines.clear();
            tx.instant();
        } else {
            tx.animated();
        }
        true
    }
    pub(crate) fn poll_motion(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(l) = self.layout_mut() else {
            return false;
        };
        let Some(motion) = &mut l.motion else {
            return false;
        };
        let (changed, over) = motion.poll(now, tx);
        if over {
            l.motion = None
        }
        changed
    }
    pub fn full_reading(&mut self, tx: &mut Tx) {
        if self.reader.as_ref().is_some_and(|r| r.panel != Panel::Text) {
            self.reading_panel(Panel::Text, tx)
        }
        if let Some(l) = self.layout_mut() {
            l.full = !l.full;
            tx.set_full_screen(l.full);
            tx.instant();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::Reader;
    use hanni_desktop::catalog::{Catalog, ImportOutcome};
    use rune::{Env, Runtime};

    fn reader_with_layout() -> (Reader, mpsc::Receiver<Value>) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sample.txt");
        std::fs::write(&file, "Chapter 1\n\nA walk by the river.").unwrap();
        let mut db = Catalog::open(&dir.path().join("library")).unwrap();
        let plan = db.plan_import(&file).unwrap();
        let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
            panic!()
        };
        let mut reader = Reader::open(&db, id, None, "Sample".into()).unwrap();
        let mut book = db.layout(&reader.book).unwrap();
        let (send, frames) = mpsc::channel();
        reader.layout = Some(Layout::new(&mut book, send));
        (reader, frames)
    }

    #[test]
    fn page_text_exposes_ranges_and_keeps_selection_separate_from_turns() {
        use rune::{Key, KeyEvent, Mods};
        let (mut reader, frames) = reader_with_layout();
        let l = reader.layout.as_mut().unwrap();
        l.pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
        l.update_page_text(&json!({"text": "Ñandú by the river.\nNext paragraph."}));
        let state = State {
            reader: Some(reader),
            ..Default::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (900., 700.),
            Env::new(false, 1.),
        );
        ui.set_key_platform(rune::KeyPlatform::Mac);
        ui.on_key = Some(|s, e, tx| s.reading_key(&e.key, tx));
        ui.frame(0.);
        ui.frame(0.);
        ui.update(|s, _| {
            let l = s.layout_mut().unwrap();
            (l.busy, l.pending, l.frame) = (false, None, l.size);
        });
        frames.try_iter().count();
        ui.key(KeyEvent::from(Key::Function(7)));
        ui.frame(0.);
        ui.frame(0.);
        ui.update(|_, tx| assert_eq!(tx.focused(), Some("page-text")));
        let tree = ui.accessibility_tree();
        let runs: String = tree
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == rune::accesskit::Role::TextRun)
            .filter_map(|(_, n)| n.value())
            .collect();
        assert!(
            runs.contains("Ñandú by the river.") && runs.contains("Next paragraph."),
            "{runs:?}"
        );
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.is_read_only() && n.text_selection().is_some())
        );
        ui.key(KeyEvent {
            key: Key::Right,
            mods: Mods {
                shift: true,
                ..Default::default()
            },
        });
        ui.frame(0.);
        assert_eq!(ui.state.layout_mut().unwrap().page_text.selected(), "Ñ");
        ui.key(KeyEvent {
            key: Key::Command('c'),
            mods: Mods {
                logo: true,
                ..Default::default()
            },
        });
        ui.frame(0.);
        assert_eq!(ui.take_copy_request().as_deref(), Some("Ñ"));
        ui.key(KeyEvent::from(Key::Delete));
        ui.frame(0.);
        assert!(
            ui.state
                .layout_mut()
                .unwrap()
                .page_text
                .text
                .starts_with("Ñandú")
        );
        // A screen reader can address a word on the next line directly.
        use rune::accesskit::{Action, ActionData, TextPosition, TextSelection};
        let tree = ui.accessibility_tree();
        let (node, line) = tree
            .nodes
            .iter()
            .find(|(_, n)| {
                n.role() == rune::accesskit::Role::TextRun
                    && n.value().is_some_and(|v| v.starts_with("Next"))
            })
            .unwrap();
        assert!(line.word_starts().contains(&5));
        let at = |character_index| TextPosition {
            node: *node,
            character_index,
        };
        assert!(ui.accessibility_action(
            "page-text",
            Action::SetTextSelection,
            Some(ActionData::SetTextSelection(TextSelection {
                anchor: at(0),
                focus: at(4)
            }))
        ));
        ui.frame(0.);
        assert_eq!(ui.state.layout_mut().unwrap().page_text.selected(), "Next");
        assert!(frames.try_recv().is_err());
        ui.key(KeyEvent::from(Key::Function(8)));
        ui.frame(0.);
        assert_eq!(frames.try_recv().unwrap()["op"], "turn");
        ui.update(|s, _| {
            s.layout_mut()
                .unwrap()
                .update_page_text(&json!({"text":"Next page"}))
        });
        ui.frame(0.);
        assert_eq!(ui.state.layout_mut().unwrap().page_text.focus, 0);
        assert!(
            ui.accessibility_tree()
                .nodes
                .iter()
                .any(|(_, n)| n.value() == Some("Next page"))
        );
        ui.key(KeyEvent::from(Key::Escape));
        ui.frame(0.);
        ui.update(|_, tx| assert_eq!(tx.focused(), Some("book-page")));
        ui.update(|s, _| {
            s.layout_mut()
                .unwrap()
                .update_page_text(&json!({"text":"Next page", "pageText":""}))
        });
        ui.frame(0.);
        ui.click("show-page-text");
        ui.frame(0.);
        assert!(ui.state.layout_mut().unwrap().page_text.text.is_empty());
        ui.update(|_, tx| assert_eq!(tx.focused(), Some("page-text")));
        assert!(
            ui.accessibility_json()
                .to_string()
                .contains("No text is available")
        );
        ui.click("close-page-text");
        ui.frame(0.);
        assert!(ui.find("book-page").is_some());
    }

    #[test]
    fn mac_full_screen_menu_toggles_reading_without_opening_find() {
        let item = crate::full_screen_menu();
        let shortcut = item.key_equivalent_shortcut().unwrap();
        assert_eq!(shortcut, &"ctrl+super+f".parse::<rune::Shortcut>().unwrap());
        assert_ne!(shortcut, &"cmd+f".parse::<rune::Shortcut>().unwrap());

        let (reader, _frames) = reader_with_layout();
        let state = State {
            reader: Some(reader),
            ..Default::default()
        };
        let mut rt = Runtime::new(
            state,
            crate::view::library,
            (1024., 768.),
            Env::new(false, 1.),
        );
        for full in [true, false] {
            rt.update(|s, tx| assert!(item.invoke(s, tx)));
            assert_eq!(rt.state.layout_mut().unwrap().full, full);
            assert!(rt.state.reader.as_ref().unwrap().panel == Panel::Text);
        }
    }

    #[test]
    fn rapid_comic_turns_keep_the_latest_target_and_recover_the_visible_page() {
        let (mut reader, frames) = reader_with_layout();
        let l = reader.layout.as_mut().unwrap();
        l.fixed = true;
        l.comic = true;
        l.sections = (0..32)
            .map(|i| (i.to_string(), String::new(), String::new()))
            .collect();
        l.pos = [0, 1_000_000_000, 1, 1, 100, 0, 0, 0, 0, 0];
        l.displayed = l.pos;
        l.size = [1280, 720];
        l.pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
        for _ in 0..20 {
            l.advance(1, false);
        }
        assert_eq!(frames.try_recv().unwrap()["section"], 1);
        assert!(frames.try_recv().is_err());
        assert!(!l.failed_turn());
        assert_eq!(frames.try_recv().unwrap()["section"], 20);
        assert!(l.failed_turn());
        assert!(l.pixels.is_some());
        assert_eq!(l.section(), 0);
        l.advance(1, false);
        assert_eq!(frames.try_recv().unwrap()["section"], 1);
    }

    #[test]
    fn pdf_marks_are_shown_and_opened_by_their_place() {
        use hanni_desktop::catalog::notebook::Mark;
        let (mut reader, frames) = reader_with_layout();
        let l = reader.layout.as_mut().unwrap();
        l.fixed = true;
        l.sections = (0..3)
            .map(|i| (i.to_string(), String::new(), String::new()))
            .collect();
        l.pos = [0, 1_000_000_000, 1, 0, 100, 0, 0, 0, 0, 0];
        l.size = [800, 600];
        let mark = |start, top: f32| Mark {
            section: 2,
            start,
            end: start + 5,
            quote: "river".into(),
            note: String::new(),
            color: 1,
            area: vec![[0.25, top, 0.5, 0.125]],
        };
        // The second shares its offsets with the first. The last was not found on its page.
        l.tools.book.marks = vec![mark(7, 0.25), mark(7, 0.5), mark(7, 0.)];
        l.tools.book.marks[2].area.clear();
        l.request("layout", 0);
        assert_eq!(
            frames.try_recv().unwrap()["marks"],
            json!([
                [7, 12, 1, 2, [[0.25, 0.25, 0.5, 0.125]]],
                [7, 12, 1, 2, [[0.25, 0.5, 0.5, 0.125]]]
            ])
        );
        l.busy = false;
        l.tools.visible = vec![crate::tools::Shown {
            start: 7,
            end: 12,
            boxes: vec![[100., 300., 200., 20.]],
            section: 2,
            area: vec![[0.25, 0.5, 0.5, 0.125]],
        }];
        assert!(l.tools.visible[0].covers(&[[97., 302., 205., 18.]]));
        assert!(!l.tools.visible[0].covers(&[[100., 300., 180., 20.]]));
        assert!(!l.tools.visible[0].covers(&[[100., 322., 200., 20.]]));

        let state = State {
            reader: Some(reader),
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (900., 700.),
            Env::new(false, 1.),
        );
        // Opening the highlight under the pointer takes the one in that place.
        ui.update(|s, tx| s.layout_mut().unwrap().open_visible(0, tx));
        assert_eq!(ui.state.layout_mut().unwrap().tools.editing, Some(1));
        let mut go = |index| {
            ui.update(move |s, tx| {
                s.layout_mut().unwrap().busy = false;
                s.go_mark(index, false, tx)
            });
            let sent = frames.try_iter().last().unwrap();
            (sent["anchor"].clone(), sent["target"].clone())
        };
        assert_eq!(
            go(1),
            (json!(1_000_000_000), json!([0.25, 0.5, 0.5, 0.125]))
        );
        // Its offsets are of no use, so only the page is known.
        assert_eq!(go(2), (json!(1_000_000_000), Value::Null));
    }

    #[test]
    fn search_feedback_follows_the_query_and_the_rendered_destination() {
        use hanni_desktop::catalog::notebook::Matches;
        let (mut reader, _frames) = reader_with_layout();
        let l = reader.layout.as_mut().unwrap();
        l.pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
        let mut ui = Runtime::new(
            State {
                reader: Some(reader),
                ..Default::default()
            },
            crate::view::library,
            (1200., 760.),
            Env::new(false, 1.),
        );
        ui.set_key_platform(rune::KeyPlatform::Mac);
        ui.set_tab_visits_controls(false);
        ui.frame(0.);
        let check_focus = |ui: &mut Runtime<State>, label: &str| {
            ui.frame(0.1);
            let tree = ui.accessibility_tree();
            let (_, node) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
            assert_eq!(node.label(), Some(label));
        };
        ui.update(|s, tx| s.reading_panel(Panel::Find, tx));
        ui.frame(0.1);
        for (total, expected) in [(0, "0 matches"), (50, "50 matches"), (1, "1 match")] {
            ui.update(|s, tx| assert!(s.reading_key(&rune::Key::Command('f'), tx)));
            ui.frame(0.1);
            ui.update(|s, tx| {
                let l = s.layout_mut().unwrap();
                let hits = vec![l.here(); total];
                l.finish_search(
                    Matches {
                        hits,
                        total,
                        skipped: 0,
                    },
                    Panel::Find,
                    true,
                    tx,
                );
            });
            check_focus(&mut ui, expected);
            assert!(ui.take_announcements().is_empty());
        }
        ui.update(|_, tx| tx.focus("result-0", true));
        ui.frame(0.1);
        ui.update(|s, tx| {
            assert_eq!(tx.focused(), Some("result-0"));
            s.go_mark(0, true, tx);
        });
        assert!(ui.take_announcements().is_empty());
        ui.update(|s, tx| {
            let l = s.layout_mut().unwrap();
            l.page = 2;
            l.count = 4;
            l.report_panel_jump(Panel::Find, true, tx);
            l.report_panel_jump(Panel::Find, true, tx);
        });
        let dest = ui.state.layout_mut().unwrap().page_label();
        check_focus(&mut ui, &dest);
        assert_eq!(ui.take_announcements(), [(dest, LiveRegion::Polite)]);
        ui.update(State::panel_escape);
        ui.frame(0.1);
        ui.update(|s, tx| {
            assert_eq!(tx.focused(), Some("book-page"));
            // A slow search finishing after Escape must not pull focus back.
            s.layout_mut()
                .unwrap()
                .finish_search(Matches::default(), Panel::Text, true, tx);
        });
        ui.frame(0.1);
        ui.update(|_, tx| assert_eq!(tx.focused(), Some("book-page")));
        assert!(ui.take_announcements().is_empty());
    }

    #[test]
    fn pdf_contents_go_to_their_place_and_mark_the_one_being_read() {
        let (mut reader, frames) = reader_with_layout();
        let l = reader.layout.as_mut().unwrap();
        l.fixed = true;
        l.sections = (0..400)
            .map(|i| (i.to_string(), String::new(), String::new()))
            .collect();
        l.pos = [2, 1_000_000_000, 1, 0, 100, 0, 0, 0, 0, 0];
        l.pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
        let heading = |title: &str, level, place| Heading {
            title: title.into(),
            level,
            place,
        };
        l.headings = vec![
            heading("Part one", 0, None),
            heading("Rivers", 1, Some((2, 0.1, 0.25))),
            // Out of order, as some documents have them.
            heading("Index", 0, Some((399, 0., 0.))),
            heading("Seas", 1, Some((2, 0.1, 0.75))),
        ];
        let more = (0..3000).map(|i| heading("More", 0, Some((3 + i / 10, 0., 0.5))));
        l.headings.extend(more);
        for (at, current) in [(0., None), (2.24, None), (2.3, Some(1)), (2.8, Some(3))] {
            l.at = at;
            assert_eq!(l.heading(), current, "{at}");
        }
        l.at = 399.9;
        assert_eq!(l.heading(), Some(2));
        l.at = 200.;
        let state = State {
            reader: Some(reader),
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (1200., 760.),
            Env::new(false, 1.),
        );
        let settle = |ui: &mut Runtime<State>| {
            for _ in 0..40 {
                ui.frame(0.02);
            }
        };
        settle(&mut ui);
        frames.try_iter().count();
        // A long list opens at the heading being read, without building the others.
        ui.click("reader-toc");
        settle(&mut ui);
        let current = ui.state.layout_mut().unwrap().heading().unwrap();
        assert!(current > 1000);
        let [_, y, _, h] = ui.presented(&format!("heading-{current}")).unwrap().0;
        assert!(y > 100. && y + h < 760., "{y}");
        assert!(ui.find("heading-1").is_none());
        // Pages are still there, and the choice stays.
        ui.click("show-pages");
        settle(&mut ui);
        assert!(ui.find("toc-0").is_some() && ui.find("page-number").is_some());
        ui.click("show-contents");
        settle(&mut ui);
        ui.update(|s, tx| {
            let l = s.layout_mut().unwrap();
            (l.at, l.busy, l.pending) = (2.3, false, None);
            s.reading_panel(Panel::Contents, tx);
        });
        settle(&mut ui);
        frames.try_iter().count();
        ui.click("heading-3");
        let sent = frames.try_iter().last().unwrap();
        assert_eq!(
            (&sent["op"], &sent["section"]),
            (&json!("layout"), &json!(2))
        );
        assert_eq!(sent["anchor"], 1_000_000_000);
        assert_eq!(sent["target"][1], 0.75);
        ui.take_announcements();
        ui.update(|s, tx| {
            let l = s.layout_mut().unwrap();
            l.page = 3;
            l.count = 400;
            l.report_panel_jump(Panel::Contents, true, tx);
            l.report_panel_jump(Panel::Contents, true, tx);
        });
        assert_eq!(
            ui.take_announcements(),
            [("Page 3 of 400".into(), LiveRegion::Polite)]
        );
        ui.frame(0.1);
        ui.update(|_, tx| assert_eq!(tx.focused(), Some("heading-3")));
        // It is the current one wherever the page ends, until the reader moves.
        let l = ui.state.layout_mut().unwrap();
        (l.at, l.busy) = (2.1, false);
        assert_eq!(l.heading(), Some(3));
        l.request("scroll", 10);
        assert_eq!(l.heading(), None);
        frames.try_iter().count();
        // It stays open beside the page, and Back returns.
        assert!(ui.state.reader.as_ref().unwrap().panel == Panel::Contents);
        assert_eq!(ui.state.layout_mut().unwrap().history.len(), 1);
        // The first one goes nowhere.
        ui.update(|s, tx| s.go_heading(0, tx));
        assert!(frames.try_recv().is_err());
    }

    #[test]
    fn epub_links_take_keyboard_focus_and_return_to_the_page() {
        use rune::{Key, KeyEvent, Mods};
        let (mut reader, frames) = reader_with_layout();
        let l = reader.layout.as_mut().unwrap();
        l.sections = vec![
            ("a.xhtml".into(), String::new(), "First".into()),
            ("b.xhtml".into(), String::new(), "Second".into()),
        ];
        l.pos[0] = 0;
        l.pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
        l.page_links = serde_json::from_value(json!([
            {"boxes": [[50, 90, 60, 20], [50, 110, 30, 20]], "text": "Go to B",
             "target": {"chapter": "b.xhtml", "part": "note"}},
            {"boxes": [[100, 110, 80, 20]], "text": "Example", "target": "https://example.org"}
        ]))
        .unwrap();
        let state = State {
            reader: Some(reader),
            ..Default::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (900., 700.),
            Env::new(false, 1.),
        );
        ui.set_tab_visits_controls(true);
        ui.frame(0.);
        ui.frame(0.);
        ui.update(|s, tx| {
            let l = s.layout_mut().unwrap();
            (l.busy, l.pending, l.frame) = (false, None, l.size);
            assert_eq!(l.link_at(60., 115.), Some(0));
            tx.focus("book-page", true);
        });
        ui.frame(0.);
        frames.try_iter().count();
        let previous = |ui: &mut Runtime<State>| {
            ui.key(KeyEvent {
                key: Key::Tab,
                mods: Mods {
                    shift: true,
                    ..Default::default()
                },
            });
            ui.frame(0.);
        };
        previous(&mut ui);
        ui.update(|_, tx| assert_eq!(tx.focused(), Some("link-1")));
        ui.key(KeyEvent::from(Key::Enter));
        ui.frame(0.);
        assert!(ui.find("address-question").is_some());
        assert!(ui.take_url_requests().is_empty());
        ui.update(|s, tx| assert!(s.reading_key(&Key::Escape, tx)));
        ui.frame(0.);
        previous(&mut ui);
        previous(&mut ui);
        ui.update(|_, tx| assert_eq!(tx.focused(), Some("link-0")));
        ui.key(KeyEvent::from(Key::Enter));
        ui.frame(0.);
        let jump = frames.try_recv().unwrap();
        assert_eq!(jump["op"], "link");
        assert_eq!(jump["path"], "b.xhtml");
        assert_eq!(jump["quote"], "note");
        ui.update(|s, tx| {
            assert_eq!(tx.focused(), Some("book-page"));
            s.layout_mut().unwrap().busy = false;
            assert!(s.reading_key(&Key::Backspace, tx));
        });
        assert_eq!(frames.try_recv().unwrap()["path"], "a.xhtml");
    }

    #[test]
    fn pdf_links_go_to_their_place_and_ask_before_opening_an_address() {
        use hanni_desktop::catalog::notebook::Mark;
        let (mut reader, frames) = reader_with_layout();
        let l = reader.layout.as_mut().unwrap();
        l.fixed = true;
        l.sections = (0..9)
            .map(|i| (i.to_string(), String::new(), String::new()))
            .collect();
        l.pos = [2, 1_000_000_000, 1, 0, 100, 0, 0, 0, 0, 0];
        l.pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
        l.page_links = serde_json::from_value(json!([
            {"boxes": [[300, 100, 80, 20], [100, 130, 60, 20]], "text": "Chapter 5",
                "target": [5, 0.1, 0.5]},
            {"boxes": [[300, 200, 80, 20]], "text": "", "target": "https://example.org/a"},
            {"boxes": [[300, 300, 80, 20]], "text": "Lost", "target": [99, 0.1, 0.5]},
        ]))
        .unwrap();
        let state = State {
            reader: Some(reader),
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (900., 700.),
            Env::new(false, 1.),
        );
        ui.frame(0.);
        ui.frame(0.);
        ui.update(|s, _| {
            let l = s.layout_mut().unwrap();
            (l.busy, l.pending, l.frame) = (false, None, l.size);
        });
        ui.frame(0.);
        frames.try_iter().count();
        let [left, top, ..] = ui.presented("book-page").unwrap().0;
        let drag = |ui: &mut Runtime<State>, from: [f32; 2], to: [f32; 2]| {
            ui.state.layout_mut().unwrap().busy = false;
            ui.pointer_move(left + from[0], top + from[1]);
            ui.frame(0.02);
            ui.pointer_down(left + from[0], top + from[1]);
            ui.frame(0.02);
            ui.pointer_move(left + to[0], top + to[1]);
            ui.frame(0.02);
            ui.pointer_up(left + to[0], top + to[1]);
            ui.frame(0.02);
            ui.frame(0.02);
            frames.try_iter().collect::<Vec<_>>()
        };
        // The second line of the link goes to the same place.
        for at in [[310., 110.], [110., 140.]] {
            let sent = drag(&mut ui, at, at);
            assert_eq!(sent.last().unwrap()["section"], 5);
            assert_eq!(sent.last().unwrap()["target"][1], 0.5);
            ui.update(|s, _| {
                let l = s.layout_mut().unwrap();
                l.busy = false;
                l.back();
                assert_eq!(l.section(), 2);
            });
            frames.try_iter().count();
        }
        // Dragging from a link selects text instead.
        let sent = drag(&mut ui, [310., 110.], [500., 160.]);
        assert_eq!(sent[0]["op"], "preview");
        assert_eq!(sent[0]["pick"], json!([310., 110., 500., 160.]));
        assert_eq!(ui.state.layout_mut().unwrap().section(), 2);
        ui.update(|s, _| {
            let l = s.layout_mut().unwrap();
            l.clear_selection();
            (l.busy, l.pending) = (false, None);
        });
        ui.frame(0.);
        frames.try_iter().count();
        // An address outside of the document is only opened after asking.
        let ask = |ui: &mut Runtime<State>| {
            assert!(drag(ui, [310., 210.], [310., 210.]).is_empty());
            assert!(ui.take_url_requests().is_empty());
            assert!(ui.find("address-question").is_some());
        };
        ask(&mut ui);
        ui.click("keep-reading");
        ui.frame(0.);
        assert!(ui.find("address-question").is_none());
        ask(&mut ui);
        // A press on the page, even on another link, only closes the question.
        assert!(drag(&mut ui, [310., 110.], [310., 110.]).is_empty());
        assert!(ui.find("address-question").is_none());
        ask(&mut ui);
        ui.update(|s, tx| assert!(s.reading_key(&rune::Key::Escape, tx)));
        ui.frame(0.);
        assert!(ui.find("address-question").is_none() && ui.state.reader.is_some());
        assert!(ui.take_url_requests().is_empty());
        // The keyboard follows links too.
        ui.update(|_, tx| tx.focus("link-1", true));
        ui.frame(0.);
        ui.key(rune::KeyEvent::from(rune::Key::Enter));
        ui.frame(0.);
        ui.click("open-address");
        ui.frame(0.);
        assert_eq!(ui.take_url_requests(), ["https://example.org/a"]);
        assert!(ui.find("address-question").is_none());
        // A page that is not in the document.
        assert!(drag(&mut ui, [310., 310.], [310., 310.]).is_empty());
        // A highlight over a link opens first.
        ui.update(|s, _| {
            let l = s.layout_mut().unwrap();
            let area = vec![[0.25, 0.25, 0.5, 0.125]];
            l.tools.book.marks = vec![Mark {
                section: 2,
                start: 1,
                end: 4,
                quote: "river".into(),
                note: String::new(),
                color: 1,
                area: area.clone(),
            }];
            l.tools.visible = vec![crate::tools::Shown {
                start: 1,
                end: 4,
                boxes: vec![[300., 100., 80., 20.]],
                section: 2,
                area,
            }];
        });
        ui.frame(0.);
        assert!(drag(&mut ui, [310., 110.], [310., 110.]).is_empty());
        assert_eq!(ui.state.layout_mut().unwrap().tools.editing, Some(0));
    }

    #[test]
    fn comic_clicks_take_text_and_stray_drags_do_nothing() {
        let (mut reader, frames) = reader_with_layout();
        let l = reader.layout.as_mut().unwrap();
        l.fixed = true;
        l.comic = true;
        l.sections = (0..9)
            .map(|i| (i.to_string(), String::new(), String::new()))
            .collect();
        l.pos = [2, 1_000_000_000, 1, 1, 100, 0, 0, 0, 0, 0];
        l.pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
        l.lettering.texts = vec![[500., 100., 80., 40.]];
        let state = State {
            reader: Some(reader),
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (900., 700.),
            Env::new(false, 1.),
        );
        ui.frame(0.);
        ui.frame(0.);
        assert_eq!(frames.try_recv().unwrap()["op"], "layout");
        let [left, top, ..] = ui.presented("book-page").unwrap().0;
        let mut drag = |from: [f32; 2], to: [f32; 2]| {
            ui.state.layout_mut().unwrap().busy = false;
            ui.pointer_move(left + from[0], top + from[1]);
            ui.pointer_down(left + from[0], top + from[1]);
            ui.frame(0.02);
            ui.pointer_move(left + to[0], top + to[1]);
            ui.frame(0.02);
            ui.pointer_up(left + to[0], top + to[1]);
            ui.frame(0.02);
            let sent = frames.try_iter().collect::<Vec<_>>();
            let l = ui.state.layout_mut().unwrap();
            l.busy = false;
            if let Some((op, n)) = l.pending.take() {
                l.request(op, n);
            }
            sent.into_iter()
                .chain(frames.try_iter())
                .collect::<Vec<_>>()
        };
        assert!(drag([200., 300.], [400., 400.]).is_empty());
        let words = drag([510., 110.], [560., 130.]);
        assert_eq!(words.last().unwrap()["op"], "select");
        assert_eq!(words.last().unwrap()["area"], false);
        let bubble = drag([510., 110.], [510., 110.]);
        assert_eq!(bubble[0]["op"], "select");
        assert_eq!(bubble[0]["pick"], json!([510., 110., 510., 110.]));
        let turn = drag([700., 400.], [700., 400.]);
        assert_eq!(turn[0]["op"], "start");
        assert_eq!(turn[0]["section"], 3);
    }

    #[test]
    fn ctrl_c_copies_the_selection_as_shown_on_the_page() {
        let (reader, _frames) = reader_with_layout();
        let state = State {
            reader: Some(reader),
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (900., 700.),
            Env::new(false, 1.),
        );
        ui.frame(0.);
        ui.frame(0.);
        let copy = rune::Key::Command('c');
        ui.update(|s, tx| {
            s.layout_mut().unwrap().pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
            assert!(s.reading_key(&copy, tx));
        });
        assert!(ui.take_copy_request().is_none());
        ui.update(|s, _| {
            let l = s.layout_mut().unwrap();
            let mut mark = l.here();
            (mark.start, mark.end) = (3, 12);
            mark.quote = "One.Two\n  three".into();
            l.tools.edit(mark, None);
            l.tools.popup = true;
            l.tools.copies = vec![(3, 12, "One.\n\nTwo three".into())];
        });
        ui.frame(0.);
        ui.update(|s, tx| assert!(s.reading_key(&copy, tx)));
        assert_eq!(ui.take_copy_request().as_deref(), Some("One.\n\nTwo three"));
        // The selection stays, so it can still be highlighted.
        assert!(ui.state.layout_mut().unwrap().tools.popup);
        assert!(ui.find("quick-copy").is_some());
        ui.update(|s, tx| {
            s.layout_mut().unwrap().tools.copies.clear();
            s.copy_text(tx);
        });
        assert_eq!(ui.take_copy_request().as_deref(), Some("One.Two three"));
        // An area without text has nothing to copy.
        ui.update(|s, tx| {
            let l = s.layout_mut().unwrap();
            l.tools.draft.as_mut().unwrap().quote.clear();
            s.copy_text(tx);
        });
        assert!(ui.take_copy_request().is_none());
        ui.frame(0.);
        assert!(ui.find("quick-copy").is_none());
        // Text fields keep their own copy.
        ui.update(|s, tx| {
            s.reading_panel(Panel::Find, tx);
            assert!(!s.reading_key(&copy, tx));
        });
    }

    #[test]
    fn toolbar_opens_and_closes_panels_and_settings_name_the_design_in_use() {
        let (reader, _frames) = reader_with_layout();
        let state = State {
            reader: Some(reader),
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (1200., 760.),
            Env::new(false, 1.),
        );
        ui.frame(0.);
        ui.frame(0.);
        ui.update(|s, _| {
            let l = s.layout_mut().unwrap();
            l.busy = false;
            l.pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
        });
        ui.frame(0.);
        for (id, panel) in [
            ("reader-search", Panel::Find),
            ("reader-toc", Panel::Contents),
            ("reader-tools", Panel::Notebook),
            ("reader-style", Panel::Appearance),
        ] {
            ui.click(id);
            ui.frame(0.);
            assert!(ui.state.reader.as_ref().unwrap().panel == panel, "{id}");
        }
        assert_eq!(ui.state.layout_mut().unwrap().pos[2], 0);
        ui.click("original");
        assert_eq!(ui.state.layout_mut().unwrap().pos[2], 1);
        ui.frame(0.);
        ui.click("custom");
        assert_eq!(ui.state.layout_mut().unwrap().pos[2], 0);
        ui.frame(0.);
        ui.click("reader-style");
        ui.frame(0.);
        assert!(ui.state.reader.as_ref().unwrap().panel == Panel::Text);
        // One Escape leaves the search, even from its text field.
        ui.click("reader-search");
        ui.frame(0.);
        ui.frame(0.);
        ui.key(rune::KeyEvent::from(rune::Key::Escape));
        ui.frame(0.);
        assert!(ui.state.reader.as_ref().unwrap().panel == Panel::Text);
        // Nothing in the bar can discard a note being written.
        ui.update(|s, tx| s.edit_mark(None, tx));
        ui.frame(0.);
        assert!(ui.find("reader-search").is_none());
        assert!(ui.find("save-mark").is_some());
    }

    #[test]
    fn the_progress_bar_goes_where_its_label_says() {
        let (mut reader, frames) = reader_with_layout();
        let l = reader.layout.as_mut().unwrap();
        l.size = [800, 600];
        // The second document has two contents entries.
        l.sections = [("a", "One"), ("b", "Two"), ("b", "Three"), ("c", "Four")]
            .map(|(path, title)| (path.into(), String::new(), title.into()))
            .to_vec();
        l.pos[0] = 2;
        (l.page, l.count) = (5, 10);
        assert_eq!(l.progress(), 0.5);
        assert_eq!(l.seek_label(0.2), "One · 20%");
        assert_eq!(l.seek_label(0.6), "60%");
        l.seek_to(0.5);
        let msg = frames.try_iter().last().unwrap();
        assert_eq!(
            (&msg["op"], &msg["path"], &msg["delta"]),
            (&json!("jump"), &json!("b"), &json!(5000))
        );
        // Both ends stay inside the book, and Back returns.
        for (at, path) in [(0., "a"), (1., "c")] {
            l.busy = false;
            l.seek_to(at);
            assert_eq!(frames.try_iter().last().unwrap()["path"], path);
        }
        assert_eq!(l.history[0][0], 2);
        l.busy = false;
        l.fixed = true;
        l.seek_to(0.75);
        assert_eq!(l.section(), 2);
        assert_eq!(l.seek_label(0.75), "Page 3 of 4");
    }

    #[test]
    fn arrows_appear_at_the_edges_and_follow_the_reading_direction() {
        let (mut reader, frames) = reader_with_layout();
        let l = reader.layout.as_mut().unwrap();
        (l.fixed, l.comic) = (true, true);
        l.sections = (0..5)
            .map(|i| (i.to_string(), String::new(), String::new()))
            .collect();
        l.pos = [2, 1_000_000_000, 1, 1, 100, 0, 1, 0, 0, 0];
        l.pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
        let state = State {
            reader: Some(reader),
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (1200., 760.),
            Env::new(false, 1.),
        );
        ui.frame(0.);
        ui.frame(0.);
        frames.try_iter().count();
        assert!(ui.find("edge-left").is_none());
        ui.update(|s, _| {
            let l = s.layout_mut().unwrap();
            l.busy = false;
            l.pending = None;
            l.edge = Some(false);
        });
        ui.frame(0.);
        ui.frame(0.3);
        // Manga advances to the left.
        ui.click("edge-left");
        assert_eq!(frames.try_iter().last().unwrap()["section"], 3);
        ui.update(|s, _| s.layout_mut().unwrap().pos[0] = 4);
        ui.frame(0.);
        ui.frame(0.5);
        ui.frame(0.5);
        assert!(
            ui.find("edge-left").is_none(),
            "Nothing after the last page"
        );
        ui.update(|s, _| {
            let l = s.layout_mut().unwrap();
            l.pos[3] = 0;
            l.pos[0] = 2;
        });
        ui.frame(0.);
        assert!(ui.find("edge-left").is_none(), "A strip has no sides");
    }

    #[test]
    fn a_panel_carries_the_page_to_its_new_layout_and_then_shows_it() {
        use crate::motion::{Drawn, Motion};
        let (reader, frames) = reader_with_layout();
        let state = State {
            reader: Some(reader),
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (1200., 760.),
            Env::new(false, 1.),
        );
        ui.poll = Some(State::poll);
        ui.frame(0.);
        ui.frame(0.);
        assert_eq!(frames.try_iter().last().unwrap()["glide"], false);
        ui.update(|s, _| {
            let l = s.layout_mut().unwrap();
            l.busy = false;
            l.pending = None;
            l.pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
            l.frame = l.size;
        });
        ui.frame(0.);
        let leaf = |ui: &Runtime<State>| {
            let l = ui.state.reader.as_ref().unwrap().layout.as_ref().unwrap();
            let key = format!("leaf-{}-{}", l.section(), l.page);
            ui.presented(&key).unwrap().0
        };
        let before = leaf(&ui);
        ui.click("reader-toc");
        ui.frame(0.);
        // The page waits for its new drawing without changing size, not even for a frame.
        assert_eq!(leaf(&ui), before);
        ui.frame(0.02);
        ui.frame(0.02);
        assert_eq!(frames.try_iter().last().unwrap()["glide"], true);
        let page = |width: u32, x: f32| {
            Drawn::new(
                [width, 300],
                Pixels::new(),
                vec![255; (width * 300 * 4) as usize],
                &json!({"words":[[0,x,20,60,20]]}),
            )
        };
        let go = |s: &mut State, tx: &mut Tx| {
            let l = s.layout_mut().unwrap();
            l.motion = Motion::new(&page(1200, 300.), &page(800, 100.), false, 0xffffff);
            tx.instant();
        };
        let x = |ui: &Runtime<State>| {
            let l = ui.state.reader.as_ref().unwrap().layout.as_ref().unwrap();
            let piece = l.motion.as_ref().unwrap().piece(0);
            ui.presented(&piece).unwrap().0[0]
        };
        // The second one arrives halfway through the first and must still play.
        ui.update(go);
        ui.frame(0.);
        ui.frame(0.05);
        ui.update(go);
        ui.frame(0.);
        let start = x(&ui);
        ui.frame(0.05);
        ui.frame(0.05);
        let middle = x(&ui);
        assert!(middle < start && middle > start - 200., "{start} {middle}");
        for _ in 0..15 {
            ui.frame(0.02);
        }
        assert!((x(&ui) - (start - 200.)).abs() < 1.);
        for _ in 0..40 {
            ui.frame(0.02);
        }
        assert!(ui.state.layout_mut().unwrap().motion.is_none());
    }

    #[test]
    fn reading_time_excludes_panels_and_resumes_on_the_page() {
        use std::time::{Duration, Instant};
        for side in [true, false] {
            let (reader, _frames) = reader_with_layout();
            let (jobs, saved) = mpsc::channel();
            let mut ui = Runtime::new(
                State {
                    reader: Some(reader),
                    jobs: Some(jobs),
                    ..Default::default()
                },
                crate::view::library,
                (if side { 1200. } else { 480. }, 760.),
                Env::new(false, 1.),
            );
            ui.update(|s, tx| {
                s.reader.as_ref().unwrap().side.set(side);
                // Age the clock instead of sleeping or comparing rounded minutes.
                let age = |s: &mut State, seconds| {
                    s.layout_mut().unwrap().tools.last =
                        Instant::now() - Duration::from_secs(seconds);
                };
                age(s, 7);
                s.reading_panel(Panel::Notebook, tx);
                assert_eq!(s.layout_mut().unwrap().tools.book.seconds, 7);
                age(s, 75);
                s.reading_panel(Panel::Dictionary, tx);
                age(s, 30);
                s.reading_back(tx);
                assert_eq!(s.layout_mut().unwrap().tools.book.seconds, 7, "side={side}");
                age(s, 5);
                s.reading_panel(Panel::Contents, tx);
                age(s, 45);
                s.jump(0, tx);
                if side {
                    s.reading_back(tx);
                }
                s.reading_panel(Panel::Find, tx);
                assert_eq!(s.layout_mut().unwrap().tools.book.seconds, 12);
                age(s, 60);
                if side {
                    s.switch_format("other", tx);
                } else {
                    s.reading_back(tx); // close Find
                    s.reading_back(tx); // return to the library
                }
            });
            let Job::Read(Request::Notebook(_, book)) = saved.try_recv().unwrap() else {
                panic!()
            };
            assert_eq!(book.seconds, 12, "saved time, side={side}");
        }
    }

    #[test]
    fn wide_windows_keep_the_page_usable_beside_a_panel() {
        let (reader, frames) = reader_with_layout();
        let state = State {
            reader: Some(reader),
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (1200., 760.),
            Env::new(false, 1.),
        );
        ui.frame(0.);
        ui.frame(0.);
        let ready = |ui: &mut Runtime<State>| {
            ui.update(|s, _| {
                let l = s.layout_mut().unwrap();
                l.busy = false;
                l.pending = None;
                l.pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
            });
            ui.frame(0.);
            ui.frame(0.);
        };
        let panel = |ui: &Runtime<State>| ui.state.reader.as_ref().unwrap().panel;
        ready(&mut ui);
        let full = ui.presented("book-page").unwrap().0[2];
        ui.click("reader-toc");
        ui.frame(0.);
        ui.frame(0.02);
        // The panel slides in from the edge. The page takes its final width at once.
        let start = ui.presented("reader-side").unwrap().0[0];
        assert_eq!(
            ui.presented("book-page").unwrap().0[2],
            1200. - ui.presented("reader-side").unwrap().0[2]
        );
        for _ in 0..60 {
            ui.frame(0.02);
        }
        let page = ui.presented("book-page").unwrap().0;
        let side = ui.presented("reader-side").unwrap().0;
        assert!(start > side[0] + 100.);
        assert!(page[2] < full && page[2] > 500.);
        assert!(side[0] >= page[0] + page[2]);
        assert_eq!(
            frames.try_iter().last().unwrap()["w"],
            page[2].round() as u32
        );
        ready(&mut ui);
        // Going to a section keeps the contents open.
        ui.click("toc-0");
        ui.frame(0.);
        assert!(panel(&ui) == Panel::Contents);
        ready(&mut ui);
        frames.try_iter().count();
        // Keys act on the page once it has the focus.
        ui.update(|s, tx| {
            tx.focus("book-page", true);
            s.layout_mut().unwrap().bottom = false;
        });
        ui.frame(0.);
        ui.update(|s, tx| assert!(s.reading_key(&rune::Key::PageDown, tx)));
        assert_eq!(frames.try_iter().last().unwrap()["op"], "turn");
        ready(&mut ui);
        // Highlighting from the page does not close the panel.
        ui.update(|s, tx| {
            let l = s.layout_mut().unwrap();
            let mut mark = l.here();
            mark.color = 1;
            l.tools.edit(mark, None);
            l.tools.popup = true;
            s.save_mark(tx);
        });
        ui.frame(0.);
        assert!(panel(&ui) == Panel::Contents);
        assert_eq!(ui.state.layout_mut().unwrap().tools.book.marks.len(), 1);
        ready(&mut ui);
        // Nothing on the page can replace a note being typed.
        ui.update(|s, tx| s.edit_mark(None, tx));
        ui.frame(0.);
        ui.frame(0.);
        ready(&mut ui);
        frames.try_iter().count();
        let [x, y, w, h] = ui.presented("book-page").unwrap().0;
        ui.pointer_move(x + w * 0.8, y + h / 2.);
        ui.pointer_down(x + w * 0.8, y + h / 2.);
        ui.pointer_up(x + w * 0.8, y + h / 2.);
        ui.frame(0.);
        assert!(frames.try_recv().is_err());
        assert!(ui.state.layout_mut().unwrap().tools.draft.is_some());
        ui.click("close-panel");
        ui.frame(0.);
        assert!(panel(&ui) == Panel::Text);
        // A narrow window gives the panel the whole space.
        ui.set_viewport((700., 760.), 1.);
        ui.frame(0.);
        ready(&mut ui);
        ui.click("reader-toc");
        ui.frame(0.);
        ui.frame(0.);
        assert!(ui.find("book-page").is_none() && ui.find("reader-side").is_none());
        ui.click("toc-0");
        ui.frame(0.);
        assert!(panel(&ui) == Panel::Text);
    }

    #[test]
    fn opening_stays_until_the_first_frame_and_uses_the_final_viewport() {
        let (reader, frames) = reader_with_layout();
        let state = State {
            reading_busy: true,
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (480., 640.),
            Env::new(false, 1.),
        );
        ui.frame(0.);
        let opening = ui.presented("reader-opening").unwrap().0;
        ui.update(|s, _| {
            s.reading_busy = false;
            s.reader = Some(reader);
        });
        ui.frame(0.);
        ui.frame(0.);
        assert_eq!(ui.presented("reader-opening").unwrap().0, opening);
        assert!(
            ui.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("book-page") && e.inert)
        );
        let request = frames.try_recv().unwrap();
        ui.update(|s, tx| {
            assert!(s.reading_key(&rune::Key::Right, tx));
            let l = s.layout_mut().unwrap();
            assert!(l.pending.is_none());
            l.busy = false;
            l.pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
        });
        ui.frame(0.);
        ui.frame(0.);
        assert!(ui.find("reader-opening").is_none());
        let [_, _, w, h] = ui.presented("book-page").unwrap().0;
        assert_eq!(request["w"], w as u32);
        assert_eq!(request["h"], h as u32);
        assert!(frames.try_recv().is_err());
    }

    #[test]
    fn auto_follows_the_window_without_overwriting_the_book_theme() {
        let (reader, frames) = reader_with_layout();
        let state = State {
            reader: Some(reader),
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (840., 620.),
            Env::new(true, 1.),
        );
        ui.frame(0.);
        ui.frame(0.);
        let night = frames.try_recv().unwrap();
        assert_eq!(night["style"][0], 0);
        assert_eq!(night["style"][5], 2);
        assert_eq!(night["w"], 840);
        assert_eq!(ui.state.layout_mut().unwrap().pos[7], i32::from(AUTO_THEME));

        ui.state.layout_mut().unwrap().busy = false;
        ui.set_system_dark(false);
        ui.frame(0.);
        ui.frame(0.);
        assert_eq!(frames.try_recv().unwrap()["style"][5], 0);
        ui.state.layout_mut().unwrap().busy = false;
        ui.update(|s, _| {
            s.layout_mut().unwrap().pixels = Some(Pixels::from_rgba(1, 1, vec![255; 4]));
        });
        ui.frame(0.);
        ui.click("reader-style");
        ui.frame(0.);
        ui.click("warm");
        ui.frame(0.);
        assert_eq!(frames.try_recv().unwrap()["style"][5], 1);
        ui.state.layout_mut().unwrap().busy = false;
        ui.click("reader-back");
        ui.frame(0.);
        ui.set_system_dark(true);
        ui.frame(0.);
        ui.frame(0.);
        assert_eq!(ui.state.layout_mut().unwrap().pos[7], 1);
        assert!(frames.try_recv().is_err());
    }
}
