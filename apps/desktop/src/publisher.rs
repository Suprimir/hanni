//! One layout worker per open book. Qt never creates a desktop window.
// Only one viewport is in flight; resize and trackpad events are coalesced.
use crate::{
    Job, State,
    reader::{Panel, Request},
};
use hanni_desktop::catalog::publisher::{Destination, Location, Publisher};
use rune::{AppHandle, LiveRegion, Pixels, Tx};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
};
use uuid::Uuid;

pub struct Layout {
    pub id: Uuid,
    pub key: String,
    pub tools: crate::tools::Tools,
    send: mpsc::Sender<Value>,
    pub sections: Vec<Destination>,
    pub pos: Location,
    pub pixels: Option<Pixels>,
    pub text: String,
    pub page: usize,
    pub count: usize,
    pub full: bool,
    pub top: bool,
    pub bottom: bool,
    pub history: Vec<(i32, i32)>,
    pub size: [u32; 2],
    busy: bool,
    pub(crate) pending: Option<(&'static str, i32)>,
    legacy: i32,
    quote: String,
    pub links: Vec<Value>,
}
impl Layout {
    pub fn start(mut book: Publisher, ui: AppHandle<State>) -> Option<Self> {
        let path = helper()?;
        let id = Uuid::new_v4();
        let (send, receive) = mpsc::channel();
        let layout = Self {
            id,
            key: book.key.clone(),
            tools: crate::tools::Tools::new(std::mem::take(&mut book.notebook)),
            send,
            sections: book.sections.clone(),
            pos: book.location,
            pixels: None,
            text: String::new(),
            page: 1,
            count: 1,
            full: false,
            top: true,
            bottom: false,
            history: vec![],
            size: [0, 0],
            busy: false,
            pending: None,
            legacy: book.legacy,
            quote: std::mem::take(&mut book.quote),
            links: vec![],
        };
        std::thread::spawn(move || {
            if render(path, book, receive, id, &ui).is_err() {
                ui.update(move |s, tx| {
                    if let Some(r) = &mut s.reader
                        && r.layout.as_ref().is_some_and(|l| l.id == id)
                    {
                        if r.layout.take().unwrap().full {
                            tx.set_full_screen(false)
                        }
                        r.error = Some("CSS engine unavailable. Using simplified text.");
                        s.display_passage(tx);
                    }
                });
            }
        });
        Some(layout)
    }
    pub fn section(&self) -> usize {
        self.pos[0] as usize
    }
    pub fn resize(&mut self, w: f32, h: f32) {
        let size = [
            (w.round() as u32).clamp(120, 4096),
            (h.round() as u32).clamp(100, 4096),
        ];
        if size != self.size {
            self.size = size;
            self.request("layout", 0);
        }
    }
    pub fn request(&mut self, op: &'static str, delta: i32) {
        if self.size[0] == 0 {
            return;
        }
        if !matches!(op, "preview" | "select") {
            self.dismiss();
            self.clear_selection();
        }
        if self.busy {
            match (&mut self.pending, op) {
                (Some((other, _)), "preview") if *other != "preview" => {}
                (Some(("scroll", old)), "scroll") => *old = old.saturating_add(delta),
                (Some(("start" | "last" | "link", _)), "layout") => {}
                _ => self.pending = Some((op, delta)),
            }
            return;
        }
        let (path, fragment, _) = &self.sections[self.section()];
        let [w, h] = self.size;
        if op == "preview" {
            let msg = json!({"op":op,"path":path,"w":w,"h":h,"pick":self.tools.pick});
            self.busy = self.send.send(msg).is_ok();
            return;
        }
        let targets: Vec<_> = self
            .sections
            .iter()
            .enumerate()
            .filter(|(_, s)| s.0 == *path && !s.1.is_empty())
            .map(|(i, s)| (i, &s.1))
            .collect();
        if matches!(op, "start" | "last" | "turn" | "scroll" | "link") {
            self.tools.flash = None
        }
        let mut marks: Vec<_> = self
            .tools
            .book
            .marks
            .iter()
            .filter(|m| m.color != 0 && self.sections.get(m.section).is_some_and(|s| s.0 == *path))
            .map(|m| (m.start, m.end, m.color))
            .collect();
        if let Some((a, b)) = self.tools.flash {
            marks.push((a, b, 5))
        }
        let pick = if op == "select" {
            self.tools.pick.take()
        } else {
            None
        };
        let msg = json!({"marks":marks,"pick":pick,"targets":targets,"w":w,"h":h,"path":path,"fragment":fragment,"style":&self.pos[2..],"anchor":self.pos[1],
            "legacy":self.legacy,"quote":self.quote,"op":op,"delta":delta,"section":self.section()});
        self.legacy = 0;
        self.quote.clear();
        self.busy = self.send.send(msg).is_ok();
    }
    pub fn visit(&mut self, index: usize, last: bool) {
        if index >= self.sections.len() {
            return;
        }
        self.pos[0] = index as i32;
        self.pos[1] = -1;
        self.request(if last { "last" } else { "start" }, 0);
    }
    pub fn advance(&mut self, delta: i32, scroll: bool) {
        if delta == 0 {
            return;
        }
        let direction = delta.signum();
        if !self.busy && ((delta < 0 && self.top) || (delta > 0 && self.bottom)) {
            // Several TOC anchors can share one spine document. Never loop
            // back into it after reaching its final viewport.
            let mut i = self.section();
            while let Some(next) = i.checked_add_signed(direction as isize) {
                if next >= self.sections.len() {
                    break;
                }
                if self.sections[next].0 != self.sections[i].0 {
                    self.visit(next, delta < 0);
                    break;
                }
                i = next;
            }
        } else if scroll && self.pos[3] == 0 {
            self.request("scroll", delta)
        } else if !scroll || !self.busy {
            self.request("turn", direction)
        }
    }
    pub fn set(&mut self, index: usize, value: i32) {
        if index >= 4 && index != 6 {
            self.pos[2] = 0;
        }
        self.pos[index] = value;
        self.request("layout", 0);
    }
    pub fn back(&mut self) {
        if let Some((section, anchor)) = self.history.pop() {
            self.tools.flash = None;
            self.pos[0] = section;
            self.pos[1] = anchor;
            self.request("layout", 0);
        }
    }
    pub fn click(&mut self, x: f32, y: f32) {
        for link in &self.links {
            let [left, top, right, bottom] =
                [0, 1, 2, 3].map(|i| link[i].as_f64().unwrap_or_default() as f32);
            if x >= left && x <= right && y >= top && y <= bottom {
                if let Some(index) = self
                    .sections
                    .iter()
                    .position(|s| Some(s.0.as_str()) == link[4].as_str())
                {
                    self.history.push((self.pos[0], self.pos[1]));
                    self.pos[0] = index as i32;
                    self.pos[1] = -1;
                    self.quote = link[5].as_str().unwrap_or_default().into();
                    self.request("link", 0);
                }
                return;
            }
        }
        if self.full || self.pos[3] == 1 {
            self.advance(if x < self.size[0] as f32 * 0.4 { -1 } else { 1 }, false);
        }
    }
}
fn helper() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let installed = exe.with_file_name("hanni-layout");
    if installed.is_file() {
        return Some(installed);
    }
    option_env!("HANNI_PUBLISHER_BUILD")
        .map(PathBuf::from)
        .filter(|p| p.starts_with(exe.with_file_name("build")) && p.is_file())
}
fn render(
    path: PathBuf,
    book: Publisher,
    receive: mpsc::Receiver<Value>,
    id: Uuid,
    ui: &AppHandle<State>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut child=Command::new(path).env("QT_QPA_PLATFORM","offscreen")
        .env("QT_SCALE_FACTOR","1").env_remove("QT_SCREEN_SCALE_FACTORS")
        .env_remove("QTWEBENGINE_REMOTE_DEBUGGING").env_remove("QTWEBENGINE_DISABLE_SANDBOX")
        .env("QTWEBENGINE_CHROMIUM_FLAGS","--disable-gpu --disable-background-networking --disable-component-update --disable-breakpad")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        book.stream(&mut input)?;
        drop(book);
        let js = include_bytes!("layout.js");
        input.write_all(&(js.len() as u32).to_be_bytes())?;
        input.write_all(js)?;
        for msg in receive {
            writeln!(input, "{msg}")?;
            let mut size = [0; 4];
            output.read_exact(&mut size)?;
            let len = u32::from_be_bytes(size) as usize;
            if len > 1024 * 1024 {
                return Err("Layout report too large".into());
            }
            let mut header = vec![0; len];
            output.read_exact(&mut header)?;
            let info: Value = serde_json::from_slice(&header)?;
            if msg["op"] == "preview" {
                let boxes = serde_json::from_value::<Vec<[f32; 4]>>(info["boxes"].clone())?;
                ui.update(move |s, tx| {
                    if let Some(l) = s.layout_mut()
                        && l.id == id
                    {
                        l.busy = false;
                        if l.tools.dragging {
                            l.tools.preview = boxes;
                        }
                        if let Some((op, n)) = l.pending.take() {
                            l.request(op, n)
                        }
                        tx.instant();
                    }
                });
                continue;
            }
            let [w, h] = ["w", "h"].map(|key| msg[key].as_u64().unwrap() as u32);
            let mut rgba = vec![0; (w * h * 4) as usize];
            output.read_exact(&mut rgba)?;
            let pixels = Pixels::from_rgba(w, h, rgba);
            ui.update(move |s, tx| {
                if let Some(r) = &mut s.reader
                    && let Some(l) = &mut r.layout
                    && l.id == id
                {
                    l.busy = false;
                    if msg["section"] == l.pos[0]
                        && !matches!(l.pending, Some(("start" | "last" | "link", _)))
                    {
                        if let Some(section) = info["section"].as_u64().map(|v| v as usize)
                            && section < l.sections.len()
                            && l.sections[section].0 == l.sections[l.section()].0
                        {
                            l.pos[0] = section as i32;
                        }
                        l.pos[1] = info["anchor"].as_i64().unwrap_or(0) as i32;
                        l.top = info["top"] == true;
                        l.bottom = info["bottom"] == true;
                        l.page = info["page"].as_u64().unwrap_or(1) as usize;
                        l.count = info["count"].as_u64().unwrap_or(1) as usize;
                        l.links = info["links"].as_array().cloned().unwrap_or_default();
                        l.pixels = Some(pixels);
                        l.tools.visible =
                            serde_json::from_value(info["visible"].clone()).unwrap_or_default();
                        l.tools.hover = None;
                        l.tools.minutes =
                            (info["remaining"].as_u64().unwrap_or(0) as usize).div_ceil(220);
                        if msg["op"] == "select" && l.pending.is_none() && r.panel == Panel::Text {
                            if let Some(sel) = info["selection"].as_array() {
                                let mark = hanni_desktop::catalog::notebook::Mark {
                                    section: l.section(),
                                    start: sel[0].as_i64().unwrap_or(0) as i32,
                                    end: sel[1].as_i64().unwrap_or(0) as i32,
                                    quote: sel[2].as_str().unwrap_or_default().into(),
                                    color: 1,
                                    note: String::new(),
                                };
                                l.tools.preview = serde_json::from_value(info["boxes"].clone())
                                    .unwrap_or_default();
                                if let Some(i) = l
                                    .tools
                                    .visible
                                    .iter()
                                    .position(|(a, b, _)| (*a, *b) == (mark.start, mark.end))
                                {
                                    l.open_visible(i, tx);
                                } else {
                                    tx.announce(
                                        format!("Selection: {}", mark.quote),
                                        LiveRegion::Polite,
                                    );
                                    l.tools.edit(mark, None);
                                    l.tools.popup = true;
                                    tx.focus("Amber", true);
                                }
                            } else {
                                tx.announce("Select up to 4096 characters", LiveRegion::Polite);
                            }
                        }
                        if matches!(
                            msg["op"].as_str(),
                            Some("turn" | "start" | "last" | "scroll")
                        ) && r.panel == Panel::Text
                        {
                            if msg["op"] != "scroll" {
                                l.tools.book.turns = l.tools.book.turns.saturating_add(1);
                            }
                            if msg["op"] != "scroll" || l.tools.last.elapsed().as_secs() >= 15 {
                                l.tools.record();
                                if let Some(jobs) = &s.jobs {
                                    let _ = jobs.send(Job::Read(Request::Notebook(
                                        l.key.clone(),
                                        l.tools.book.clone(),
                                    )));
                                }
                            }
                        }
                        l.text = info["text"].as_str().unwrap_or_default().into();
                        if l.pending.is_none() {
                            if let Some(jobs) = &s.jobs {
                                let _ =
                                    jobs.send(Job::Read(Request::SaveLayout(l.key.clone(), l.pos)));
                            }
                            if r.panel == Panel::Text && !l.tools.popup && msg["op"] != "scroll" {
                                tx.focus("book-page", true);
                                tx.announce(
                                    format!(
                                        "{}, page {} of {}",
                                        l.sections[l.section()].2,
                                        l.page,
                                        l.count
                                    ),
                                    LiveRegion::Polite,
                                );
                            }
                        }
                    }
                    if let Some((op, n)) = l.pending.take() {
                        l.request(op, n)
                    }
                    if msg["op"] == "turn" && !s.reduce_motion {
                        tx.animated()
                    } else {
                        tx.instant()
                    }
                }
            });
        }
        Ok(())
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}
impl State {
    pub fn layout_mut(&mut self) -> Option<&mut Layout> {
        self.reader.as_mut()?.layout.as_mut()
    }
    pub fn full_reading(&mut self, tx: &mut Tx) {
        if let Some(l) = self.layout_mut() {
            l.full = !l.full;
            tx.set_full_screen(l.full);
            tx.instant();
        }
    }
}
