//! Reading controls and worker messages. No file access on the UI thread.
use crate::{Job, State, thumbnail};
use hanni_desktop::catalog::{
    Catalog, Error,
    reading::{Block, Images, Position, Publication},
};
use rune::{AppHandle, Key, LiveRegion, Pixels, Tx};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

pub enum Request {
    Thumbs(uuid::Uuid, hanni_desktop::catalog::fixed::Document, usize),
    Notebook(String, hanni_desktop::catalog::notebook::Notebook),
    Recognize {
        id: uuid::Uuid,
        doc: hanni_desktop::catalog::fixed::Document,
        pages: Vec<usize>,
        cancel: Arc<AtomicBool>,
    },
    RecognizeBook {
        id: uuid::Uuid,
        doc: hanni_desktop::catalog::fixed::Document,
        start: usize,
        cancel: Arc<AtomicBool>,
    },
    Correct {
        id: uuid::Uuid,
        doc: hanni_desktop::catalog::fixed::Document,
        page: usize,
        area: Vec<[f32; 4]>,
        text: String,
    },
    Find(
        uuid::Uuid,
        Images,
        Vec<hanni_desktop::catalog::publisher::Destination>,
        String,
    ),
    Define(uuid::Uuid, String),
    /// The last value is the place inside the anchor, for books only.
    SaveLayout(
        String,
        hanni_desktop::catalog::publisher::Location,
        Option<i32>,
    ),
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
        Request::Recognize {
            id,
            doc,
            pages,
            cancel,
        } => {
            let ui = ui.clone();
            std::thread::spawn(move || {
                let result = recognize(&doc, &pages, &cancel);
                ui.update(move |s, tx| {
                    if let Some(l) = s.layout_mut()
                        && l.id == id
                    {
                        l.recognized(&doc, &pages, result, tx);
                    }
                });
            });
        }
        Request::RecognizeBook {
            id,
            doc,
            start,
            cancel,
        } => {
            let ui = ui.clone();
            std::thread::spawn(move || {
                let languages = languages();
                let result = doc.recognize_all(start, &languages, &cancel, |page, done| {
                    let (doc, languages) = (doc.clone(), languages.clone());
                    ui.update(move |s, tx| {
                        if let Some(l) = s.layout_mut()
                            && l.id == id
                        {
                            let l = &mut l.lettering;
                            if let Some(volume) = &mut l.volume {
                                volume.done = done;
                                volume.languages = languages;
                            }
                            // The page being read becomes selectable without a new frame.
                            if page.is_some_and(|p| l.pages.contains(&p)) {
                                l.texts = doc.text_outlines();
                                l.recognized = doc.text_ready();
                            }
                            tx.instant();
                        }
                    });
                });
                ui.update(move |s, tx| {
                    if let Some(l) = s.layout_mut()
                        && l.id == id
                    {
                        l.lettering.volume_finished(result, tx);
                    }
                });
            });
        }
        Request::Correct {
            id,
            doc,
            page,
            area,
            text,
        } => {
            let result = doc.correct_text(page, &area, &text);
            ui.update(move |s, tx| s.corrected(id, &doc, page, &area, result, tx));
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
                        if l.comic && !hanni_desktop::addons::SUPPORTED {
                            message.push_str(" · Only finds text that you added")
                        } else if l.comic && found.skipped > 0 {
                            message.push_str(&format!(
                                " · {} {} not read yet",
                                found.skipped,
                                if found.skipped == 1 { "page" } else { "pages" }
                            ))
                        } else if found.skipped > 0 {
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

        Request::SaveLayout(key, pos, shift) => {
            let saved = match shift {
                Some(shift) => db.save_place(&key, pos, shift),
                None => db.save_layout(&key, pos),
            };
            if saved.is_err() {
                ui.update(|s, tx| {
                    s.status = "Unable to save reading position.".into();
                    tx.announce(s.status.clone(), LiveRegion::Assertive);
                });
            }
        }
        Request::Open(id, asset, title) => {
            let opened = id.clone();
            let result = Reader::open(db, id, asset.as_deref(), title).and_then(|mut reader| {
                reader.layout = db
                    .layout(&reader.book)
                    .ok()
                    .and_then(|book| crate::publisher::Layout::start(book, ui.clone()));
                if reader.layout.is_none()
                    && let Images::Fixed(doc) = &reader.book.images
                {
                    return Err(if doc.comic {
                        Error::ComicEngine
                    } else {
                        Error::PdfEngine
                    });
                }
                Ok(reader)
            });
            // The book is open either way: without the date it is only missing from the list.
            let at = result
                .is_ok()
                .then(|| db.mark_opened(&opened).ok())
                .flatten();
            ui.update(move |s, tx| {
                s.reading_busy = false;
                if let Some(at) = at {
                    s.opened(&opened, at);
                }
                match result {
                    Ok(reader) => {
                        s.status.clear();
                        s.format_picker.close();
                        s.reader = Some(reader);
                        if s.layout_mut().is_none() {
                            s.display_passage(tx);
                        }
                    }
                    Err(e) => {
                        s.status = e.to_string();
                        tx.announce(s.status.clone(), LiveRegion::Assertive);
                        if let Some(r) = &mut s.reader {
                            r.error =
                                Some("Could not open that file. Check it with Library check.");
                            tx.focus("reader-format-trigger", true);
                        } else {
                            tx.focus("read", true);
                        }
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
fn languages() -> String {
    // Without a saved choice, use a language that is already on this computer.
    match crate::view::addons::preferred() {
        Some(codes) if !codes.is_empty() => codes,
        _ => {
            let info = hanni_desktop::addons::Inventory::scan();
            ["eng", "spa"]
                .into_iter()
                .find(|code| info.available(code))
                .unwrap_or("eng")
                .into()
        }
    }
}
fn recognize(
    doc: &hanni_desktop::catalog::fixed::Document,
    pages: &[usize],
    cancel: &AtomicBool,
) -> Result<(usize, String), Error> {
    let languages = languages();
    let mut count = 0;
    for &page in pages {
        count += doc.recognize(page, &languages, cancel)?;
    }
    Ok((count, languages))
}
impl crate::publisher::Lettering {
    fn volume_finished(&mut self, result: Result<usize, Error>, tx: &mut Tx) {
        self.volume = None;
        self.message = match result {
            Ok(0) => crate::keys("The whole book can be searched · Ctrl F"),
            Ok(1) => "Book ready to search · 1 page could not be read".into(),
            Ok(n) => format!("Book ready to search · {n} pages could not be read"),
            Err(Error::Cancelled) => "Stopped. The pages already read are kept.".into(),
            Err(e) => {
                self.setup = matches!(e, Error::Ocr(_));
                e.to_string()
            }
        };
        tx.announce(self.message.clone(), LiveRegion::Polite);
        tx.instant();
    }
}
impl crate::publisher::Layout {
    fn recognized(
        &mut self,
        doc: &hanni_desktop::catalog::fixed::Document,
        pages: &[usize],
        result: Result<(usize, String), Error>,
        tx: &mut Tx,
    ) {
        let l = &mut self.lettering;
        l.job = None;
        let current = l.pages == pages;
        l.recognized |= current && result.is_ok();
        l.message = match result {
            Ok((0, languages)) if current => crate::keys(&format!(
                "No text found · {languages}. Ctrl+drag to mark an area."
            )),
            Ok((n, languages)) if current => {
                l.texts = doc.text_outlines();
                l.outlines.clone_from(&l.texts);
                let due = tx.clock() + 4.;
                l.outlines_due = Some(due);
                tx.wake_at(due);
                format!(
                    "{n} {} found · {languages}. Click or drag to select.",
                    if n == 1 { "text" } else { "texts" }
                )
            }
            Ok(_) => String::new(),
            Err(Error::Cancelled) => "Cancelled.".into(),
            Err(e) => {
                l.setup = matches!(e, Error::Ocr(_));
                e.to_string()
            }
        };
        if !l.message.is_empty() {
            tx.announce(l.message.clone(), LiveRegion::Polite);
        }
        tx.instant();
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
    Correct,
}
pub struct Reader {
    pub edition: String,
    pub files: Vec<hanni_desktop::catalog::formats::Asset>,
    pub selected: String,
    pub layout: Option<crate::publisher::Layout>,
    pub title: String,
    pub book: Publication,
    pub panel: Panel,
    pub image: Option<Option<Pixels>>,
    pub offset: Arc<AtomicU32>,
    pub error: Option<&'static str>,
    /// The window has room for a panel beside the page. The view keeps it current.
    pub side: std::cell::Cell<bool>,
}
impl Reader {
    /// A note or correction is being typed. Nothing on the page may replace it.
    pub fn writing(&self) -> bool {
        matches!(self.panel, Panel::Note | Panel::Correct)
    }
    /// The page is visible and can be read, selected and turned.
    pub fn page_active(&self) -> bool {
        self.panel == Panel::Text || self.side.get() && !self.writing()
    }
    pub(crate) fn open(
        db: &Catalog,
        edition: String,
        asset: Option<&str>,
        title: String,
    ) -> Result<Self, Error> {
        let files = db.formats(&edition)?;
        let selected = files
            .iter()
            .find(|file| asset.map_or(file.original, |key| key == file.id))
            .ok_or(Error::Invalid)?
            .id
            .clone();
        let book = db.open_reader(&edition, Some(&selected))?;
        Ok(Self {
            edition,
            files,
            selected,
            title,
            offset: Arc::new(AtomicU32::new(book.position.offset)),
            book,
            layout: None,
            panel: Panel::Text,
            image: None,
            error: None,
            side: false.into(),
        })
    }
    pub fn awaiting_first_page(&self) -> bool {
        self.layout
            .as_ref()
            .is_some_and(|layout| layout.pixels.is_none())
    }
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
        if book.format.is_empty() {
            return;
        }
        let asset = if book.format == "txt" {
            book.generated.clone()
        } else {
            None
        };
        let req = Request::Open(book.id.clone(), asset, book.title.clone());
        self.open_reading(req, tx);
    }
    /// Read the text on the comic pages in view, or stop a reading in progress.
    pub fn recognize_text(&mut self, tx: &mut Tx) {
        let Some(r) = &mut self.reader else { return };
        let (Some(l), Images::Fixed(doc)) = (&mut r.layout, &r.book.images) else {
            return;
        };
        if !l.comic || l.lettering.pages.is_empty() {
            return;
        }
        if l.lettering.job.is_some() {
            l.lettering.cancel();
            return;
        }
        l.dismiss();
        let cancel = Arc::new(AtomicBool::new(false));
        let request = Request::Recognize {
            id: l.id,
            doc: doc.clone(),
            pages: l.lettering.pages.clone(),
            cancel: cancel.clone(),
        };
        if self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(Job::Read(request)).is_ok())
        {
            l.lettering.job = Some(cancel);
            l.lettering.setup = false;
            l.lettering.outlines.clear();
            l.lettering.outlines_due = None;
            l.lettering.message = "Reading text…".into();
            tx.announce("Reading text", LiveRegion::Polite);
        }
        if r.panel != Panel::Text {
            self.reading_panel(Panel::Text, tx);
        }
        tx.instant();
    }
    /// Read the whole comic in the background, or stop. The reader stays usable.
    pub fn recognize_book(&mut self, tx: &mut Tx) {
        let Some(r) = &mut self.reader else { return };
        let (Some(l), Images::Fixed(doc)) = (&mut r.layout, &r.book.images) else {
            return;
        };
        if !l.comic {
            return;
        }
        if l.lettering.volume.is_some() {
            l.lettering.cancel_volume();
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let request = Request::RecognizeBook {
            id: l.id,
            doc: doc.clone(),
            start: l.section(),
            cancel: cancel.clone(),
        };
        if self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(Job::Read(request)).is_ok())
        {
            l.lettering.volume = Some(crate::publisher::Volume {
                cancel,
                done: 0,
                languages: String::new(),
            });
            l.lettering.setup = false;
            l.lettering.message.clear();
            tx.announce("Reading the whole book", LiveRegion::Polite);
        }
        tx.instant();
    }
    pub fn switch_format(&mut self, asset: &str, tx: &mut Tx) {
        let Some(r) = &self.reader else { return };
        if self.reading_busy || r.selected == asset {
            return;
        }
        let req = Request::Open(r.edition.clone(), Some(asset.into()), r.title.clone());
        self.finish_reading();
        self.open_reading(req, tx);
    }
    pub(crate) fn open_reading(&mut self, req: Request, tx: &mut Tx) {
        self.reading_busy = true;
        self.send(Job::Read(req));
        tx.announce("Opening book", LiveRegion::Polite);
        tx.instant();
    }
    fn finish_reading(&mut self) {
        if let Some(l) = self.layout_mut() {
            l.tools.record();
            self.sync_notes();
        } else {
            self.save_reading();
        }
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
            if !r.side.get() {
                r.panel = Panel::Text;
            }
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
    /// Go to a line of the contents of a PDF. Back returns from it.
    pub fn go_heading(&mut self, index: usize, tx: &mut Tx) {
        let Some(l) = self.layout_mut() else { return };
        let Some((page, x, y)) = l.headings.get(index).and_then(|h| h.place) else {
            return;
        };
        l.go_to(page, x, y);
        l.chosen = Some(index);
        if self.reader.as_ref().is_some_and(|r| r.side.get()) {
            tx.instant();
        } else {
            self.reading_panel(Panel::Text, tx);
        }
    }
    /// Choose between the contents of a PDF and its pages.
    pub fn show_pages(&mut self, pages: bool, tx: &mut Tx) {
        if let Some(l) = self.layout_mut() {
            l.show_pages = pages;
            self.reading_panel(Panel::Contents, tx);
        }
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
            if r.panel == Panel::Text || r.side.get() {
                l.tools.record()
            }
            if panel == Panel::Text {
                l.tools.last = std::time::Instant::now()
            }
        }
        let slides = r.side.get() && (r.panel == Panel::Text) != (panel == Panel::Text);
        if slides && let Some(l) = &mut r.layout {
            l.glide = true
        }
        r.panel = panel;
        match panel {
            Panel::Notebook => tx.focus("tools-note", true),
            Panel::Find => tx.focus("reader-find", true),
            Panel::Dictionary => tx.focus("dictionary-word", true),
            Panel::Note => tx.focus("mark-note", true),
            Panel::Correct => tx.focus("correct-text", true),
            Panel::Text => {
                if r.layout.is_some() {
                    tx.focus("book-page", true);
                    if slides {
                        tx.animated();
                    } else {
                        tx.instant();
                    }
                    return;
                }
                tx.focus(r.viewport(), true);
                tx.scroll_to_instant(r.viewport(), 0., r.position().offset as f32);
            }
            Panel::Contents => {
                let target = match &r.layout {
                    Some(l) if l.shows_headings() => {
                        let first = || l.headings.iter().position(|h| h.place.is_some());
                        format!("heading-{}", l.heading().or_else(first).unwrap_or(0))
                    }
                    Some(l) if l.fixed => {
                        let first = l.section() / 6 * 6;
                        self.fixed_pages(first, tx);
                        if slides {
                            tx.animated();
                        }
                        return;
                    }
                    Some(l) => format!("toc-{}", l.section()),
                    None => format!("toc-{}", r.section()),
                };
                tx.focus(target.clone(), true);
                tx.scroll_center_in_instant("reading-contents", target);
            }
            Panel::Appearance => tx.focus(
                if r.layout.as_ref().is_some_and(|l| l.fixed) {
                    "fit-page"
                } else if r.layout.is_some() {
                    "custom"
                } else {
                    "font-larger"
                },
                true,
            ),
        }
        if slides {
            tx.animated();
        } else {
            tx.instant();
        }
    }
    pub fn reading_back(&mut self, tx: &mut Tx) {
        if self.reader.as_ref().is_some_and(|r| r.panel != Panel::Text) {
            let panel = self.reader.as_ref().unwrap().panel;
            if let Some(l) = self.layout_mut()
                && l.tools.popup
            {
                l.dismiss();
            }
            let target = if panel == Panel::Dictionary
                && self.layout_mut().is_some_and(|l| l.tools.draft.is_some())
            {
                Panel::Note
            } else {
                Panel::Text
            };
            if matches!(panel, Panel::Note | Panel::Correct)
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
            self.finish_reading();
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
                    ["paper", "sepia", "night", "auto"][p.theme as usize]
                ),
                LiveRegion::Polite,
            );
            self.save_reading();
            tx.instant();
        }
    }
    /// Escape from a panel, wherever the focus is.
    pub fn panel_escape(&mut self, tx: &mut Tx) {
        self.reading_key(&Key::Escape, tx);
    }
    pub fn toggle_page_text(&mut self, tx: &mut Tx) {
        let Some(l) = self.layout_mut() else { return };
        if l.comic || l.tools.dragging {
            return;
        }
        l.text_mode = !l.text_mode;
        if l.text_mode {
            l.dismiss();
            l.clear_selection();
            l.motion = None;
            l.page_text.set_caret(0);
            tx.focus("page-text", true);
        } else {
            tx.focus("book-page", true);
        }
        tx.instant();
    }

    pub fn reading_key(&mut self, key: &Key, tx: &mut Tx) -> bool {
        let Some(r) = &self.reader else { return false };
        if r.awaiting_first_page() {
            if *key == Key::Escape {
                self.reading_back(tx);
            }
            return true;
        }
        if self.format_picker.is_open()
            || (tx.focused() == Some("reader-format-trigger") && matches!(key, Key::Up | Key::Down))
        {
            return false;
        }
        let panel = r.panel;
        let on_page = panel == Panel::Text
            || r.page_active()
                && (tx.focused() == Some("book-page")
                    || r.layout.as_ref().is_some_and(|l| l.tools.popup));
        if let Some(l) = self.layout_mut() {
            if l.text_mode {
                match key {
                    Key::Escape | Key::Function(7) => self.toggle_page_text(tx),
                    Key::Function(8) => {
                        let (previous, next) = l.around();
                        if tx.mods().shift {
                            if previous {
                                self.turn(-1, tx)
                            } else {
                                tx.announce("Start of book", LiveRegion::Polite);
                            }
                        } else if next {
                            self.turn(1, tx);
                        } else {
                            tx.announce("End of book", LiveRegion::Polite);
                        }
                    }
                    // Leave the arrows, selection and copy to the read-only field.
                    _ => return false,
                }
                return true;
            }
            match key {
                Key::Function(7)
                    if panel == Panel::Text
                        && !l.comic
                        && l.address.is_none()
                        && !l.tools.popup =>
                {
                    self.toggle_page_text(tx)
                }
                Key::Escape if l.tools.popup || l.address.is_some() => {
                    self.close_page_menu(tx);
                }
                Key::Command('c') if on_page => self.copy_text(tx),
                Key::Delete if l.tools.popup => self.delete_active(tx),
                Key::Function(10) if on_page && tx.mods().shift => l.cycle_visible(tx),
                Key::ContextMenu if on_page => l.cycle_visible(tx),
                Key::Command('z')
                    if (on_page || panel == Panel::Notebook) && l.tools.undo.is_some() =>
                {
                    self.remove_mark(None, tx)
                }
                Key::Escape if l.tools.dragging => {
                    l.clear_selection();
                    tx.cancel_pointer();
                }
                Key::Escape => self.reading_back(tx),
                _ if !on_page
                    && matches!(
                        panel,
                        Panel::Note | Panel::Correct | Panel::Dictionary | Panel::Find
                    ) =>
                {
                    return false;
                }
                Key::Command('b') => self.bookmark(tx),
                Key::Command('l') => self.reading_panel(Panel::Notebook, tx),
                Key::Command('r') if l.comic && hanni_desktop::addons::SUPPORTED => {
                    self.recognize_text(tx)
                }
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
                Key::Function(11) => self.full_reading(tx),
                _ if !on_page => return false,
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
            // A panel that opened or closed chose its own motion.
            if self.reader.as_ref().is_none_or(|r| r.panel == panel) {
                tx.instant();
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use hanni_desktop::catalog::{ImportOutcome, conversion::Settings};
    use rune::{Env, Runtime};
    use std::sync::{atomic::AtomicBool, mpsc};

    #[test]
    fn format_picker_saves_the_current_file_before_switching() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.txt");
        std::fs::write(&path, "Chapter 1\n\nA walk by the river.").unwrap();
        let mut db = Catalog::open(&dir.path().join("library")).unwrap();
        let plan = db.plan_import(&path).unwrap();
        let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
            panic!()
        };
        let (jobs, receiver) = mpsc::channel();
        let state = State {
            jobs: Some(jobs),
            reader: Some(Reader::open(&db, id.clone(), None, "Sample".into()).unwrap()),
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (420., 560.),
            Env::new(false, 1.),
        );
        ui.frame(0.);
        assert!(
            !ui.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("reader-format-trigger"))
        );

        let epub = db
            .convert(&id, Settings::default(), &AtomicBool::new(false))
            .unwrap();
        let reader = Reader::open(&db, id.clone(), None, "Sample".into()).unwrap();
        let original_key = reader.book.key.clone();
        ui.update(|s, _| s.reader = Some(reader));
        ui.frame(0.);
        ui.click("reader-format-trigger");
        ui.frame(0.);
        ui.settle_all();
        ui.frame(0.);
        ui.click(&format!("reader-format-option-{epub}"));
        assert!(
            matches!(receiver.try_recv(), Ok(Job::Read(Request::Save(key, _))) if key == original_key)
        );
        assert!(
            matches!(receiver.try_recv(), Ok(Job::Read(Request::Open(book, Some(file), _))) if book == id && file == epub)
        );
    }
}
