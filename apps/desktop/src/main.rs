#![cfg_attr(windows, windows_subsystem = "windows")]

mod appearance;
mod dictionary;
mod flow;
mod home;
#[cfg(any(target_os = "linux", windows))]
mod kindle;
mod links;
mod motion;
mod organize;
mod publisher;
mod reader;
mod studio;
mod thumbnail;
mod tools;
#[cfg(any(target_os = "linux", windows))]
mod usb;
mod view;
mod worker;

use hanni_desktop::catalog::{Destination, ImportPlan};
use hanni_desktop::{catalog::LibraryBook, layout::key};
use rune::{AppSpec, Key, Pixels, TextEdit, Tx};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::mpsc,
};
use worker::Job;

use hanni_desktop::catalog::conversion::{Preview, Settings};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use hanni_desktop::catalog::export::{Receipt, suggested_name};

struct Export {
    chosen: Option<(String, String, u64)>,
    book: LibraryBook,
    use_generated: bool,
    folder: Option<Destination>,
    drives: Vec<Destination>,
    pending: bool,
    unmounted: bool,
    name: TextEdit,
    cancel: Option<Arc<AtomicBool>>,
    percent: u8,
    error: String,
    receipt: Option<Receipt>,
}

impl Export {
    fn select(&mut self, dest: Destination, tx: &mut Tx) {
        self.error.clear();
        self.folder = Some(dest);
        self.drives.clear();
        tx.focus("export-name", true);
        tx.instant();
    }
}

impl State {
    fn start_export(&mut self, tx: &mut Tx) {
        let Some(book) = self.current().cloned() else {
            return;
        };
        let name = TextEdit::new(suggested_name(&book.title));
        self.export = Some(Export {
            chosen: None,
            use_generated: book.generated.is_some() && book.output_format() == "epub",
            book,
            name,
            folder: None,
            drives: Vec::new(),
            pending: false,
            unmounted: false,
            cancel: None,
            percent: 0,
            error: String::new(),
            receipt: None,
        });
        tx.focus("folder", true);
        tx.instant()
    }

    fn copy_export(&mut self, tx: &mut Tx) {
        let Some(e) = self.export.as_mut() else {
            return;
        };
        if e.pending || e.cancel.is_some() || e.receipt.is_some() {
            return;
        }
        let Some(folder) = e.folder.clone() else {
            tx.focus("folder", true);
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        e.cancel = Some(cancel.clone());
        e.percent = 0;
        e.error.clear();
        let asset = if let Some((id, _, _)) = &e.chosen {
            Some(id.clone())
        } else if e.use_generated {
            e.book.generated.clone()
        } else {
            None
        };
        let job = Job::Export(
            e.book.id.clone(),
            asset,
            folder,
            e.name.text.clone(),
            cancel,
        );
        self.send(job);
        tx.focus("stop-export", true);
        tx.announce("Copying and verifying", rune::LiveRegion::Polite);
        tx.instant()
    }

    fn close_export(&mut self, tx: &mut Tx) {
        if self.export.as_ref().is_some_and(|e| e.pending) {
            return;
        }
        if let Some(flag) = self.export.as_ref().and_then(|e| e.cancel.as_ref()) {
            flag.store(true, Ordering::Relaxed);
            tx.announce("Cancelling export", rune::LiveRegion::Polite)
        } else {
            self.export = None;
            self.status.clear();
            tx.focus("book-more", true);
        }
        tx.instant()
    }
}

struct Conversion {
    id: String,
    preview: Preview,
    settings: Settings,
    cancel: Option<Arc<AtomicBool>>,
}
impl State {
    fn cancel_conversion(&mut self, tx: &mut Tx) {
        if let Some(flag) = self.conversion.as_ref().and_then(|c| c.cancel.as_ref()) {
            flag.store(true, Ordering::Relaxed);
            tx.announce("Cancelling conversion", rune::LiveRegion::Polite)
        } else {
            self.conversion = None;
            self.status = "Conversion cancelled".into();
            tx.focus("book-more", true);
            tx.announce(self.status.clone(), rune::LiveRegion::Polite);
        }
        tx.instant()
    }
    fn convert(&mut self, tx: &mut Tx) {
        if let Some(c) = self.conversion.as_mut()
            && c.cancel.is_none()
        {
            let flag = Arc::new(AtomicBool::new(false));
            c.cancel = Some(flag.clone());
            let azw3 = c.preview.azw3;
            let job = Job::Convert(c.id.clone(), c.settings, flag);
            self.send(job);
            tx.focus("cancel-conversion", true);
            tx.announce(
                if azw3 {
                    "Creating AZW3"
                } else {
                    "Creating EPUB"
                },
                rune::LiveRegion::Polite,
            );
            tx.instant()
        }
    }
}
enum Review {
    Checking,
    Ready(Box<ImportPlan>),
    Failed(String),
    Copying,
}

#[derive(Default)]
struct Batch {
    files: VecDeque<PathBuf>,
    review: Option<Review>,
    added: usize,
    skipped: usize,
}
impl State {
    fn begin(&mut self, files: Vec<PathBuf>, tx: &mut Tx) {
        if files.is_empty() || !self.ready {
            return;
        }
        self.batch = Batch {
            files: files.into(),
            ..Batch::default()
        };
        self.inspect = false;
        self.show_filters = false;
        self.next_file(tx)
    }
    fn next_file(&mut self, tx: &mut Tx) {
        tx.instant();
        if let Some(path) = self.batch.files.front() {
            self.batch.review = Some(Review::Checking);
            tx.announce("Checking book", rune::LiveRegion::Polite);
            self.send(Job::Preview(path.clone()));
        } else {
            self.finish_batch(tx);
        }
    }
    fn finish_batch(&mut self, tx: &mut Tx) {
        let batch = std::mem::take(&mut self.batch);
        self.status = format!(
            "Added {} · Skipped {} · Cancelled {}",
            batch.added,
            batch.skipped,
            batch.files.len()
        );
        tx.instant();
        tx.announce(self.status.clone(), rune::LiveRegion::Polite);
        tx.focus("add", true);
    }
    fn skip(&mut self, tx: &mut Tx) {
        self.batch.skipped += 1;
        self.batch.files.pop_front();
        self.next_file(tx);
    }
    fn confirm(&mut self, tx: &mut Tx) {
        if let Some(Review::Ready(plan)) = self.batch.review.take() {
            self.batch.review = Some(Review::Copying);
            tx.instant();
            tx.announce("Copying and verifying book", rune::LiveRegion::Polite);
            self.send(Job::Commit(plan));
        }
    }
}

#[derive(Default, PartialEq, Clone)]
enum Filter {
    #[default]
    All,
    Reading,
    Recent,
    Favorites,
    Author(String),
    Series(String),
    Tag(String),
    Collection(String),
}
impl Filter {
    fn name(&self) -> &str {
        match self {
            Self::All => "All books",
            Self::Reading => "Reading",
            Self::Recent => "Recently added",
            Self::Favorites => "Favorites",
            Self::Author(a) | Self::Series(a) | Self::Tag(a) | Self::Collection(a) => a,
        }
    }
    fn has(&self, b: &LibraryBook) -> bool {
        use hanni_desktop::catalog::organizer::fold;
        let among = |list: &[String], name: &str| {
            let name = fold(name);
            list.iter().any(|v| fold(v) == name)
        };
        match self {
            Self::All | Self::Recent => true,
            Self::Reading => b.details.status == "reading",
            Self::Favorites => b.favorite,
            Self::Author(a) => b.author == *a,
            Self::Series(name) => fold(&b.details.series) == fold(name),
            Self::Tag(name) => among(&b.details.tags, name),
            Self::Collection(name) => among(&b.details.collections, name),
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Sort {
    #[default]
    Title,
    Author,
    Added,
    Opened,
    Series,
    Year,
    Rating,
    Size,
}

#[derive(Default)]
struct State {
    addons: view::addons::Manager,
    desk: organize::Desk,
    shelves: Vec<(String, String)>,
    profiles:
        std::collections::BTreeMap<String, hanni_desktop::catalog::organizer::CollectionProfile>,
    collections: Vec<(String, usize)>,
    studio: studio::Studio,
    jobs: Option<mpsc::Sender<Job>>,
    ready: bool,
    root: PathBuf,
    startup_error: bool,
    checking: bool,
    reading_busy: bool,
    book_menu: rune_kit::MenuState,
    book_context: rune_kit::MenuState,
    collection_context: rune_kit::MenuState,
    /// What the sidebar's menu is about: its element, its kind and its name.
    label_target: (String, &'static str, String),
    collection_dialog: Option<organize::CollectionDialog>,
    removal: Option<view::removal::Removal>,
    context_point: (f32, f32),
    conversion_menu: rune_kit::MenuState,
    format_picker: rune_kit::SelectState,
    reader: Option<reader::Reader>,
    show_check: bool,
    issues: Vec<String>,
    damaged: Vec<(String, Option<String>, String)>,
    /// The last check could not finish, and `status` says why.
    check_failed: bool,
    batch: Batch,
    conversion: Option<Conversion>,
    export: Option<Export>,
    #[cfg(any(target_os = "linux", windows))]
    kindle: Option<kindle::Transfer>,
    #[cfg(any(target_os = "linux", windows))]
    device: kindle::device::Panel,
    status: String,
    /// The last saved edit, with the message that offers to undo it.
    undo: Option<(String, hanni_desktop::catalog::organizer::Plan)>,
    books: Vec<LibraryBook>,
    visible: Vec<usize>,
    selected: Option<String>,
    /// Books chosen to act on together. While there are any, a click adds or takes out a book.
    marked: HashSet<String>,
    /// The last book that was clicked, where a Shift+click starts.
    anchor: Option<String>,
    search: TextEdit,
    reduce_motion: bool,
    filter: Filter,
    order: Sort,
    reverse: bool,
    appearance: appearance::Appearance,
    home: home::Home,
    sort_menu: rune_kit::MenuState,
    grid: bool,
    hide_details: bool,
    show_filters: bool,
    inspect: bool,
    pending_details: Option<(String, f64)>,
    compact: Cell<bool>,
    /// Width the macOS window buttons take of the header, 0 elsewhere and in full screen.
    window_buttons: Cell<f32>,
    columns: Cell<usize>,
    years: HashMap<String, u16>,
    pending: RefCell<HashSet<String>>,
    covers: VecDeque<(String, Option<Pixels>, bool)>,
    logo: Pixels,
}
impl State {
    fn check(&mut self, tx: &mut Tx) {
        self.show_check = true;
        self.checking = true;
        self.check_failed = false;
        self.send(Job::Check);
        self.status = "Checking your books…".into();
        tx.instant();
        tx.focus("back", true);
    }
    /// The result of a check in one sentence.
    fn check_result(&self) -> String {
        let attention = self.damaged.len() + self.issues.len();
        match attention {
            0 => "Everything is in order".into(),
            1 => "1 file needs your attention".into(),
            n => format!("{n} files need your attention"),
        }
    }
    fn close_check(&mut self, tx: &mut Tx) {
        self.show_check = false;
        tx.instant();
        tx.focus("search", true)
    }
    fn count_label(&self) -> String {
        match self.visible.len() {
            1 => "1 book".into(),
            n => format!("{n} books"),
        }
    }
    fn send(&mut self, job: Job) {
        self.status = if self.jobs.as_ref().is_some_and(|j| j.send(job).is_ok()) {
            "Working…"
        } else {
            self.batch = Batch::default();
            "Catalog unavailable"
        }
        .into();
    }
    fn loaded(&mut self, id: String, year: Option<u16>, image: Option<Pixels>, custom: bool) {
        self.pending.get_mut().remove(&id);
        if let Some(y) = year {
            self.years.insert(id.clone(), y);
        }
        self.covers.push_back((id, image, custom));
        if self.covers.len() > 96 {
            self.covers.pop_front();
        }
    }
    fn cover(&self, id: &str) -> Option<&Pixels> {
        if let Some((_, im, _)) = self.covers.iter().find(|(k, ..)| k == id) {
            return im.as_ref();
        }
        let mut pending = self.pending.borrow_mut();
        if pending.len() < 24
            && pending.insert(id.into())
            && let Some(j) = &self.jobs
        {
            let _ = j.send(Job::Cover(id.into()));
        }
        None
    }
    fn replace_books(&mut self, books: Vec<LibraryBook>) {
        let mut labels = std::collections::BTreeMap::new();
        for b in &books {
            for name in &b.details.collections {
                labels
                    .entry(hanni_desktop::catalog::organizer::fold(name))
                    .or_insert_with(|| (name.clone(), 0))
                    .1 += 1;
            }
        }
        if let Filter::Collection(name) = &self.filter {
            if let Some((current, _)) = labels.get(&hanni_desktop::catalog::organizer::fold(name)) {
                self.filter = Filter::Collection(current.clone());
            } else {
                self.filter = Filter::All;
                self.search = TextEdit::default();
            }
        }
        let gone = match &self.filter {
            f @ (Filter::Author(_) | Filter::Series(_) | Filter::Tag(_)) => {
                !books.iter().any(|b| f.has(b))
            }
            _ => false,
        };
        if gone {
            self.filter = Filter::All;
        }
        self.collections = labels.into_values().collect();
        self.marked.retain(|id| books.iter().any(|b| b.id == *id));
        self.books = books;
    }
    fn refresh(&mut self) {
        use hanni_desktop::catalog::organizer::Query;
        let q = Query::new(&self.search.text);
        let books = &self.books;
        let mut ids: Vec<_> = (0..books.len())
            .filter(|&i| self.filter.has(&books[i]))
            .collect();
        if self.filter == Filter::Recent {
            ids.sort_by_key(|&i| std::cmp::Reverse(books[i].added_at));
            ids.truncate(20);
        }
        ids.retain(|&i| q.matches(&books[i]));
        match self.order {
            Sort::Title => ids.sort_unstable(),
            Sort::Series => ids.sort_by_cached_key(|&i| {
                let d = &books[i].details;
                (
                    d.series.is_empty(),
                    key(&d.series),
                    d.volume.parse::<f64>().unwrap_or_default().to_bits(),
                )
            }),
            Sort::Year => ids.sort_by_key(|&i| std::cmp::Reverse(&books[i].details.year)),
            Sort::Size => ids.sort_by_key(|&i| std::cmp::Reverse(books[i].source_size)),
            Sort::Rating => ids.sort_by_key(|&i| std::cmp::Reverse(&books[i].details.rating)),
            Sort::Author => ids.sort_by_cached_key(|&i| key(&books[i].author)),
            Sort::Opened => ids.sort_by_key(|&i| std::cmp::Reverse(books[i].opened_at)),
            Sort::Added => ids.sort_by_key(|&i| std::cmp::Reverse(books[i].added_at)),
        }
        if self.reverse {
            ids.reverse()
        }
        self.visible = ids;
        if self.current().is_none() {
            self.selected = self.visible.first().map(|&i| books[i].id.clone());
            self.inspect = false;
        }
    }
    fn current(&self) -> Option<&LibraryBook> {
        let id = self.selected.as_ref()?;
        self.visible
            .iter()
            .map(|&i| &self.books[i])
            .find(|b| b.id == *id)
    }
    fn reset(&mut self, tx: &mut Tx) {
        self.refresh();
        tx.scroll_to("books", 0., 0.);
    }
    fn pick(&mut self, id: String, tx: &mut Tx) {
        let mods = tx.mods();
        if mods.shift {
            return self.mark_through(id, tx);
        }
        if mods.cmd || !self.marked.is_empty() {
            return self.mark_another(id, tx);
        }
        self.selected = Some(id.clone());
        self.anchor = Some(id.clone());
        self.pending_details = None;
        self.inspect = false;
        if self.compact.get() {
            // Opening details replaces the row. Keep it available for a second click.
            if tx.press_clicks() > 0 && !tx.touch_tap() {
                let due = tx.clock() + tx.double_click_interval();
                self.pending_details = Some((id, due));
                tx.wake_at(due);
            } else {
                self.show_details(tx);
            }
        }
    }
    fn show_details(&mut self, tx: &mut Tx) {
        self.inspect = true;
        tx.instant();
        tx.focus("back", true);
    }
    fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let outlines = self.poll_outlines(now, tx);
        let motion = self.poll_motion(now, tx);
        self.poll_details(now, tx) || outlines || motion
    }
    fn poll_details(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some((id, due)) = &self.pending_details else {
            return false;
        };
        if !self.compact.get()
            || self.selected.as_ref() != Some(id)
            || tx.focused() != Some(id.as_str())
            || self.reading_busy
            || self.reader.is_some()
        {
            self.pending_details = None;
            return false;
        }
        if now < *due {
            return false;
        }
        self.pending_details = None;
        self.show_details(tx);
        true
    }
    fn navigate(&mut self, delta: isize, tx: &mut Tx) {
        if self.visible.is_empty() {
            return;
        }
        let i = self
            .visible
            .iter()
            .position(|&i| Some(&self.books[i].id) == self.selected.as_ref())
            .unwrap_or_default();
        self.navigate_from(i, delta, tx);
    }
    fn navigate_from(&mut self, i: usize, delta: isize, tx: &mut Tx) {
        let next = i.saturating_add_signed(delta).min(self.visible.len() - 1);
        let id = self.books[self.visible[next]].id.clone();
        self.selected = Some(id.clone());
        tx.scroll_center_unless_visible_in("books", id.clone());
        tx.focus(id, true);
    }
}

fn init(appearance: appearance::Appearance) -> State {
    let logo = image::load_from_memory(include_bytes!("../assets/hanni.png"))
        .expect("embedded icon")
        .into_rgba8();
    let mut s = State {
        logo: Pixels::from_rgba(logo.width(), logo.height(), logo.into_raw()),
        status: "Opening library…".into(),
        reduce_motion: std::env::var("HANNI_REDUCE_MOTION").as_deref() == Ok("1"),
        ..State::default()
    };
    s.start_home(appearance);
    s
}

/// A shortcut as this system writes it: `Ctrl F` is `⌘F` on macOS.
fn keys(text: &str) -> String {
    if cfg!(target_os = "macos") {
        mac_keys(text)
    } else {
        text.into()
    }
}
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn mac_keys(text: &str) -> String {
    text.replace("F11", "⌃⌘F")
        .replace("Hold Ctrl ", "Hold ⌘ ")
        .replace("Ctrl click", "⌘-click")
        .replace("Ctrl+drag", "⌘-drag")
        .replace("Ctrl+", "⌘")
        .replace("Ctrl ", "⌘")
}
#[test]
fn mac_shortcuts_use_the_command_key() {
    for (text, mac) in [
        (
            "Full screen · F11, Escape to exit",
            "Full screen · ⌃⌘F, Escape to exit",
        ),
        ("Find in book · Ctrl F", "Find in book · ⌘F"),
        ("Ctrl+G", "⌘G"),
        ("Use Ctrl + / − to zoom", "Use ⌘+ / − to zoom"),
        ("Hold Ctrl and drag", "Hold ⌘ and drag"),
        (
            "act on all of them · Ctrl click",
            "act on all of them · ⌘-click",
        ),
        ("Ctrl+drag to mark an area.", "⌘-drag to mark an area."),
        (
            "Return to where you were · Backspace",
            "Return to where you were · Backspace",
        ),
    ] {
        assert_eq!(mac_keys(text), mac);
    }
}

#[cfg(any(target_os = "macos", test))]
fn full_screen_menu() -> rune::MenuItem<State> {
    // AppKit handles this equivalent before the reader sees Command-F.
    rune::MenuItem::new("Enter Full Screen", |s: &mut State, tx| {
        if s.layout_mut().is_some() {
            s.full_reading(tx);
        } else {
            tx.toggle_full_screen();
        }
    })
    .menu("Window")
    .after("performZoom:")
    .key_equivalent("ctrl+cmd+f".parse().unwrap())
}

fn app_id() -> &'static str {
    include_str!("../app-id").trim()
}

fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--version")
    {
        println!("Hanni {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--help" || arg == "-h")
    {
        println!(
            "Usage: hanni-desktop [LIBRARY [BOOK.epub|BOOK.pdf|BOOK.cbz|BOOK.cbr|BOOK.mobi|BOOK.azw3|BOOK.fb2|BOOK.fb2.zip|BOOK.kepub|BOOK.kepub.epub|BOOK.html|BOOK.htm|BOOK.rtf|BOOK.docx|BOOK.txt ...]]\nDefault library: ~/Hanni Library\nSet HANNI_REDUCE_MOTION=1 to reduce motion."
        );
        return;
    }
    let root = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::home_dir()
                .expect("Home directory unavailable")
                .join("Hanni Library")
        });
    rune::set_app_id(app_id());
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

        // Match the icon group in hanni.rc before Rune creates the first window.
        rune::set_app_icon_resource(1);
        let id: Vec<u16> = app_id().encode_utf16().chain([0]).collect();
        // SAFETY: id is NUL-terminated UTF-16 and stays alive throughout the call.
        let result = unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
        if result < 0 {
            eprintln!("Could not set Hanni's Windows AppUserModelID: {result:#010x}");
        }
    }
    let appearance = appearance::Appearance::load();
    let app = AppSpec {
        poll: Some(State::poll),
        on_key: Some(|s: &mut State, e, tx| {
            if s.book_menu.is_open()
                || s.book_context.is_open()
                || s.collection_context.is_open()
                || s.collection_dialog.is_some()
                || s.removal.is_some()
                || s.conversion_menu.is_open()
                || s.sort_menu.is_open()
                || s.studio.outputs.is_open()
            {
                return false;
            }
            if s.addons.open {
                if e.key == Key::Escape {
                    s.close_addons(tx);
                    return true;
                }
                return false;
            }
            if s.reading_busy {
                return true;
            }
            if s.reader.is_some() {
                return s.reading_key(&e.key, tx);
            }
            #[cfg(any(target_os = "linux", windows))]
            if s.device.open {
                if e.key == Key::Escape {
                    s.close_device(tx);
                    return true;
                }
                return false;
            }
            #[cfg(any(target_os = "linux", windows))]
            if s.kindle.is_some() {
                if e.key == Key::Escape {
                    s.close_kindle(tx);
                    return true;
                }
                return false;
            }
            if s.show_check {
                if e.key == Key::Escape {
                    s.close_check(tx);
                    return true;
                }
                return false;
            }
            if s.desk.open {
                if e.key == Key::Escape {
                    s.desk_back(tx);
                    return true;
                }
                return false;
            }
            if s.studio.open {
                if e.key == Key::Escape {
                    if s.studio.page == studio::Page::Start
                        && (s.studio.advanced || s.studio.inspector)
                        && s.studio.busy.is_none()
                    {
                        s.close_settings(tx);
                    } else {
                        s.studio_back(tx);
                    }
                    return true;
                }
                return false;
            }
            if s.conversion.is_some() {
                if e.key == Key::Escape {
                    s.cancel_conversion(tx);
                    return true;
                }
                return false;
            }
            if s.export.is_some() {
                if e.key == Key::Escape {
                    s.close_export(tx);
                    return true;
                }
                return false;
            }
            if !s.ready {
                return false;
            }
            if let Some(stage) = &s.batch.review {
                if e.key == Key::Escape && matches!(stage, Review::Ready(_) | Review::Failed(_)) {
                    s.finish_batch(tx);
                    return true;
                }
                return false;
            }
            #[cfg(any(target_os = "linux", windows))]
            if e.is_command('k') {
                s.open_batch(tx);
                return true;
            }
            if e.is_command('o') {
                s.organize(tx);
                return true;
            }
            if e.is_command('g') {
                if s.marked.is_empty() {
                    s.start_studio(tx);
                } else {
                    s.convert_marked(tx);
                }
                return true;
            }
            if e.is_command('a') {
                s.mark_all(tx);
                return true;
            }
            if e.is_command('r') {
                s.start_reading(tx);
                return true;
            }
            if e.is_command('f') {
                s.inspect = false;
                s.show_filters = false;
                tx.focus("search", true);
                return true;
            }
            match e.key {
                Key::Escape => {
                    tx.instant();
                    if !s.marked.is_empty() {
                        s.clear_marks(tx);
                    }
                    s.pending_details = None;
                    s.inspect = false;
                    s.show_filters = false;
                    s.navigate(0, tx);
                }
                Key::Down | Key::Up if !(s.inspect && s.compact.get()) && !s.show_filters => {
                    let step = s.columns.get().max(1) as isize;
                    s.navigate(if e.key == Key::Down { step } else { -step }, tx)
                }
                _ => return false,
            }
            true
        }),
        ..AppSpec::without_init("Hanni", (1280., 820.), view::library)
    }
    .with_init(move || init(appearance))
    .color_scheme(appearance.scheme());
    // Hanni's own header holds the window buttons.
    #[cfg(target_os = "macos")]
    let app = app
        .titlebar(rune::Titlebar::new(view::TITLEBAR))
        .menu_item(full_screen_menu());
    let ui = app.handle();
    app.on_ready(move |_| {
        #[cfg(any(target_os = "linux", windows))]
        {
            let monitor = ui.clone();
            std::thread::spawn(move || usb::watch(monitor));
        }
        let (send, recv) = mpsc::channel();
        ui.update(move |s, _| s.jobs = Some(send));
        let handle = ui.clone();
        let path = root.clone();
        std::thread::spawn(move || worker::run(path, recv, handle));
    })
    .run()
}
