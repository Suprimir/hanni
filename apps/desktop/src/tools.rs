//! Reading tools share one edition, one position and one offscreen document.
use crate::{
    Job, State,
    publisher::Layout,
    reader::{Panel, Request},
};
use hanni_desktop::catalog::notebook::{Mark, Matches, Notebook};
use rune::{LiveRegion, TextEdit, Tx};
use std::time::Instant;

pub struct Tools {
    pub book: Notebook,
    pub query: TextEdit,
    pub term: TextEdit,
    pub note: TextEdit,
    pub draft: Option<Mark>,
    pub editing: Option<usize>,
    pub hits: Matches,
    pub message: String,
    pub definition: String,
    pub preview: Vec<[f32; 4]>,
    pub dragging: bool,
    pub pick: Option<[f32; 4]>,
    pub flash: Option<(i32, i32)>,
    pub minutes: usize,
    pub last: Instant,
    pub undo: Option<Mark>,
}
impl Tools {
    pub fn new(book: Notebook) -> Self {
        Self {
            book,
            query: TextEdit::default(),
            term: TextEdit::default(),
            note: TextEdit::default(),
            draft: None,
            editing: None,
            hits: Matches::default(),
            message: String::new(),
            definition: String::new(),
            preview: Vec::new(),
            dragging: false,
            pick: None,
            flash: None,
            minutes: 0,
            last: Instant::now(),
            undo: None,
        }
    }
    pub fn record(&mut self) {
        let elapsed = self.last.elapsed().as_secs();
        self.last = Instant::now();
        self.book.seconds = self.book.seconds.saturating_add(elapsed.min(120));
    }
    pub fn edit(&mut self, mark: Mark, index: Option<usize>) {
        self.note = TextEdit::new(mark.note.clone());
        self.editing = index;
        self.draft = Some(mark);
    }
}
impl Layout {
    pub fn bookmark(&self) -> Option<usize> {
        self.tools
            .book
            .marks
            .iter()
            .position(|m| m.color == 0 && m.section == self.section() && m.start == self.pos[1])
    }
    pub fn here(&self) -> Mark {
        Mark {
            section: self.section(),
            start: self.pos[1].max(0),
            end: self.pos[1].max(0),
            quote: self.text.chars().take(100).collect(),
            note: String::new(),
            color: 0,
        }
    }
    pub fn preview_selection(&mut self, points: [f32; 4]) {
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
    pub fn save_mark(&mut self, tx: &mut Tx) {
        let Some(l) = self.layout_mut() else { return };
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
        self.reading_panel(Panel::Text, tx);
        tx.announce("Saved to notebook", LiveRegion::Polite);
    }
    pub fn remove_mark(&mut self, index: Option<usize>, tx: &mut Tx) {
        let Some(l) = self.layout_mut() else { return };
        if let Some(i) = index {
            l.tools.undo = Some(l.tools.book.marks.remove(i));
        } else if let Some(mark) = l.tools.undo.take() {
            l.tools.book.marks.push(mark)
        }
        l.request("refresh", 0);
        self.sync_notes();
        tx.focus("tools-find", true);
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
        l.history.push((l.pos[0], l.pos[1]));
        l.pos[0] = mark.section as i32;
        l.pos[1] = mark.start;
        l.tools.flash = hit.then_some((mark.start, mark.end));
        l.request("layout", 0);
        self.reading_panel(Panel::Text, tx);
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
