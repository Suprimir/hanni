//! Conversion workspace. The catalog worker owns all disk and decoder work.
use crate::{Job, State};
use hanni_desktop::catalog::{
    Catalog,
    advanced::{Prepared, Request, targets},
    formats::Asset,
    queue::Task,
};
use rune::{AppHandle, LiveRegion, TextEdit, Tx};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub enum Page {
    #[default]
    Start,
    Formats,
    Profiles,
    Settings,

    Preview,
    Batch,
    Queue,
    Rules,
    Confirm,
}
type Flag = Arc<AtomicBool>;
#[derive(Default)]
pub struct Studio {
    pub open: bool,
    pub page: Page,
    pub category: usize,
    pub source: Option<String>,
    pub target: String,
    pub assets: Vec<Asset>,
    pub history: Vec<Value>,
    pub seconds: f64,
    pub options: Value,
    pub fields: HashMap<String, TextEdit>,
    pub name: TextEdit,
    pub profiles: Vec<(String, Value)>,
    pub rules: Vec<(String, String, Value)>,
    pub preview: Option<Box<Prepared>>,
    pub preview_page: usize,
    pub proof: [Option<(rune::Pixels, usize)>; 2],
    pub visual: bool,
    pub jobs: Vec<Task>,
    pub queue_only: bool,
    // Keep completed items in the denominator until this run ends.
    run: HashSet<String>,
    remaining: usize,
    pub paused: bool,
    pub batch: HashSet<String>,
    pub note: String,
    pub busy: Option<Flag>,
    pub active: Option<(String, Flag)>,
    pub confirm: Option<String>,
    pub offset: usize,
    pub chapter_input: TextEdit,
    pub chapter_name: TextEdit,
}
impl Studio {
    fn update_jobs(&mut self, jobs: Vec<Task>) {
        self.remaining = 0;
        self.paused = true;
        for job in &jobs {
            if matches!(job.state.as_str(), "pending" | "running" | "paused") {
                self.remaining += 1;
                self.paused &= job.state == "paused";
                if !self.run.contains(&job.id) {
                    self.run.insert(job.id.clone());
                }
            }
        }
        if self.remaining == 0 {
            self.run.clear();
        }
        self.jobs = jobs;
    }

    pub fn run_progress(&self) -> (usize, usize) {
        (self.run.len() - self.remaining, self.run.len())
    }
}

pub enum Work {
    Refresh,
    Preview(Request, Flag),
    Publish(Box<Prepared>, Flag),
    Render(Box<Prepared>, usize, Flag),
    Remove(String, String),
    Profile(String, Value),
    Rule(String, String, Value),
    Enqueue(Vec<Request>),
    Control(Option<String>, String),
    Pump,
}
impl State {
    pub fn start_studio(&mut self, tx: &mut Tx) {
        let Some(b) = self.current() else { return };
        let target = targets(&b.format)
            .first()
            .copied()
            .unwrap_or("epub")
            .to_owned();
        self.studio = Studio {
            open: true,
            target,
            options: json!({}),
            active: self.studio.active.take(),
            jobs: std::mem::take(&mut self.studio.jobs),
            run: std::mem::take(&mut self.studio.run),
            remaining: self.studio.remaining,
            paused: self.studio.paused,
            ..Default::default()
        };
        self.studio_send(Work::Refresh);
        self.studio_page(Page::Start, tx);
    }
    pub fn open_queue(&mut self, tx: &mut Tx) {
        self.studio.open = true;
        self.studio.queue_only = true;
        self.studio.note.clear();
        self.studio_send(Work::Refresh);
        self.studio_page(Page::Queue, tx);
    }
    pub fn studio_page(&mut self, page: Page, tx: &mut Tx) {
        self.studio.page = page;
        self.studio.offset = 0;
        tx.scroll_to("studio-scroll", 0., 0.);
        tx.focus(
            match page {
                Page::Start => "studio-preview",
                Page::Preview => "studio-save",
                _ => "studio-back",
            },
            true,
        );
        tx.instant();
    }
    pub fn studio_back(&mut self, tx: &mut Tx) {
        if let Some(cancel) = &self.studio.busy {
            cancel.store(true, Ordering::Relaxed);
            self.studio.note = "Cancelling…".into();
        } else if self.studio.queue_only || self.studio.page == Page::Start {
            self.studio.open = false;
            self.studio.preview = None;
            self.status.clear();
            tx.focus(
                if self.studio.queue_only {
                    "queue"
                } else {
                    "book-more"
                },
                true,
            );
        } else {
            self.studio.preview = None;
            self.studio.note.clear();
            self.studio_page(
                if self.studio.page == Page::Confirm {
                    Page::Formats
                } else {
                    Page::Start
                },
                tx,
            );
        }
        tx.instant();
    }
    pub fn studio_send(&mut self, work: Work) {
        if let Some(j) = &self.jobs {
            let _ = j.send(Job::Studio(work));
        }
    }
    pub fn studio_from(&self) -> &str {
        self.studio
            .assets
            .iter()
            .find(|a| Some(&a.id) == self.studio.source.as_ref())
            .map(|a| a.format.as_str())
            .or_else(|| self.current().map(|b| b.format.as_str()))
            .unwrap_or("")
    }
    pub fn studio_control(&mut self, id: Option<String>, action: &str) {
        if matches!(action, "cancel" | "pause")
            && let Some((active, flag)) = &self.studio.active
            && id.as_ref().is_none_or(|v| v == active)
        {
            flag.store(true, Ordering::Relaxed);
        }
        self.studio_send(Work::Control(id, action.to_owned()));
    }
    pub fn studio_preview(&mut self, tx: &mut Tx) {
        let Some(book) = self.selected.clone() else {
            return;
        };
        let flag = Flag::default();
        self.studio.busy = Some(flag.clone());
        let req = Request {
            book,
            source: self.studio.source.clone(),
            target: self.studio.target.clone(),
            options: self.studio_settings(),
        };
        self.studio_send(Work::Preview(req, flag));
        self.studio.note = "Preparing and checking your preview…".into();
        tx.focus("studio-back", true);
        tx.instant();
    }
    pub fn studio_render(&mut self, index: usize, tx: &mut Tx) {
        if let Some(p) = self.studio.preview.take() {
            let flag = Flag::default();
            self.studio.busy = Some(flag.clone());
            self.studio.note = "Rendering comparison…".into();
            self.studio_send(Work::Render(p, index, flag));
            tx.instant();
        }
    }
    pub fn studio_save(&mut self, tx: &mut Tx) {
        if let Some(prepared) = self.studio.preview.take() {
            let flag = Flag::default();
            self.studio.busy = Some(flag.clone());
            self.studio.note = "Saving verified copy…".into();
            self.studio_send(Work::Publish(prepared, flag));
            tx.instant();
        }
    }
}

pub fn execute(db: &mut Catalog, work: Work, ui: &AppHandle<State>) {
    if let Work::Pump = work {
        pump(db, ui);
        return;
    }
    if let Work::Render(prepared, index, flag) = work {
        let pair = [true, false].map(|source| {
            if flag.load(Ordering::Relaxed) {
                return None;
            }
            prepared
                .render(source, index, 450, 600)
                .map(|(rgba, n)| (rune::Pixels::from_rgba(450, 600, rgba), n))
        });
        ui.update(move |s, tx| {
            let c = &mut s.studio;
            c.busy = None;
            c.preview = Some(prepared);
            c.visual = pair.iter().any(Option::is_some) && !flag.load(Ordering::Relaxed);
            c.preview_page = if c.visual { index } else { 0 };
            c.proof = pair;
            c.note = if c.visual {
                "Page comparison · pagination may differ"
            } else {
                "Showing text comparison"
            }
            .into();
            tx.focus("studio-save", true);
            tx.instant();
        });
        return;
    }
    let mut preview = None;
    let mut selected = None;
    let mut page = None;
    let mut pump_next = false;
    let mut update_books = false;
    let completed = matches!(work, Work::Preview(..) | Work::Publish(..));
    let result = (|| -> Result<String, hanni_desktop::catalog::Error> {
        Ok(match work {
            Work::Refresh => String::new(),
            Work::Preview(req, flag) => {
                preview = Some(Box::new(db.prepare(&req, &flag)?));
                page = Some(Page::Preview);
                "Preview ready".into()
            }
            Work::Publish(prepared, flag) => {
                selected = Some(db.publish(*prepared, &flag)?);
                page = Some(Page::Formats);
                update_books = true;
                "Copy saved. The original is unchanged.".into()
            }
            Work::Remove(book, asset) => {
                db.remove_format(&book, &asset)?;
                update_books = true;
                page = Some(Page::Formats);
                "Converted copy removed".into()
            }
            Work::Rule(from, to, opt) => {
                db.set_rule(&from, &to, &opt)?;
                if to.is_empty() {
                    "Rule disabled"
                } else {
                    "Rule saved for future imports"
                }
                .into()
            }
            Work::Profile(name, opt) => {
                db.save_profile(&name, &opt)?;
                "Profile saved".into()
            }
            Work::Enqueue(items) => {
                let count = db.enqueue(&items)?;
                page = Some(Page::Queue);
                pump_next = true;
                format!("{count} queued")
            }
            Work::Control(id, action) => {
                db.control(id.as_deref(), &action)?;
                pump_next = true;
                "Queue updated".into()
            }
            Work::Pump | Work::Render(..) => unreachable!(),
        })
    })();
    if completed && result.is_err() {
        page = Some(Page::Start);
    }
    let note = result.unwrap_or_else(|e| e.to_string());
    let jobs = db.jobs();
    let profiles = db.profiles();
    let rules = db.rules();
    let books = update_books.then(|| db.library_books());
    ui.update(move |s, tx| {
        if let Some(Ok(list)) = books {
            s.replace_books(list);
            s.refresh()
        }
        if let Ok(list) = jobs {
            s.studio.update_jobs(list)
        }
        if let Ok(list) = profiles {
            s.studio.profiles = list
        }
        if let Ok(list) = rules {
            s.studio.rules = list
        }
        if completed {
            s.studio.busy = None
        }
        if let Some(p) = preview {
            s.studio.preview = Some(p);
            s.studio.visual = false;
            s.studio.proof = [None, None];
            s.studio.preview_page = 0
        }
        if update_books {
            s.studio.source = selected;
        }
        if s.studio.open {
            if let Some(p) = page {
                s.studio_page(p, tx)
            }
            if !note.is_empty() {
                tx.announce(note.clone(), LiveRegion::Polite);
                s.studio.note = note;
            }
            if let Some(id) = s.selected.clone() {
                s.send(Job::Formats(id))
            }
        }
        if pump_next {
            s.studio_send(Work::Pump)
        }
        tx.instant();
    });
}

// Schedule a single item, then yield to pending reads, controls and imports.
fn pump(db: &mut Catalog, ui: &AppHandle<State>) {
    let next = db.next_job();
    let Ok(Some(task)) = next else {
        let jobs = db.jobs();
        ui.update(move |s, tx| {
            if let Ok(list) = jobs {
                s.studio.update_jobs(list)
            }
            if let Err(e) = next {
                s.status = e.to_string();
                s.studio.note = s.status.clone()
            }
            tx.instant();
        });
        return;
    };
    let flag = Flag::default();
    let active = (task.id.clone(), flag.clone());
    let list = db.jobs();
    ui.update(move |s, tx| {
        s.studio.active = Some(active);
        if let Ok(list) = list {
            s.studio.update_jobs(list)
        }
        tx.instant();
    });
    let started = std::time::Instant::now();
    let result = db.run_job(&task, &flag).map_err(|e| e.to_string());
    let paused = flag.load(Ordering::Relaxed) && result.is_err();
    if !paused
        && let Err(msg) = &result
        && let Err(e) = db.finish_job(&task.id, Err(msg))
    {
        ui.update(move |s, _| {
            s.studio.active = None;
            s.studio.note = e.to_string();
        });
        return;
    }
    let books = db.library_books();
    let list = db.jobs();
    let msg = match result {
        Ok(_) => format!("Converted {}", task.title),
        Err(e) => format!("{} · {e}", task.title),
    };
    ui.update(move |s, tx| {
        s.studio.active = None;
        s.studio.seconds = started.elapsed().as_secs_f64();
        if let Ok(list) = list {
            s.studio.update_jobs(list)
        }
        if let Ok(list) = books {
            s.replace_books(list);
            s.refresh()
        }
        if s.studio.open && s.studio.page == Page::Queue {
            s.studio.note = msg.clone();
        }
        if s.reader.is_none() {
            s.status = msg.clone();
            tx.announce(msg, LiveRegion::Polite);
        }
        if s.studio.open
            && let Some(id) = s.selected.clone()
        {
            s.send(Job::Formats(id))
        }
        if !paused {
            s.studio_send(Work::Pump)
        }
        tx.instant();
    });
}

#[test]
fn queue_progress_excludes_previous_runs() {
    let task = |id: &str, state: &str| Task {
        id: id.into(),
        state: state.into(),
        request: Request::default(),
        title: String::new(),
        message: String::new(),
    };
    let mut studio = Studio::default();
    studio.update_jobs(vec![
        task("old", "done"),
        task("a", "running"),
        task("b", "pending"),
    ]);
    assert_eq!(studio.run_progress(), (0, 2));
    studio.update_jobs(vec![
        task("old", "done"),
        task("a", "done"),
        task("b", "paused"),
    ]);
    assert_eq!(studio.run_progress(), (1, 2));
    assert!(studio.paused);
    studio.update_jobs(vec![task("b", "running")]);
    assert_eq!(studio.run_progress(), (1, 2));
    assert!(!studio.paused);
    studio.update_jobs(vec![task("b", "failed")]);
    assert_eq!(studio.run_progress(), (0, 0));
    studio.update_jobs(vec![task("b", "pending")]);
    assert_eq!(studio.run_progress(), (0, 1));
}
