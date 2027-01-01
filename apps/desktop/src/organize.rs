//! Organization commands share the library's single catalog worker.
use crate::{Filter, Job, Sort, State};
use hanni_desktop::catalog::{
    Catalog, Error,
    organizer::{CollectionStyle, Group, LibraryCover, Patch, Plan},
};
use rune::{AppHandle, LiveRegion, TextEdit, Tx};
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default, PartialEq, Clone, Copy, Debug)]
pub enum Page {
    #[default]
    Home,
    Edit,
    Review,
    Search,
    Duplicates,
    Compare,
    Quality,
    Rename,
}
enum Delivery {
    Focus { key: &'static str, entered: bool },
    Pending(f64, LiveRegion),
    Sent,
}

pub struct EditNotice {
    delivery: Delivery,
    message: String,
    page: Option<Page>,
}

impl EditNotice {
    fn is_current(&self, desk: &Desk, status: &str) -> bool {
        let current = if desk.open { &desk.notice } else { status };
        self.page == desk.open.then_some(desk.page) && self.message == current
    }
}

pub struct CoverDraft {
    pub image: Option<LibraryCover>,
    pub preview: Option<rune::Pixels>,
}

#[derive(Default)]
pub struct Desk {
    pub open: bool,
    /// Opened for one task from the library, and closed when it is done.
    direct: bool,
    pub busy: bool,
    pub cancel: Option<Arc<AtomicBool>>,
    pub page: Page,
    pub back: Vec<Page>,
    pub offset: usize,
    pub fields: HashMap<String, TextEdit>,
    pub initial: Patch,
    pub selected: HashSet<String>,
    pub bulk: bool,
    pub cover: Option<CoverDraft>,
    pub clear: HashSet<String>,
    pub mode: String,
    pub notice: String,
    pub plan: Option<Plan>,
    pub groups: Vec<Group>,
    pub group: usize,
    pub reviewed: bool,
    pub term: TextEdit,
    pub name: TextEdit,
    pub category: &'static str,
    pub label: String,
    /// The detail whose books **Missing details** lists, or empty for any.
    pub lacking: &'static str,
    pub replacement: TextEdit,
}
pub enum Work {
    Groups,
    Relabel(Vec<(String, Patch)>, &'static str, String, String),
    Plan(Vec<(String, Patch)>),
    PreviewCover(String, Option<std::path::PathBuf>),
    // No draft keeps the current cover; a draft without an image restores the original.
    SaveEdition(String, Patch, Option<Option<LibraryCover>>),
    Enrich(Vec<String>, Arc<AtomicBool>),
    Apply(Plan),
    Undo(Plan),
    Save(String, Option<String>),
    Decide(String, String),
}
impl State {
    pub fn edit_metadata(&mut self, tx: &mut Tx) {
        let Some(id) = self.current().map(|b| b.id.clone()) else {
            return;
        };
        self.pending_details = None;
        self.desk = Desk {
            open: true,
            direct: true,
            ..Default::default()
        };
        self.open_edits(Some(id), tx);
    }
    /// Change the same details in several books.
    pub fn edit_several(&mut self, ids: HashSet<String>, tx: &mut Tx) {
        self.pending_details = None;
        self.desk = Desk {
            open: true,
            direct: true,
            selected: ids,
            ..Default::default()
        };
        self.open_edits(None, tx);
    }
    /// Show an edit made from the library, with the button that undoes it.
    pub fn edited(
        &mut self,
        result: Result<String, Error>,
        books: Result<Vec<crate::LibraryBook>, Error>,
        last: Option<Plan>,
        tx: &mut Tx,
    ) {
        match result {
            Ok(msg) => {
                self.undo = last.map(|plan| (msg.clone(), plan));
                self.status = msg;
            }
            Err(e) => self.status = e.to_string(),
        }
        match books {
            Ok(books) => {
                self.replace_books(books);
                self.refresh();
            }
            Err(e) => self.status = e.to_string(),
        }
        tx.announce(self.status.clone(), LiveRegion::Polite);
        tx.instant();
    }
    pub(crate) fn refresh_shelves(&mut self, shelves: Vec<(String, String)>) {
        if let Some((name, _)) = self.shelves.iter().find(|(_, q)| q == &self.search.text)
            && let Some((_, query)) = shelves.iter().find(|(n, _)| n == name)
            && *query != self.search.text
        {
            self.search = TextEdit::new(query.clone());
        }
        self.shelves = shelves;
    }
    pub fn organize(&mut self, tx: &mut Tx) {
        self.desk = Desk {
            open: true,
            term: TextEdit::new(self.search.text.clone()),
            ..Default::default()
        };
        self.desk_focus(tx);
    }
    /// Change the name of a series, a tag or a collection in every book, or remove it.
    pub fn manage_label(&mut self, kind: &'static str, name: String, tx: &mut Tx) {
        self.pending_details = None;
        self.desk = Desk {
            open: true,
            direct: true,
            page: Page::Rename,
            category: kind,
            replacement: TextEdit::new(name.clone()),
            label: name,
            ..Default::default()
        };
        self.desk_focus(tx);
    }
    /// Save a search as a smart shelf, or change the one with that name.
    pub fn edit_shelf(&mut self, name: String, query: String, tx: &mut Tx) {
        self.pending_details = None;
        self.desk = Desk {
            open: true,
            direct: true,
            page: Page::Search,
            term: TextEdit::new(query),
            name: TextEdit::new(name),
            ..Default::default()
        };
        self.desk_focus(tx);
        tx.focus("shelf-name", true);
    }
    pub fn remove_shelf(&mut self, name: String, tx: &mut Tx) {
        self.desk = Desk {
            direct: true,
            ..Default::default()
        };
        self.organize_work(Work::Save(name, None), tx);
    }
    /// Whether `message` is about an edit that can still be taken back.
    pub fn can_undo(&self, message: &str) -> bool {
        !self.desk.busy && self.undo.as_ref().is_some_and(|(m, _)| m == message)
    }
    pub fn undo_edit(&mut self, tx: &mut Tx) {
        if self.desk.busy {
            return;
        }
        if let Some((_, plan)) = self.undo.take() {
            self.organize_work(Work::Undo(plan), tx)
        }
    }
    pub fn enrich(&mut self, ids: Vec<String>, tx: &mut Tx) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.desk.cancel = Some(cancel.clone());
        self.organize_work(Work::Enrich(ids, cancel), tx);
        tx.focus("desk-back", true);
    }
    pub fn organize_work(&mut self, work: Work, tx: &mut Tx) {
        if self.desk.busy {
            return;
        }
        self.desk.busy = true;
        self.desk.notice = if matches!(work, Work::PreviewCover(..)) {
            "Loading cover…"
        } else if matches!(work, Work::SaveEdition(..)) {
            "Saving changes…"
        } else {
            "Checking library…"
        }
        .into();
        self.send(Job::Organize(work));
        tx.instant()
    }
    pub fn go(&mut self, page: Page, tx: &mut Tx) {
        self.desk.back.push(self.desk.page);
        self.desk.page = page;
        self.desk.notice.clear();
        self.desk.offset = 0;
        self.desk_focus(tx);
    }
    fn desk_target(&self) -> &'static str {
        match self.desk.page {
            Page::Home => "duplicates",
            Page::Review => "apply-edits",
            Page::Rename => "new-name",
            Page::Edit if !self.desk.bulk => "edit-title",
            Page::Edit => "edit-tags",
            _ => "desk-back",
        }
    }

    pub fn desk_focus(&self, tx: &mut Tx) {
        tx.scroll_to("desk-scroll", 0., 0.);
        tx.focus(self.desk_target(), true);
        tx.instant()
    }
    pub fn desk_back(&mut self, tx: &mut Tx) {
        if let Some(flag) = &self.desk.cancel {
            flag.store(true, Ordering::Relaxed);
            self.desk.notice = "Cancelling…".into();
            tx.instant();
        }
        if self.desk.busy {
            return;
        }
        if let Some(page) = self.desk.back.pop() {
            self.desk.page = page;
            self.desk.notice.clear();
            self.desk.plan = None;
            self.desk.offset = 0;
            self.desk_focus(tx)
        } else {
            self.desk = Desk::default();
            tx.focus("search", true);
            tx.instant()
        }
    }
    pub fn use_query(&mut self, query: String, order: Sort, tx: &mut Tx) {
        self.open_library_view(Filter::All, query, order, tx);
    }
    pub fn open_library_view(&mut self, filter: Filter, query: String, order: Sort, tx: &mut Tx) {
        self.pending_details = None;
        self.desk = Desk::default();
        self.filter = filter;
        self.show_filters = false;
        self.inspect = false;
        self.order = order;
        self.reverse = false;
        self.search = TextEdit::new(query);
        self.reset(tx);
        tx.focus("search", true);
        tx.announce(self.count_label(), LiveRegion::Polite);
        tx.instant()
    }
    pub fn open_edits(&mut self, id: Option<String>, tx: &mut Tx) {
        let mut fields = Patch::new();
        self.desk.cover = None;
        self.desk.bulk = id.is_none();
        if let Some(id) = id {
            let Some(b) = self.books.iter().find(|b| b.id == id) else {
                return;
            };
            fields = b.details.values();
            fields.insert("title".into(), b.title.clone());
            fields.insert("author".into(), b.primary_author.clone());
            fields.insert("favorite".into(), b.favorite.to_string());
            self.desk.selected = HashSet::from([id]);
        }
        self.desk.clear.clear();
        self.desk.mode = "add".into();
        self.desk.fields = fields
            .iter()
            .map(|(k, v)| (k.clone(), TextEdit::new(v.clone())))
            .collect();
        self.desk.initial = fields;
        if self.desk.direct {
            self.desk.page = Page::Edit;
            self.desk_focus(tx);
        } else {
            self.go(Page::Edit, tx)
        }
    }
    fn announce_result(&mut self, message: &str, submitting: bool, failed: bool, tx: &mut Tx) {
        if !submitting {
            tx.announce(message.to_owned(), LiveRegion::Polite);
            return;
        }
        // VoiceOver can replace a live announcement with the newly focused
        // control's speech. Give it both pieces in the same focus event.
        let delivery = if tx.key_platform() == rune::KeyPlatform::Mac {
            Delivery::Focus {
                key: if self.desk.open {
                    self.desk_target()
                } else {
                    self.library_target()
                },
                entered: false,
            }
        } else {
            let due = tx.clock() + 0.35;
            tx.wake_at(due);
            Delivery::Pending(
                due,
                if failed {
                    LiveRegion::Assertive
                } else {
                    LiveRegion::Polite
                },
            )
        };
        self.edit_notice = Some(EditNotice {
            delivery,
            message: message.to_owned(),
            page: self.desk.open.then_some(self.desk.page),
        });
    }

    fn library_target(&self) -> &'static str {
        if self.inspect && self.compact.get() {
            "back"
        } else {
            "search"
        }
    }

    pub fn result_label(&self, key: &str, label: &str) -> String {
        if let Some(notice) = &self.edit_notice
            && notice.is_current(&self.desk, &self.status)
            && matches!(notice.delivery, Delivery::Focus {key: target, ..} if target == key)
        {
            return format!("{} {label}", notice.message);
        }
        label.to_owned()
    }

    pub fn clear_result_label(&mut self) {
        if let Some(notice) = &mut self.edit_notice
            && matches!(notice.delivery, Delivery::Focus { .. })
        {
            notice.delivery = Delivery::Sent;
        }
    }

    // Keep the visible status readable without announcing the same result twice.
    pub fn library_status_live(&self) -> LiveRegion {
        if self
            .edit_notice
            .as_ref()
            .is_some_and(|n| n.page.is_none() && n.message == self.status)
        {
            LiveRegion::Off
        } else {
            LiveRegion::Polite
        }
    }

    pub fn poll_edit_notice(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(notice) = &mut self.edit_notice else {
            return false;
        };
        if !notice.is_current(&self.desk, &self.status) {
            self.edit_notice = None;
            return false;
        }
        match notice.delivery {
            Delivery::Pending(due, priority) if now >= due => {
                tx.announce(notice.message.clone(), priority);
            }
            // Poll runs before the first layout. Text inputs focus an inner child.
            Delivery::Focus {
                key,
                ref mut entered,
            } => {
                if tx.focus_within(key) {
                    *entered = true;
                    return false;
                }
                if !*entered {
                    return false;
                }
            }
            _ => return false,
        }
        notice.delivery = Delivery::Sent;
        true
    }

    pub fn desk_key(&mut self, e: &rune::KeyEvent, tx: &mut Tx) -> bool {
        if e.key == rune::Key::Escape {
            if !tx.key_repeat() {
                self.desk_back(tx);
            }
            return true;
        }
        if !e.is_command('s')
            || e.mods.shift
            || e.mods.alt
            || !matches!(self.desk.page, Page::Edit | Page::Review)
        {
            return false;
        }
        // Holding Save while a batch preview loads must never confirm the preview.
        if !tx.key_repeat() {
            self.submit_edits(tx);
        }
        true
    }
    pub fn submit_edits(&mut self, tx: &mut Tx) {
        if self.desk.busy {
            return;
        }
        if self.desk.page == Page::Review {
            if let Some(plan) = self.desk.plan.take() {
                self.organize_work(Work::Apply(plan), tx);
            }
            return;
        }
        let d = &self.desk;
        let mut patch = Patch::new();
        for (k, edit) in &d.fields {
            if d.clear.contains(k)
                || d.initial.get(k) == Some(&edit.text)
                || d.bulk && edit.text.trim().is_empty()
            {
                continue;
            }
            let name = if d.bulk && matches!(k.as_str(), "tags" | "collections") && d.mode != "set"
            {
                format!("{}_{k}", d.mode)
            } else {
                k.clone()
            };
            patch.insert(name, edit.text.clone());
        }
        for k in &d.clear {
            patch.insert(k.clone(), String::new());
        }
        if !d.bulk {
            let Some(id) = d.selected.iter().next() else {
                return;
            };
            let cover = d.cover.as_ref().map(|draft| draft.image.clone());
            self.organize_work(Work::SaveEdition(id.clone(), patch, cover), tx);
            return;
        }
        let changes = self
            .books
            .iter()
            .filter(|b| d.selected.contains(&b.id))
            .map(|b| (b.id.clone(), patch.clone()))
            .collect();
        self.organize_work(Work::Plan(changes), tx)
    }
}
pub fn execute(db: &mut Catalog, work: Work, ui: &AppHandle<State>) {
    let mut plan = None;
    let mut groups = None;
    let mut saved = None;
    let undoing = matches!(work, Work::Undo(_));
    let mut draft = None;
    let single = matches!(work, Work::SaveEdition(..));
    let submitting = matches!(work, Work::SaveEdition(..) | Work::Plan(_) | Work::Apply(_));
    let writing = single || matches!(work, Work::Apply(_) | Work::Undo(_));
    let invalidate = match &work {
        Work::SaveEdition(id, _, Some(_)) => Some(id.clone()),
        Work::Apply(p) | Work::Undo(p) => p
            .changes()
            .iter()
            .find(|c| c.cover_changed())
            .map(|c| c.before().id.clone()),
        _ => None,
    };
    let result = (|| -> Result<String, Error> {
        match work {
            Work::Groups => {
                groups = Some(db.duplicate_groups(&db.library_books()?)?);
                return Ok(String::new());
            }
            Work::Save(name, q) => {
                db.save_search(&name, q.as_deref())?;
                saved = Some(db.saved_searches()?);
                return Ok(if q.is_some() {
                    "Smart shelf saved."
                } else {
                    "Smart shelf removed."
                }
                .into());
            }
            Work::Decide(key, decision) => {
                db.review_group(&key, &decision)?;
                groups = Some(db.duplicate_groups(&db.library_books()?)?);
                return Ok("Review saved. All editions are preserved.".into());
            }
            Work::PreviewCover(id, path) => {
                let (image, preview) = if let Some(path) = path {
                    let im = crate::thumbnail::selected_cover(&path).ok_or_else(|| {
                        Error::Organization(
                            "Choose a readable PNG, JPEG or WebP image up to 16 MiB.".into(),
                        )
                    })?;
                    (Some(LibraryCover::from_image(&im)?), Some(im))
                } else {
                    (None, crate::thumbnail::read(&db.asset_path(&id)?))
                };
                draft = Some(CoverDraft {
                    image,
                    preview: preview
                        .map(|im| rune::Pixels::from_rgba(im.width(), im.height(), im.into_raw())),
                });
                return Ok(String::new());
            }
            Work::SaveEdition(id, patch, cover) => {
                let edits = match cover {
                    Some(image) => db.plan_cover_edit(&id, patch, image)?,
                    None => db.plan_edits(&[(id, patch)])?,
                };
                db.commit_edits(edits)?;
                return Ok("Changes saved.".into());
            }
            Work::Relabel(items, field, old, new) => {
                plan = Some(db.plan_relabel(&items, field, &old, &new)?)
            }
            Work::Plan(items) => plan = Some(db.plan_edits(&items)?),
            Work::Enrich(ids, cancel) => {
                let total = ids.len();
                let mut last = std::time::Instant::now();
                plan = Some(db.scan_metadata(&ids, |i| {
                    if i == 0 || last.elapsed().as_millis() >= 150 {
                        last = std::time::Instant::now();
                        ui.update(move |s, tx| {
                            s.desk.notice = format!("Checking metadata · {i} of {total}");
                            tx.instant()
                        });
                    }
                    !cancel.load(Ordering::Relaxed)
                })?);
            }
            Work::Apply(p) => {
                let n = db.commit_edits(p)?;
                return Ok(format!(
                    "Saved changes to {n} {}.",
                    if n == 1 { "book" } else { "books" }
                ));
            }
            Work::Undo(reviewed) => {
                let n = db.undo_edits(reviewed)?;
                return Ok(format!(
                    "Restored {n} {}.",
                    if n == 1 { "book" } else { "books" }
                ));
            }
        }
        Ok(String::new())
    })();
    let shelves = writing.then(|| db.saved_searches());
    let profiles = writing.then(|| db.collection_profiles());
    let books = writing.then(|| db.library_books());
    let last = (writing && !undoing && result.is_ok())
        .then(|| db.last_edit().ok().flatten())
        .flatten();
    ui.update(move |s, tx| {
        if let Some(Ok(shelves)) = shelves {
            s.refresh_shelves(shelves);
        }
        if let Some(Ok(profiles)) = profiles {
            s.profiles = profiles;
        }
        let reset_desk = writing && (!single || result.is_ok());
        // Work that started in the library ends there, also when it fails.
        let done = !s.desk.open || (writing || saved.is_some()) && result.is_ok() && s.desk.direct;
        let mut failed = result.is_err();
        let mut msg = result.unwrap_or_else(|e| e.to_string());
        if writing {
            s.undo = last.map(|plan| (msg.clone(), plan));
        }
        if let Some(draft) = draft {
            s.desk.cover = Some(draft);
        }
        if let Some(id) = invalidate {
            s.covers.retain(|(k, ..)| k != &id);
        }
        if let Some(list) = books {
            match list {
                Ok(books) => {
                    s.replace_books(books);
                    s.refresh();
                    // The label being shown may be the one that was taken back.
                    if undoing
                        && s.visible.is_empty()
                        && matches!(
                            s.filter,
                            Filter::Collection(_) | Filter::Series(_) | Filter::Tag(_)
                        )
                    {
                        s.filter = Filter::All;
                        s.refresh()
                    }
                }
                Err(e) => {
                    failed = true;
                    msg = e.to_string();
                }
            }
        }
        s.status.clear();
        if let Some(flag) = s.desk.cancel.take()
            && flag.load(Ordering::Relaxed)
        {
            plan = None;
            msg = "Metadata scan cancelled.".into();
        }
        s.desk.busy = false;
        if let Some(v) = saved {
            s.shelves = v;
        }
        if let Some(v) = groups {
            if s.desk.page == Page::Compare {
                s.desk.back.pop();
                s.desk.page = Page::Duplicates;
            }
            s.desk.groups = v;
            s.desk.offset = 0;
        }
        if let Some(p) = plan {
            s.desk.plan = Some(p);
            s.go(Page::Review, tx)
        }
        if done {
            s.desk = Desk::default();
            s.announce_result(&msg, submitting, failed, tx);
            s.status = msg;
            tx.focus(s.library_target(), true);
            tx.instant();
            return;
        }
        if reset_desk {
            // Missing details stays open, to go on with the next book.
            let quality = s.desk.back.contains(&Page::Quality);
            s.desk = Desk {
                open: true,
                term: TextEdit::new(s.search.text.clone()),
                page: if quality { Page::Quality } else { Page::Home },
                back: if quality { vec![Page::Home] } else { vec![] },
                lacking: s.desk.lacking,
                ..Default::default()
            };
        }
        if !msg.is_empty() {
            s.announce_result(&msg, submitting, failed, tx);
        }
        s.desk.notice = msg;
        s.desk_focus(tx)
    });
}

#[test]
fn mac_metadata_results_follow_focus_once() {
    use rune::{Env, Key, KeyEvent, Runtime};
    let mut rt = Runtime::new(
        State::default(),
        crate::view::library,
        (1000., 700.),
        Env::new(false, 1.),
    );
    rt.set_key_platform(rune::KeyPlatform::Mac);
    rt.set_tab_visits_controls(true);
    rt.poll = Some(State::poll);
    rt.frame(0.);
    let check = |rt: &mut Runtime<State>, expected: &str| {
        for _ in 0..6 {
            rt.frame(0.1);
        }
        let tree = rt.accessibility_tree();
        let (_, node) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
        assert_eq!(node.label(), Some(expected));
        assert!(rt.take_announcements().is_empty());
    };
    rt.update(|s, tx| {
        s.ready = true;
        s.desk.open = true;
        s.desk.page = Page::Edit;
        s.desk.notice = "Title cannot be blank.".into();
        s.announce_result("Title cannot be blank.", true, true, tx);
        s.desk_focus(tx);
    });
    check(&mut rt, "Title cannot be blank. Title");
    rt.key(KeyEvent::from(Key::Text("Book".into())));
    check(&mut rt, "Title");
    rt.update(|s, tx| {
        s.desk = Desk::default();
        s.status = "Changes saved.".into();
        s.announce_result("Changes saved.", true, false, tx);
        tx.focus(s.library_target(), true);
    });
    check(&mut rt, "Changes saved. Search books, authors, tags…");
    assert_eq!(rt.state.library_status_live(), LiveRegion::Off);
    rt.key(KeyEvent::from(Key::Tab));
    rt.frame(0.1);
    rt.update(|_, tx| tx.focus("search", true));
    check(&mut rt, "Search books, authors, tags…");
}

#[test]
fn metadata_results_wait_for_focus_and_skip_superseded_messages() {
    use rune::{Env, Runtime};
    let mut rt = Runtime::new(
        State::default(),
        crate::view::library,
        (1000., 700.),
        Env::new(false, 1.),
    );
    rt.set_key_platform(rune::KeyPlatform::Linux);
    rt.poll = Some(State::poll);
    rt.frame(0.);
    let saved = "Changes saved.";
    let error = "Title cannot be blank.";
    rt.update(|s, tx| {
        s.ready = true;
        s.status = saved.into();
        s.announce_result(saved, true, false, tx);
        tx.focus("search", true);
    });
    rt.frame(0.1);
    assert!(rt.take_announcements().is_empty());
    assert_eq!(rt.state.library_status_live(), LiveRegion::Off);
    for _ in 0..6 {
        rt.frame(0.1);
    }
    assert_eq!(
        rt.take_announcements(),
        [(saved.into(), LiveRegion::Polite)]
    );
    rt.update(|s, tx| {
        s.desk.open = true;
        s.desk.page = Page::Edit;
        s.desk.notice = error.into();
        s.announce_result(error, true, true, tx);
        s.desk_focus(tx);
    });
    for _ in 0..6 {
        rt.frame(0.1);
    }
    assert_eq!(
        rt.take_announcements(),
        [(error.into(), LiveRegion::Assertive)]
    );
    rt.update(|s, tx| {
        s.announce_result(error, true, true, tx);
        s.desk_back(tx);
    });
    for _ in 0..6 {
        rt.frame(0.1);
    }
    assert!(rt.take_announcements().is_empty());
}

/// Give one field the same value in several books.
pub fn set_field(
    db: &mut Catalog,
    ids: Vec<String>,
    field: &str,
    value: &str,
) -> Result<usize, Error> {
    let patch = Patch::from([(field.to_owned(), value.to_owned())]);
    let items: Vec<_> = ids.into_iter().map(|id| (id, patch.clone())).collect();
    let plan = db.plan_edits(&items)?;
    db.commit_edits(plan)
}

#[derive(Clone)]
pub enum CollectionAction {
    Add(Vec<String>),
    Remove(Vec<String>),
    Create(Vec<String>, CollectionStyle),
    Edit(String, CollectionStyle),
}

pub struct CollectionDialog {
    pub action: CollectionAction,
    pub picking: bool,
    pub name: TextEdit,
    pub error: String,
    pub saving: bool,
}

impl CollectionAction {
    pub fn finish(
        self,
        s: &mut State,
        tx: &mut Tx,
        name: String,
        result: Result<String, Error>,
        books: Result<Vec<crate::LibraryBook>, Error>,
        last: Option<Plan>,
    ) {
        let dialog = matches!(self, Self::Create(..) | Self::Edit(..));
        match &result {
            Ok(_) => {
                match self {
                    Self::Edit(old, _) => s.follow_rename(&old, &name),
                    // They left the view where they were selected.
                    Self::Remove(_) => s.marked.clear(),
                    _ => {}
                }
                if dialog {
                    s.collection_dialog = None;
                }
            }
            Err(e) => {
                if dialog && let Some(d) = &mut s.collection_dialog {
                    d.saving = false;
                    d.error = e.to_string();
                    tx.focus("collection-name", true);
                }
            }
        }
        s.edited(result, books, last, tx)
    }
    pub fn apply(&self, db: &mut Catalog, name: &str) -> Result<String, Error> {
        use hanni_desktop::catalog::organizer::fold;
        let key = fold(name);
        if key.is_empty()
            || name.contains(',')
            || name.chars().count() > 200
            || name.chars().any(char::is_control)
        {
            return Err(Error::Organization(
                "Enter one collection name, up to 200 characters, without commas.".into(),
            ));
        }
        let exists = |books: &[crate::LibraryBook]| {
            books
                .iter()
                .flat_map(|b| &b.details.collections)
                .any(|n| fold(n) == key)
        };
        let each = |ids: &[String], patch: Patch| -> Vec<_> {
            ids.iter().map(|id| (id.clone(), patch.clone())).collect()
        };
        let (items, message) = match self {
            Self::Add(ids) | Self::Create(ids, _) => {
                let existing = exists(&db.library_books()?);
                if matches!(self, Self::Create(..)) && existing {
                    return Err(Error::Organization(
                        "That collection already exists. Choose another name.".into(),
                    ));
                }
                if matches!(self, Self::Add(_)) && !existing {
                    return Err(Error::Organization(
                        "This collection no longer exists.".into(),
                    ));
                }
                let patch = Patch::from([("add_collections".into(), name.into())]);
                (each(ids, patch), format!("Added to {name}."))
            }
            Self::Remove(ids) => {
                let patch = Patch::from([("remove_collections".into(), name.into())]);
                (
                    each(ids, patch),
                    format!("Removed from {name}. Kept in All books."),
                )
            }
            Self::Edit(old, _) => {
                let old_key = fold(old);
                let books = db.library_books()?;
                if exists(&books) && key != old_key {
                    return Err(Error::Organization(
                        "That collection already exists. Choose another name.".into(),
                    ));
                }
                let mut items = Vec::new();
                for b in books {
                    let mut names = b.details.collections;
                    if let Some(entry) = names.iter_mut().find(|n| fold(n) == old_key) {
                        if old == name {
                            items.push((b.id, Patch::new()));
                            break;
                        }
                        *entry = name.to_owned();
                        items.push((
                            b.id,
                            Patch::from([("collections".into(), names.join(", "))]),
                        ));
                    }
                }
                (items, format!("Updated {name}."))
            }
        };
        let plan = match self {
            Self::Create(_, style) => {
                db.plan_collection(&items, name, name, Some(style.clone()))?
            }
            Self::Edit(old, style) => db.plan_collection(&items, old, name, Some(style.clone()))?,
            _ => db.plan_edits(&items)?,
        };
        db.commit_edits(plan)?;
        Ok(message)
    }
}
