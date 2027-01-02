//! Reading tools share one edition, one position and one offscreen document.
use crate::{
    Job, State,
    publisher::Layout,
    reader::{Panel, Request},
};
use hanni_desktop::catalog::{
    Error,
    fixed::Document,
    notebook::{Mark, Matches, Notebook},
    reading::Images,
};
use rune::{LiveRegion, TextEdit, Tx};
use std::time::Instant;

/// A saved highlight on the page in view.
pub struct Shown {
    pub start: i32,
    pub end: i32,
    pub boxes: Vec<[f32; 4]>,
    pub section: usize,
    /// The place of the mark in a PDF. Marks from another text engine can share offsets.
    pub area: Vec<[f32; 4]>,
}
impl Shown {
    fn is(&self, mark: &Mark) -> bool {
        (self.start, self.end) == (mark.start, mark.end)
            && (self.area.is_empty() || self.area == mark.area)
    }
    /// Whether a selection covers the same words. The boxes of two text engines differ a little.
    pub fn covers(&self, boxes: &[[f32; 4]]) -> bool {
        let near = |a: &[f32; 4], b: &[f32; 4]| {
            let slack = a[3].min(b[3]) * 0.4;
            let middle = |r: &[f32; 4]| r[1] + r[3] / 2.;
            (a[0] - b[0]).abs() < slack
                && (a[0] + a[2] - b[0] - b[2]).abs() < slack
                && (middle(a) - middle(b)).abs() < slack
        };
        self.boxes.len() == boxes.len() && self.boxes.iter().zip(boxes).all(|(a, b)| near(a, b))
    }
}
pub struct Tools {
    pub visible: Vec<Shown>,
    pub hover: Option<usize>,
    pub popup: bool,
    pub book: Notebook,
    pub query: TextEdit,
    pub term: TextEdit,
    pub note: TextEdit,
    pub draft: Option<Mark>,
    pub editing: Option<usize>,
    pub hits: Matches,
    pub focus_count: bool,
    pub message: String,
    pub definition: String,
    /// Highlights and selection of the page as readable text, by range.
    pub copies: Vec<(i32, i32, String)>,
    pub copied: bool,
    pub preview: Vec<[f32; 4]>,
    pub dragging: bool,
    pub pick: Option<[f32; 4]>,
    /// The drag marks an area of a comic page instead of its text.
    pub area: bool,
    /// The search result just opened.
    pub flash: Option<Mark>,
    pub minutes: usize,
    pub last: Instant,
    pub undo: Option<Mark>,
}
impl Tools {
    pub fn new(book: Notebook) -> Self {
        Self {
            visible: vec![],
            hover: None,
            popup: false,
            book,
            query: TextEdit::default(),
            term: TextEdit::default(),
            note: TextEdit::default(),
            draft: None,
            editing: None,
            hits: Matches::default(),
            focus_count: false,
            message: String::new(),
            definition: String::new(),
            copies: Vec::new(),
            copied: false,
            preview: Vec::new(),
            dragging: false,
            pick: None,
            area: false,
            flash: None,
            minutes: 0,
            last: Instant::now(),
            undo: None,
        }
    }
    /// Only count time on the page alone. A side panel pauses the clock
    /// even when the page beside it still accepts navigation.
    pub fn record(&mut self, panel: Panel) {
        let now = Instant::now();
        if panel == Panel::Text {
            let elapsed = now.duration_since(self.last).as_secs();
            self.book.seconds = self.book.seconds.saturating_add(elapsed.min(120));
        }
        self.last = now;
    }
    /// Take the new offsets of the highlights whose quote is now in another place of the chapter:
    /// section, start and end before, start and end now. Returns whether any mark changed.
    pub fn follow(&mut self, moved: &serde_json::Value) -> bool {
        let moved: Vec<(usize, i32, i32, i32, i32)> =
            serde_json::from_value(moved.clone()).unwrap_or_default();
        let mut changed = false;
        for (section, start, end, new_start, new_end) in moved {
            for mark in &mut self.book.marks {
                if mark.color != 0 && (mark.section, mark.start, mark.end) == (section, start, end)
                {
                    (mark.start, mark.end) = (new_start, new_end);
                    changed = true;
                }
            }
        }
        changed
    }
    pub fn edit(&mut self, mark: Mark, index: Option<usize>) {
        self.note = TextEdit::new(mark.note.clone());
        self.editing = index;
        self.copied = false;
        self.draft = Some(mark);
    }
}
impl Layout {
    pub fn finish_search(
        &mut self,
        found: Matches,
        panel: Panel,
        mac_accessibility: bool,
        tx: &mut Tx,
    ) {
        let mut message = if found.total == 1 {
            "1 match".to_string()
        } else {
            format!("{} matches", found.total)
        };
        if found.total > 200 {
            message.push_str(" · Showing the first 200")
        }
        if self.comic && !hanni_desktop::addons::SUPPORTED {
            message.push_str(" · Only finds text that you added")
        } else if self.comic && found.skipped > 0 {
            message.push_str(&format!(
                " · {} {} not read yet",
                found.skipped,
                if found.skipped == 1 { "page" } else { "pages" }
            ))
        } else if found.skipped > 0 {
            message.push_str(&format!(" · {} documents skipped", found.skipped))
        }

        self.tools.hits = found;
        self.tools.message = message;
        // The worker may finish after the user left the panel or moved on.
        self.tools.focus_count = panel == Panel::Find
            && mac_accessibility
            && (tx.focus_within("reader-find") || tx.focus_within("search-book"));
        if self.tools.focus_count {
            tx.focus("match-count", true);
        } else if panel == Panel::Find {
            tx.announce(self.tools.message.clone(), LiveRegion::Polite);
        }
        tx.instant();
    }

    pub fn dismiss(&mut self) {
        self.address = None;
        self.tools.hover = None;
        if self.tools.popup {
            self.tools.popup = false;
            self.tools.draft = None;
            self.tools.editing = None;
            self.clear_selection();
        }
    }
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.tools.visible.iter().rposition(|shown| {
            shown
                .boxes
                .iter()
                .any(|&[a, b, w, h]| x >= a && y >= b && x < a + w && y < b + h)
        })
    }
    pub fn open_visible(&mut self, index: usize, tx: &mut Tx) {
        let Some(shown) = self.tools.visible.get(index) else {
            return;
        };
        let Some(i) = self.tools.book.marks.iter().position(|m| {
            shown.is(m)
                && self
                    .sections
                    .get(m.section)
                    .is_some_and(|s| s.0 == self.sections[shown.section].0)
        }) else {
            return;
        };
        self.tools.preview = shown.boxes.clone();
        self.tools.edit(self.tools.book.marks[i].clone(), Some(i));
        self.tools.popup = true;
        self.tools.hover = None;
        tx.announce(
            format!("Highlight: {}", self.tools.book.marks[i].quote),
            LiveRegion::Polite,
        );
        tx.focus("Amber", true);
        tx.instant();
    }
    pub fn cycle_visible(&mut self, tx: &mut Tx) {
        let n = self.tools.visible.len();
        if n == 0 {
            tx.announce("No highlights on this page", LiveRegion::Polite);
            return;
        }
        let next = self
            .tools
            .draft
            .as_ref()
            .filter(|_| self.tools.popup)
            .and_then(|m| {
                self.tools.visible.iter().position(|shown| {
                    shown.is(m)
                        && if self.fixed {
                            shown.section == m.section
                        } else {
                            // Two chapters on screen can have a highlight at the same offsets.
                            self.sections.get(m.section).map(|s| &s.0)
                                == self.sections.get(shown.section).map(|s| &s.0)
                        }
                })
            })
            .map(|i| (i + 1) % n)
            .or(self.tools.hover)
            .unwrap_or(0);
        self.open_visible(next, tx);
    }
    pub fn bookmark(&self) -> Option<usize> {
        self.tools.book.marks.iter().position(|m| {
            m.color == 0 && m.section == self.section() && (self.fixed || m.start == self.pos[1])
        })
    }
    pub fn here(&self) -> Mark {
        Mark {
            section: self.section(),
            start: self.pos[1].max(0),
            end: self.pos[1].max(0),
            quote: self.text.chars().take(100).collect(),
            note: String::new(),
            color: 0,
            area: vec![],
        }
    }
    pub fn preview_selection(&mut self, points: [f32; 4]) {
        self.dismiss();
        self.tools.dragging = true;
        self.tools.pick = Some(points);
        self.request("preview", 0);
    }
    pub fn clear_selection(&mut self) {
        self.tools.dragging = false;
        self.tools.preview.clear();
        self.tools.pick = None;
        if matches!(self.pending, Some(("preview", _))) {
            self.pending = None;
        }
    }
    pub fn select(&mut self, points: [f32; 4]) {
        self.dismiss();
        self.clear_selection();
        self.tools.pick = Some(points);
        self.request("select", 0);
    }
}
impl State {
    pub fn sync_notes(&mut self) {
        let jobs = self.jobs.clone();
        if let Some(l) = self.layout_mut()
            && let Some(jobs) = jobs
        {
            let _ = jobs.send(Job::Read(Request::Notebook(
                l.key.clone(),
                l.tools.book.clone(),
            )));
        }
    }
    pub fn bookmark(&mut self, tx: &mut Tx) {
        let Some(l) = self.layout_mut() else { return };
        l.dismiss();
        if l.pixels.is_none() || l.pos[1] < 0 {
            return;
        }
        let message = if let Some(i) = l.bookmark() {
            l.tools.undo = Some(l.tools.book.marks.remove(i));
            "Bookmark removed. Undo in Tools."
        } else {
            l.tools.book.marks.push(l.here());
            "Bookmark added"
        };
        self.sync_notes();
        tx.announce(message, LiveRegion::Polite);
        tx.instant();
    }
    pub fn edit_mark(&mut self, index: Option<usize>, tx: &mut Tx) {
        let Some(l) = self.layout_mut() else { return };
        l.dismiss();
        let mark = if let Some(i) = index {
            l.tools.book.marks[i].clone()
        } else if let Some(i) = l.bookmark() {
            return self.edit_mark(Some(i), tx);
        } else {
            l.here()
        };
        l.tools.edit(mark, index);
        self.reading_panel(Panel::Note, tx);
    }
    /// Copy the selected text or the open highlight to the system clipboard.
    pub fn copy_text(&mut self, tx: &mut Tx) {
        let Some(l) = self.layout_mut() else { return };
        let text = l.tools.draft.as_ref().filter(|_| l.tools.popup).map(|m| {
            l.tools
                .copies
                .iter()
                .find(|c| !l.fixed && (c.0, c.1) == (m.start, m.end))
                .map(|c| c.2.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| m.quote.split_whitespace().collect::<Vec<_>>().join(" "))
        });
        let Some(text) = text.filter(|t| !t.is_empty()) else {
            tx.announce("Select text to copy", LiveRegion::Polite);
            return;
        };
        tx.copy_then(text, |s: &mut Self, result, tx| {
            let copied = result.is_ok();
            if let Some(l) = s.layout_mut() {
                l.tools.copied = copied;
            }
            tx.announce(
                if copied {
                    "Text copied"
                } else {
                    "Unable to copy the text"
                },
                LiveRegion::Polite,
            );
            tx.instant();
        });
    }
    /// Open the text under the selection for correction, or an empty field where
    /// recognition found nothing.
    pub fn edit_text(&mut self, tx: &mut Tx) {
        let Some(r) = &mut self.reader else { return };
        let (Some(l), Images::Fixed(doc)) = (&mut r.layout, &r.book.images) else {
            return;
        };
        let Some(mark) = &l.tools.draft else { return };
        l.tools.note = TextEdit::new(doc.correctable_text(mark.section, &mark.area));
        l.tools.popup = false;
        self.reading_panel(Panel::Correct, tx);
    }
    pub fn save_text(&mut self, tx: &mut Tx) {
        let Some(r) = &mut self.reader else { return };
        let (Some(l), Images::Fixed(doc)) = (&mut r.layout, &r.book.images) else {
            return;
        };
        if l.tools.note.text.chars().count() > 4096 {
            r.error = Some("Use at most 4,096 characters.");
            tx.announce("Use at most 4,096 characters.", LiveRegion::Assertive);
            return;
        }
        let Some(mark) = l.tools.draft.take() else {
            return;
        };
        l.tools.editing = None;
        if r.error == Some("Use at most 4,096 characters.") {
            r.error = None;
        }
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Job::Read(Request::Correct {
                id: l.id,
                doc: doc.clone(),
                page: mark.section,
                area: mark.area,
                text: l.tools.note.text.clone(),
            }));
        }
        self.reading_panel(Panel::Text, tx);
    }
    /// Show a stored correction and bring the quotes of the marks over it up to date.
    pub(crate) fn corrected(
        &mut self,
        id: uuid::Uuid,
        doc: &Document,
        page: usize,
        area: &[[f32; 4]],
        result: Result<(), Error>,
        tx: &mut Tx,
    ) {
        let Some(l) = self.layout_mut().filter(|l| l.id == id) else {
            return;
        };
        let saved = result.is_ok();
        let message = if saved {
            "Text saved"
        } else {
            "Unable to save the text. Check library storage."
        };
        if saved {
            let touches = |a: &[f32; 4], b: &[f32; 4]| {
                a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
            };
            for mark in &mut l.tools.book.marks {
                if mark.section == page
                    && mark.area.iter().any(|a| area.iter().any(|b| touches(a, b)))
                {
                    mark.quote = doc.marked_text(page, &mark.area);
                }
            }
            // Results quote the old text.
            l.tools.hits = Matches::default();
            l.tools.focus_count = false;
            l.tools.message.clear();
            l.tools.flash = None;
            l.request("refresh", 0);
        }
        l.lettering.message = message.into();
        if saved {
            self.sync_notes();
        }
        tx.announce(
            message,
            if saved {
                LiveRegion::Polite
            } else {
                LiveRegion::Assertive
            },
        );
        tx.instant();
    }
    pub fn save_mark(&mut self, tx: &mut Tx) {
        let Some(l) = self.layout_mut() else { return };
        let from_page = l.tools.popup;
        let Some(mut mark) = l.tools.draft.clone() else {
            return;
        };
        let note = l.tools.note.text.trim();
        if note.chars().count() > 4096 {
            let message = "Use at most 4,096 characters.";
            self.reader.as_mut().unwrap().error = Some(message);
            tx.announce(message, LiveRegion::Assertive);
            return;
        }
        mark.note = note.into();
        if let Some(i) = l.tools.editing.take() {
            l.tools.book.marks[i] = mark
        } else {
            l.tools.book.marks.push(mark)
        }
        l.tools.draft = None;
        l.tools.flash = None;
        l.request("refresh", 0);
        self.sync_notes();
        if let Some(r) = &mut self.reader
            && r.error == Some("Use at most 4,096 characters.")
        {
            r.error = None;
        }
        if from_page && self.reader.as_ref().is_some_and(|r| r.page_active()) {
            // Highlighting keeps the panel beside the page.
            tx.focus("book-page", true);
            tx.instant();
        } else {
            self.reading_panel(Panel::Text, tx);
        }
        tx.announce("Saved to notebook", LiveRegion::Polite);
    }
    pub fn delete_active(&mut self, tx: &mut Tx) {
        if let Some(l) = self.layout_mut()
            && l.tools.popup
            && let Some(i) = l.tools.editing
        {
            self.remove_mark(Some(i), tx);
        }
    }
    pub fn remove_mark(&mut self, index: Option<usize>, tx: &mut Tx) {
        let Some(l) = self.layout_mut() else { return };
        l.dismiss();
        if let Some(i) = index {
            l.tools.undo = Some(l.tools.book.marks.remove(i));
        } else if let Some(mark) = l.tools.undo.take() {
            if let Some(old) = l.tools.book.marks.iter_mut().find(|m| {
                (m.section, m.start, m.end) == (mark.section, mark.start, mark.end)
                    && m.area == mark.area
            }) {
                *old = mark;
            } else {
                l.tools.book.marks.push(mark)
            }
        }
        l.request("refresh", 0);
        self.sync_notes();
        let reading = self
            .reader
            .as_ref()
            .is_some_and(|r| r.panel != Panel::Notebook);
        tx.focus(if reading { "book-page" } else { "tools-note" }, true);
        tx.announce(
            if index.is_some() {
                crate::keys("Removed. Ctrl Z to undo.")
            } else {
                "Restored".into()
            },
            LiveRegion::Polite,
        );
        tx.instant();
    }
    pub fn go_mark(&mut self, index: usize, hit: bool, tx: &mut Tx) {
        let Some(l) = self.layout_mut() else { return };
        let mark = if hit {
            &l.tools.hits.hits[index]
        } else {
            &l.tools.book.marks[index]
        };
        if mark.section >= l.sections.len() {
            return;
        }
        l.history.push([l.pos[0], l.pos[1], l.shift]);
        l.shift = 0;
        l.pos[0] = l.spread_start(mark.section) as i32;
        let place = mark.area.first().copied();
        l.pos[1] = if l.fixed && !l.comic {
            // The offsets of an old PDF highlight are from another text engine. Without a place
            // only its page is known, except for a result of the current one.
            if mark.color == 0 || hit && place.is_none() {
                mark.start
            } else {
                1_000_000_000
            }
        } else if mark.area.is_empty() {
            mark.start
        } else {
            // In a continuous strip, leave room above so the rest of the bubble shows.
            (mark.start - 100_000).max(1_000_000_000)
        };
        l.target = place.filter(|_| !l.comic);
        l.panel_jump = hit.then_some(crate::publisher::PanelJump::Match(index));
        l.tools.flash = hit.then(|| mark.clone());
        l.chosen = None;
        l.request("layout", 0);
        if self.reader.as_ref().is_some_and(|r| r.side.get()) {
            tx.instant();
        } else {
            self.reading_panel(Panel::Text, tx);
        }
    }
    pub fn highlight_hit(&mut self, index: usize, tx: &mut Tx) {
        self.go_mark(index, true, tx);
        if let Some(l) = self.layout_mut() {
            let mut mark = l.tools.hits.hits[index].clone();
            mark.note.clear();
            l.tools.edit(mark, None);
            self.reading_panel(Panel::Note, tx);
        }
    }
    pub fn find_text(&mut self, tx: &mut Tx) {
        let Some(r) = &mut self.reader else { return };
        let Some(l) = &mut r.layout else { return };
        let query = l.tools.query.text.trim().to_string();
        l.tools.focus_count = false;
        l.panel_jump = None;
        l.tools.hits = Matches::default();
        if query.is_empty() || query.chars().count() > 160 {
            l.tools.message = "Enter 1–160 characters.".into();
            return;
        }
        if l.tools.message == "Searching this book…" {
            return;
        }
        l.tools.message = "Searching this book…".into();
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Job::Read(Request::Find(
                l.id,
                r.book.images.clone(),
                l.sections.clone(),
                query,
            )));
        }
        tx.instant();
    }
    pub fn define(&mut self, tx: &mut Tx) {
        let jobs = self.jobs.clone();
        let Some(l) = self.layout_mut() else { return };
        let word = l.tools.term.text.trim().to_string();
        if word.is_empty() || word.len() > 128 {
            l.tools.definition = "Enter a word or short phrase.".into();
            return;
        }
        if l.tools.definition == "Looking up…" {
            return;
        }
        l.tools.definition = "Looking up…".into();
        if let Some(jobs) = jobs {
            let _ = jobs.send(Job::Read(Request::Define(l.id, word)));
        }
        tx.instant();
    }
}
