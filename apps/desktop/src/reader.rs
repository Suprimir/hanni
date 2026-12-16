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
    #[cfg(target_os = "linux")]
    Publisher(String, Option<String>, String, std::sync::mpsc::Sender<Job>),
    #[cfg(target_os = "linux")]
    SavePublisher(String, [i32; 4]),
    Open(String, Option<String>, String),
    Save(String, Position),
    Image(Images, String, String, usize),
}
pub fn execute(db: &Catalog, request: Request, ui: &AppHandle<State>) {
    match request {
        #[cfg(target_os = "linux")]
        Request::Publisher(id, asset, title, jobs) => crate::publisher::launch(
            db.publisher(&id, asset.as_deref())
                .map_err(|e| e.to_string()),
            title,
            jobs,
            ui.clone(),
        ),
        #[cfg(target_os = "linux")]
        Request::SavePublisher(key, pos) => {
            if db.save_publisher(&key, pos).is_err() {
                ui.update(|s, tx| {
                    s.status = "Unable to save publisher position.".into();
                    tx.announce(s.status.clone(), LiveRegion::Assertive);
                });
            }
        }
        Request::Open(id, asset, title) => {
            let result = db.open_reader(&id, asset.as_deref());
            ui.update(move |s, tx| {
                s.reading_busy = false;
                match result {
                    Ok(book) => {
                        s.status.clear();
                        let offset = Arc::new(AtomicU32::new(book.position.offset));
                        s.reader = Some(Reader {
                            book,
                            title,
                            panel: Panel::Text,
                            offset,
                            image: None,
                            error: None,
                        });
                        s.display_passage(tx);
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
}
pub struct Reader {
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
    #[cfg(target_os = "linux")]
    pub fn start_publisher(&mut self, tx: &mut Tx) {
        if self.publisher_open {
            return;
        }
        let (Some(b), Some(jobs)) = (self.current(), self.jobs.clone()) else {
            return;
        };
        let asset = match b.format.as_str() {
            "epub" => None,
            "txt" if b.generated.is_some() => b.generated.clone(),
            _ => return,
        };
        let req = Request::Publisher(b.id.clone(), asset, b.title.clone(), jobs.clone());
        if jobs.send(Job::Read(req)).is_ok() {
            self.publisher_open = true;
            self.status = "Publisher layout open".into();
            tx.announce(self.status.clone(), LiveRegion::Polite);
            tx.instant();
        }
    }
    pub fn start_reading(&mut self, tx: &mut Tx) {
        if self.reading_busy {
            return;
        }
        let Some(book) = self.current() else { return };
        let asset = match book.format.as_str() {
            "epub" => None,
            "txt" if book.generated.is_some() => book.generated.clone(),
            _ => return,
        };
        let req = Request::Open(book.id.clone(), asset, book.title.clone());
        self.reading_busy = true;
        self.send(Job::Read(req));
        tx.announce("Opening EPUB", LiveRegion::Polite);
        tx.instant();
    }
    fn save_reading(&self) {
        if let (Some(reader), Some(jobs)) = (&self.reader, &self.jobs) {
            let _ = jobs.send(Job::Read(Request::Save(
                reader.book.key.clone(),
                reader.position(),
            )));
        }
    }
    fn display_passage(&mut self, tx: &mut Tx) {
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
        if index >= r.book.passages.len() {
            return;
        }
        r.book.position.passage = index;
        r.offset = Arc::new(AtomicU32::new(0));
        self.save_reading();
        self.display_passage(tx);
    }
    pub fn turn(&mut self, delta: isize, tx: &mut Tx) {
        if let Some(r) = &self.reader
            && let Some(i) = r.book.position.passage.checked_add_signed(delta)
        {
            self.jump(i, tx)
        }
    }
    pub fn reading_panel(&mut self, panel: Panel, tx: &mut Tx) {
        let Some(r) = &mut self.reader else { return };
        r.panel = panel;
        match panel {
            Panel::Text => {
                tx.focus(r.viewport(), true);
                tx.scroll_to_instant(r.viewport(), 0., r.position().offset as f32);
            }
            Panel::Contents => {
                let target = format!("toc-{}", r.section());
                tx.focus(target.clone(), true);
                tx.scroll_center_in_instant("reading-contents", target);
            }
            Panel::Appearance => tx.focus("font-larger", true),
        }
        tx.instant();
    }
    pub fn reading_back(&mut self, tx: &mut Tx) {
        if self.reader.as_ref().is_some_and(|r| r.panel != Panel::Text) {
            self.reading_panel(Panel::Text, tx);
        } else {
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
