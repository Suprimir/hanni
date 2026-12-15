mod thumbnail;
mod view;
mod worker;

use hanni_desktop::{catalog::LibraryBook, layout::key};
use rune::{AppSpec, Key, Pixels, TextEdit, Tx};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::mpsc,
};
use worker::Job;

#[derive(Default, PartialEq, Clone)]
enum Filter {
    #[default]
    All,
    Recent,
    Favorites,
    Author(String),
}
impl Filter {
    fn name(&self) -> &str {
        match self {
            Self::All => "All books",
            Self::Recent => "Recently added",
            Self::Favorites => "Favorites",
            Self::Author(a) => a,
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq)]
enum Sort {
    #[default]
    Title,
    Author,
    Added,
}

#[derive(Default)]
struct State {
    jobs: Option<mpsc::Sender<Job>>,
    ready: bool,
    status: String,
    books: Vec<LibraryBook>,
    visible: Vec<usize>,
    selected: Option<String>,
    search: TextEdit,
    edit: Option<TextEdit>,
    filter: Filter,
    order: Sort,
    reverse: bool,
    dark: bool,
    grid: bool,
    hide_details: bool,
    show_filters: bool,
    inspect: bool,
    compact: Cell<bool>,
    columns: Cell<usize>,
    years: HashMap<String, u16>,
    pending: RefCell<HashSet<String>>,
    covers: VecDeque<(String, Option<Pixels>)>,
    logo: Pixels,
}
impl State {
    fn send(&mut self, job: Job) {
        self.status = if self.jobs.as_ref().is_some_and(|j| j.send(job).is_ok()) {
            "Working…"
        } else {
            "Catalog unavailable"
        }
        .into();
    }
    fn loaded(&mut self, id: String, year: Option<u16>, image: Option<Pixels>) {
        self.pending.get_mut().remove(&id);
        if let Some(y) = year {
            self.years.insert(id.clone(), y);
        }
        self.covers.push_back((id, image));
        if self.covers.len() > 96 {
            self.covers.pop_front();
        }
    }
    fn cover(&self, id: &str) -> Option<&Pixels> {
        if let Some((_, im)) = self.covers.iter().find(|(k, _)| k == id) {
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
    fn refresh(&mut self) {
        let q = key(self.search.text.trim());
        let books = &self.books;
        let mut ids: Vec<_> = (0..books.len())
            .filter(|&i| match &self.filter {
                Filter::Author(a) => books[i].author == *a,
                Filter::Favorites => books[i].favorite,
                _ => true,
            })
            .collect();
        if self.filter == Filter::Recent {
            ids.sort_by_key(|&i| std::cmp::Reverse(books[i].added_at));
            ids.truncate(20);
        }
        if !q.is_empty() {
            ids.retain(|&i| key(&books[i].title).contains(&q) || key(&books[i].author).contains(&q))
        }
        match self.order {
            Sort::Title => ids.sort_unstable(),
            Sort::Author => ids.sort_by_cached_key(|&i| key(&books[i].author)),
            Sort::Added => ids.sort_by_key(|&i| std::cmp::Reverse(books[i].added_at)),
        }
        if self.reverse {
            ids.reverse()
        }
        self.visible = ids;
        if self.current().is_none() {
            self.selected = self.visible.first().map(|&i| books[i].id.clone());
            self.edit = None;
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
        self.edit = None;
        self.selected = Some(id);
        self.inspect = self.compact.get();
        if self.inspect {
            tx.instant();
            tx.focus("back", true)
        }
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
        let next = i.saturating_add_signed(delta).min(self.visible.len() - 1);
        let id = self.books[self.visible[next]].id.clone();
        self.selected = Some(id.clone());
        tx.scroll_center_unless_visible_in("books", id.clone());
        tx.focus(id, true);
    }
    fn save(&mut self) {
        if let (Some(id), Some(edit)) = (&self.selected, &self.edit) {
            let title = edit.text.trim();
            if title.is_empty() {
                self.status = "Enter a title".into();
                return;
            }
            self.send(Job::Rename(id.clone(), title.into()));
            self.edit = None;
        }
    }
}

fn init() -> State {
    let logo = image::load_from_memory(include_bytes!("../assets/hanni.png"))
        .expect("embedded icon")
        .into_rgba8();
    State {
        logo: Pixels::from_rgba(logo.width(), logo.height(), logo.into_raw()),
        status: "Opening library…".into(),
        ..State::default()
    }
}

fn main() {
    let root = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::home_dir()
                .expect("Home directory unavailable")
                .join("Hanni Library")
        });
    let app = rune::App::new(AppSpec {
        on_key: Some(|s: &mut State, e, tx| {
            if e.is_command('f') {
                s.inspect = false;
                s.show_filters = false;
                tx.focus("search", true);
                return true;
            }
            match e.key {
                Key::Escape => {
                    tx.instant();
                    s.edit = None;
                    s.inspect = false;
                    s.show_filters = false;
                    s.navigate(0, tx);
                }
                Key::Down | Key::Up
                    if !(s.inspect && s.compact.get()) && !s.show_filters && s.edit.is_none() =>
                {
                    let step = s.columns.get().max(1) as isize;
                    s.navigate(if e.key == Key::Down { step } else { -step }, tx)
                }
                _ => return false,
            }
            true
        }),
        ..AppSpec::new("Hanni", (1280., 820.), init, view::library)
    });
    let ui = app.handle();
    app.on_ready(move |_| {
        let (send, recv) = mpsc::channel();
        ui.update(move |s, _| s.jobs = Some(send));
        let handle = ui.clone();
        let path = root.clone();
        std::thread::spawn(move || worker::run(path, recv, handle));
    })
    .run()
}
