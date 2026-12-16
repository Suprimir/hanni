//! Reading controls and worker messages. No file access on the UI thread.
use crate::{Job, State, thumbnail};
use hanni_desktop::catalog::{
    Catalog,
    reading::{Block, Images, Position, Publication},
};
use rune::{AppHandle, Key, LiveRegion, Pixels, Tx};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

pub enum Request {
    Thumbs(uuid::Uuid, hanni_desktop::catalog::fixed::Document, usize),
    Notebook(String, hanni_desktop::catalog::notebook::Notebook),
    Find(
        uuid::Uuid,
        Images,
        Vec<hanni_desktop::catalog::publisher::Destination>,
        String,
    ),
    Define(uuid::Uuid, String),
    SaveLayout(String, hanni_desktop::catalog::publisher::Location),
    Open(String, Option<String>, String),
    Save(String, Position),
    Image(Images, String, String, usize),
}
pub fn execute(db: &Catalog, request: Request, ui: &AppHandle<State>) {
    match request {
        Request::Thumbs(id, doc, start) => {
            let thumbs = doc
                .thumbs(start)
                .unwrap_or_default()
                .into_iter()
                .map(|im| Pixels::from_rgba(im.width(), im.height(), im.into_raw()))
                .collect();
            ui.update(move |s, tx| {
                if let Some(l) = s.layout_mut()
                    && l.id == id
                    && l.thumb_start == start
                {
                    l.thumbs = thumbs;
                    tx.instant()
                }
            });
        }
        Request::Notebook(key, book) => {
            if db.save_notebook(&key, &book).is_err() {
                ui.update(move |s, tx| {
                    let message = "Unable to save notebook. Check library storage.";
                    if let Some(r) = &mut s.reader
                        && r.layout.as_ref().is_some_and(|l| l.key == key)
                    {
                        r.error = Some(message)
                    }
                    s.status = message.into();
                    tx.announce(message, LiveRegion::Assertive);
                });
            }
        }
        Request::Find(id, images, sections, query) => {
            let ui = ui.clone();
            std::thread::spawn(move || {
                let found = hanni_desktop::catalog::notebook::find(&images, &sections, &query);
                ui.update(move |s, tx| {
                    if let Some(l) = s.layout_mut()
                        && l.id == id
                        && l.tools.query.text.trim() == query
                    {
                        let mut message = if found.total == 1 {
                            "1 match".to_string()
                        } else {
                            format!("{} matches", found.total)
                        };
                        if found.total > 200 {
                            message.push_str(" · Showing the first 200")
                        }
                        if found.skipped > 0 {
                            message.push_str(&format!(" · {} documents skipped", found.skipped))
                        }
                        l.tools.hits = found;
                        l.tools.message = message.clone();
                        tx.announce(message, LiveRegion::Polite);
                        tx.instant();
                    }
                });
            });
        }
        Request::Define(id, word) => {
            let ui = ui.clone();
            std::thread::spawn(move || {
                let result = crate::dictionary::define(&word);
                ui.update(move |s, tx| {
                    if let Some(l) = s.layout_mut()
                        && l.id == id
                        && l.tools.term.text.trim() == word
                    {
                        tx.announce(
                            result.lines().next().unwrap_or_default().to_string(),
                            LiveRegion::Polite,
                        );
                        l.tools.definition = result;
                        tx.instant();
                    }
                });
            });
        }

        Request::SaveLayout(key, pos) => {
            if db.save_layout(&key, pos).is_err() {
                ui.update(|s, tx| {
                    s.status = "Unable to save reading position.".into();
                    tx.announce(s.status.clone(), LiveRegion::Assertive);
                });
            }
        }
        Request::Open(id, asset, title) => {
            let mut result = db.open_reader(&id, asset.as_deref());
            let layout = result
                .as_ref()
                .ok()
                .and_then(|b| db.layout(b).ok())
                .and_then(|book| crate::publisher::Layout::start(book, ui.clone()));
            if layout.is_none()
                && result
                    .as_ref()
                    .is_ok_and(|b| matches!(b.images, Images::Fixed(_)))
            {
                result = Err(
                    if result
                        .as_ref()
                        .is_ok_and(|b| matches!(&b.images,Images::Fixed(doc) if doc.comic))
                    {
                        hanni_desktop::catalog::Error::ComicEngine
                    } else {
                        hanni_desktop::catalog::Error::PdfEngine
                    },
                );
            }
            ui.update(move |s, tx| {
                s.reading_busy = false;
                match result {
                    Ok(book) => {
                        s.status.clear();
                        let offset = Arc::new(AtomicU32::new(book.position.offset));
                        s.reader = Some(Reader {
                            book,
                            layout,
                            title,
                            panel: Panel::Text,
                            offset,
                            image: None,
                            error: None,
                        });
                        if s.layout_mut().is_none() {
                            s.display_passage(tx);
                        }
                    }
                    Err(e) => {
                        s.status = e.to_string();
                        tx.announce(s.status.clone(), LiveRegion::Assertive);
                        tx.focus("read", true);
                    }
                }
                tx.instant();
            })
        }
        Request::Save(key, position) => {
            if db.save_position(&key, position).is_err() {
                ui.update(move |s, tx| {
                    let message = "Unable to save reading progress. Check library storage.";
                    if let Some(r) = &mut s.reader
                        && r.book.key == key
                    {
                        r.error = Some(message)
                    }
                    s.status = message.into();
                    tx.announce(message, LiveRegion::Assertive);
                });
            }
        }
        Request::Image(images, path, key, index) => {
            let image = images
                .load(&path)
                .and_then(|data| thumbnail::resized(&data, 1400, 1800))
                .map(|im| Pixels::from_rgba(im.width(), im.height(), im.into_raw()));
            ui.update(move |s, tx| {
                if let Some(r) = &mut s.reader
                    && r.book.key == key
                    && r.book.position.passage == index
                {
                    r.image = Some(image);
                    tx.instant();
                }
            })
        }
    }
}
#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Panel {
    Text,
    Contents,
    Appearance,
    Notebook,
    Find,
    Dictionary,
    Note,
}
pub struct Reader {
    pub layout: Option<crate::publisher::Layout>,
    pub title: String,
    pub book: Publication,
    pub panel: Panel,
    pub image: Option<Option<Pixels>>,
    pub offset: Arc<AtomicU32>,
    pub error: Option<&'static str>,
}
impl Reader {
    pub fn section(&self) -> usize {
        self.book
            .sections
            .partition_point(|s| s.start <= self.book.position.passage)
            .saturating_sub(1)
    }
    pub fn viewport(&self) -> String {
        format!("reading-text-{}", self.book.position.passage)
    }
    pub fn location(&self) -> String {
        format!(
            "{} · Passage {} of {}",
            self.book.sections[self.section()].title,
            self.book.position.passage + 1,
            self.book.passages.len()
        )
    }
    pub fn position(&self) -> Position {
        Position {
            offset: self.offset.load(Ordering::Relaxed),
            ..self.book.position
        }
    }
}
impl State {
    pub fn start_reading(&mut self, tx: &mut Tx) {
        if self.reading_busy {
            return;
        }
        let Some(book) = self.current() else { return };
        let asset = match book.format.as_str() {
            "epub" | "cbz" | "cbr" | "pdf" | "mobi" | "azw3" | "fb2" | "fb2.zip" | "kepub"
            | "html" | "htm" | "rtf" | "docx" => None,
            "txt" if book.generated.is_some() => book.generated.clone(),
            _ => return,
        };
        let req = Request::Open(book.id.clone(), asset, book.title.clone());
        self.reading_busy = true;
        self.send(Job::Read(req));
        tx.announce("Opening book", LiveRegion::Polite);
        tx.instant();
    }
    fn save_reading(&self) {
        if self.reader.as_ref().is_some_and(|r| r.layout.is_some()) {
            return;
        }
        if let (Some(reader), Some(jobs)) = (&self.reader, &self.jobs) {
            let _ = jobs.send(Job::Read(Request::Save(
                reader.book.key.clone(),
                reader.position(),
            )));
        }
    }
    pub fn display_passage(&mut self, tx: &mut Tx) {
        let Some(r) = &mut self.reader else { return };
        r.panel = Panel::Text;
        let pos = r.position();
        r.image = None;
        if let Some(Block::Image { path, .. }) = r.book.passages[pos.passage].blocks.first()
            && let Some(jobs) = &self.jobs
        {
            let _ = jobs.send(Job::Read(Request::Image(
                r.book.images.clone(),
                path.clone(),
                r.book.key.clone(),
                pos.passage,
            )));
        }
        tx.focus(r.viewport(), true);
        tx.scroll_to_instant(r.viewport(), 0., pos.offset as f32);
        tx.announce(r.location(), LiveRegion::Polite);
        tx.instant();
    }
    pub fn jump(&mut self, index: usize, tx: &mut Tx) {
        let Some(r) = &mut self.reader else { return };
        if let Some(l) = &mut r.layout {
            l.visit(index, false);
            r.panel = Panel::Text;
            tx.instant();
            return;
        }
        if index >= r.book.passages.len() {
            return;
        }
        r.book.position.passage = index;
        r.offset = Arc::new(AtomicU32::new(0));
        self.save_reading();
        self.display_passage(tx);
    }
    pub fn turn(&mut self, delta: isize, tx: &mut Tx) {
        if let Some(l) = self.layout_mut() {
            l.advance(delta as i32, false);
            return;
        }
        if let Some(r) = &self.reader
            && let Some(i) = r.book.position.passage.checked_add_signed(delta)
        {
            self.jump(i, tx)
        }
    }
    pub fn fixed_jump(&mut self, tx: &mut Tx) {
        let Some(l) = self.layout_mut() else { return };
        if let Ok(page) = l.page_number.text.trim().parse::<usize>()
            && (1..=l.sections.len()).contains(&page)
        {
            l.page_number = Default::default();
            self.jump(page - 1, tx);
        } else {
            tx.announce(
                format!("Enter a page from 1 to {}", l.sections.len()),
                LiveRegion::Assertive,
            );
            tx.focus("page-number", true);
        }
    }
    pub fn fixed_pages(&mut self, start: usize, tx: &mut Tx) {
        let Some(r) = self.reader.as_mut() else {
            return;
        };
        let Some(l) = r.layout.as_mut() else { return };
        let Images::Fixed(doc) = &r.book.images else {
            return;
        };
        if start >= doc.pages {
            return;
        }
        l.thumb_start = start;
        l.thumbs.clear();
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Job::Read(Request::Thumbs(l.id, doc.clone(), start)));
        }
        tx.focus(format!("toc-{start}"), true);
        tx.instant();
    }
    pub fn reading_panel(&mut self, panel: Panel, tx: &mut Tx) {
        let Some(r) = &mut self.reader else { return };
        if let Some(l) = &mut r.layout {
            l.dismiss();
            l.clear_selection();
            if r.panel == Panel::Text {
                l.tools.record()
            }
            if panel == Panel::Text {
                l.tools.last = std::time::Instant::now()
            }
        }
        r.panel = panel;
        match panel {
            Panel::Notebook => tx.focus(
                if r.layout.as_ref().is_some_and(|l| l.comic) {
                    "tools-bookmark"
                } else {
                    "tools-find"
                },
                true,
            ),
            Panel::Find => tx.focus("reader-find", true),
            Panel::Dictionary => tx.focus("dictionary-word", true),
            Panel::Note => tx.focus("mark-note", true),
            Panel::Text => {
                if r.layout.is_some() {
                    tx.focus("book-page", true);
                    tx.instant();
                    return;
                }
                tx.focus(r.viewport(), true);
                tx.scroll_to_instant(r.viewport(), 0., r.position().offset as f32);
            }
            Panel::Contents => {
                if let Some(l) = &r.layout
                    && l.fixed
                {
                    let first = l.section() / 6 * 6;
                    self.fixed_pages(first, tx);
                    return;
                }
                let target = format!(
                    "toc-{}",
                    r.layout
                        .as_ref()
                        .map_or_else(|| r.section(), |l| l.section())
                );
                tx.focus(target.clone(), true);
                tx.scroll_center_in_instant("reading-contents", target);
            }
            Panel::Appearance => tx.focus(
                if r.layout.as_ref().is_some_and(|l| l.fixed) {
                    "fit-page"
                } else if r.layout.is_some() {
                    "original"
                } else {
                    "font-larger"
                },
                true,
            ),
        }
        tx.instant();
    }
    pub fn reading_back(&mut self, tx: &mut Tx) {
        if self.reader.as_ref().is_some_and(|r| r.panel != Panel::Text) {
            let panel = self.reader.as_ref().unwrap().panel;
            let target = if panel == Panel::Dictionary
                && self.layout_mut().is_some_and(|l| l.tools.draft.is_some())
            {
                Panel::Note
            } else {
                Panel::Text
            };
            if panel == Panel::Note
                && let Some(l) = self.layout_mut()
            {
                l.tools.draft = None;
            }
            self.reading_panel(target, tx);
        } else {
            if self.layout_mut().is_some_and(|l| l.full) {
                self.full_reading(tx);
                return;
            }
            if let Some(l) = self.layout_mut() {
                l.tools.record();
                self.sync_notes();
            }
            self.save_reading();
            self.reader = None;
            tx.focus("read", true);
            tx.instant();
        }
    }
    pub fn appearance(&mut self, change: impl FnOnce(&mut Position), tx: &mut Tx) {
        if let Some(r) = &mut self.reader {
            change(&mut r.book.position);
            let p = r.book.position;
            tx.announce(
                format!(
                    "Text size {}, {}, {} theme",
                    p.size,
                    if p.sans { "sans serif" } else { "serif" },
                    ["paper", "sepia", "night"][p.theme as usize]
                ),
                LiveRegion::Polite,
            );
            self.save_reading();
            tx.instant();
        }
    }
    pub fn reading_key(&mut self, key: &Key, tx: &mut Tx) -> bool {
        let Some(r) = &self.reader else { return false };
        let panel = r.panel;
        if let Some(l) = self.layout_mut() {
            match key {
                Key::Escape if l.tools.popup => {
                    l.dismiss();
                    tx.focus("book-page", true);
                    tx.instant();
                }
                Key::Delete if l.tools.popup => self.delete_active(tx),
                Key::Function(10) if panel == Panel::Text && tx.mods().shift => l.cycle_visible(tx),
                Key::ContextMenu if panel == Panel::Text => l.cycle_visible(tx),
                Key::Command('z')
                    if matches!(panel, Panel::Text | Panel::Notebook) && l.tools.undo.is_some() =>
                {
                    self.remove_mark(None, tx)
                }
                Key::Escape if l.tools.dragging => {
                    l.clear_selection();
                    tx.cancel_pointer();
                }
                Key::Escape => self.reading_back(tx),
                _ if matches!(panel, Panel::Note | Panel::Dictionary | Panel::Find) => {
                    return false;
                }
                Key::Command('b') => self.bookmark(tx),
                Key::Command('l') => self.reading_panel(Panel::Notebook, tx),
                Key::Command('f' | 'k') if l.comic => return false,
                Key::Command('f') => self.reading_panel(Panel::Find, tx),
                Key::Command('n') => self.edit_mark(None, tx),
                Key::Command('k') => self.reading_panel(Panel::Dictionary, tx),
                Key::Command('j') => self.reading_panel(Panel::Appearance, tx),
                Key::Command('t') => self.reading_panel(Panel::Contents, tx),
                Key::Command('+' | '=') if l.fixed => l.set(4, l.width_percent + 25),
                Key::Command('-') if l.fixed => l.set(4, l.width_percent - 25),
                Key::Command('0') if l.fixed => l.set(3, 1),
                Key::Command('+' | '=') => l.set(4, (l.pos[4] + 2).min(36)),
                Key::Command('-') => l.set(4, (l.pos[4] - 2).max(14)),
                Key::Command('d') if l.comic => {
                    l.comic_pages(!l.spread());
                }
                Key::Command('d') => l.set(2, 1 - l.pos[2]),
                Key::Command('p') => l.set(3, 1 - l.pos[3]),
                _ if panel != Panel::Text => return false,
                Key::Function(11) => self.full_reading(tx),
                Key::Left if l.fixed && l.pos[4] > 100 => l.request("pan", -140),
                Key::Right if l.fixed && l.pos[4] > 100 => l.request("pan", 140),
                Key::Left if l.rtl() => l.advance(1, false),
                Key::Right if l.rtl() => l.advance(-1, false),
                Key::Right | Key::PageDown => l.advance(1, false),
                Key::Left | Key::PageUp => l.advance(-1, false),
                Key::Down => l.advance(68, true),
                Key::Up => l.advance(-68, true),
                Key::Backspace => l.back(),
                Key::Command(']') => l.visit(l.last_displayed() + 1, false),
                Key::Command('[') => l.visit(l.section().saturating_sub(1), false),
                Key::Home => l.visit(0, false),
                Key::End => l.visit(l.sections.len() - 1, true),
                _ => return false,
            }
            tx.instant();
            return true;
        }
        let r = self.reader.as_ref().unwrap();
        match key {
            Key::Escape => self.reading_back(tx),
            Key::Command('j') => self.reading_panel(Panel::Appearance, tx),
            Key::Command('t') => self.reading_panel(Panel::Contents, tx),
            Key::Command('+' | '=') => self.appearance(|p| p.size = (p.size + 2).min(36), tx),
            Key::Command('-') => self.appearance(|p| p.size = (p.size - 2).max(14), tx),
            _ if r.panel != Panel::Text => return false,
            Key::Command(']') => {
                if let Some(section) = r.book.sections.get(r.section() + 1) {
                    self.jump(section.start, tx)
                }
            }
            Key::Command('[') => {
                let start = r.book.sections[r.section().saturating_sub(1)].start;
                self.jump(start, tx);
            }
            Key::Right => self.turn(1, tx),
            Key::Left => self.turn(-1, tx),
            Key::Home => self.jump(0, tx),
            Key::End => self.jump(r.book.passages.len() - 1, tx),
            _ => return false,
        }
        true
    }
}
