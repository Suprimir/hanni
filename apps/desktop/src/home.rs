//! What the library remembers between sessions, and how its views are ordered.
use crate::{Filter, Job, Sort, State, appearance::Appearance};
use rune::{TextEdit, Tx, prefs::Prefs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Home {
    covers: bool,
    hide_details: bool,
    /// The order for every view without one of its own.
    order: Sort,
    reverse: bool,
    /// Sections of the sidebar that show only their name.
    folded: BTreeSet<String>,
    /// Keep changes in the preferences of this computer.
    #[serde(skip)]
    keep: bool,
}
impl Default for Home {
    fn default() -> Self {
        Self {
            covers: true,
            hide_details: false,
            order: Sort::Title,
            reverse: false,
            folded: ["Authors", "Tags"].map(String::from).into(),
            keep: false,
        }
    }
}
impl Home {
    pub fn folded(&self, section: &str) -> bool {
        self.folded.contains(section)
    }
}

impl Sort {
    pub const ALL: [(Sort, &'static str); 8] = [
        (Sort::Title, "Title"),
        (Sort::Author, "Author"),
        (Sort::Series, "Series"),
        (Sort::Opened, "Last read"),
        (Sort::Added, "Date added"),
        (Sort::Year, "Year"),
        (Sort::Rating, "Rating"),
        (Sort::Size, "Size"),
    ];
    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|(s, _)| *s == self).unwrap().1
    }
    /// An arrow up for A to Z or oldest first.
    pub fn arrow(self, reverse: bool) -> &'static str {
        let ascending = matches!(self, Sort::Title | Sort::Author | Sort::Series);
        if ascending != reverse { "↑" } else { "↓" }
    }
}

impl State {
    pub fn start_home(&mut self, appearance: Appearance) {
        self.appearance = appearance;
        self.home = Prefs::open(crate::app_id())
            .get("library")
            .unwrap_or_default();
        self.home.keep = true;
        self.grid = self.home.covers;
        self.hide_details = self.home.hide_details;
        self.order = self.home.order;
        self.reverse = self.home.reverse;
    }
    pub fn keep_home(&mut self) {
        self.home.covers = self.grid;
        self.home.hide_details = self.hide_details;
        if self.home.keep {
            // Losing this choice only means choosing it again.
            let _ = Prefs::open(crate::app_id()).set("library", &self.home);
        }
    }
    pub fn fold_section(&mut self, section: &str) {
        if !self.home.folded.remove(section) {
            self.home.folded.insert(section.into());
        }
        self.keep_home();
    }
    fn own_order(&self) -> Option<Sort> {
        match self.filter {
            Filter::Recent => Some(Sort::Added),
            Filter::Reading => Some(Sort::Opened),
            Filter::Series(_) => Some(Sort::Series),
            _ => None,
        }
    }
    pub fn show_filter(&mut self, filter: Filter, tx: &mut Tx) {
        let group = |f: &Filter| {
            matches!(
                f,
                Filter::Collection(_) | Filter::Series(_) | Filter::Tag(_)
            )
        };
        if filter == Filter::All || group(&filter) || group(&self.filter) {
            self.search = TextEdit::default();
        }
        self.filter = filter;
        (self.order, self.reverse) = match self.own_order() {
            Some(order) => (order, false),
            None => (self.home.order, self.home.reverse),
        };
        self.pending_details = None;
        self.show_filters = false;
        self.inspect = false;
        self.reset(tx)
    }
    pub fn sort_by(&mut self, order: Sort, reverse: bool, tx: &mut Tx) {
        self.order = order;
        self.reverse = reverse;
        if self.own_order().is_none() {
            self.home.order = order;
            self.home.reverse = reverse;
            self.keep_home();
        }
        self.reset(tx)
    }
    /// Books in progress, last opened first.
    pub fn in_progress(&self) -> Vec<usize> {
        let mut ids: Vec<_> = (0..self.books.len())
            .filter(|&i| self.books[i].details.status == "reading")
            .collect();
        ids.sort_by_key(|&i| std::cmp::Reverse((self.books[i].opened_at, self.books[i].added_at)));
        ids
    }
    pub fn opened(&mut self, id: &str, at: i64) {
        if let Some(book) = self.books.iter_mut().find(|b| b.id == id) {
            book.set_opened(at);
            self.refresh();
        }
    }
    pub fn set_status(&mut self, ids: Vec<String>, status: &'static str) {
        self.send(Job::Edit(
            ids,
            "status",
            status.into(),
            "Reading status updated",
        ));
    }
}
