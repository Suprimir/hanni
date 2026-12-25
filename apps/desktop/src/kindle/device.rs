//! Kindle workspace. Only one document is in flight at a time; each upload
//! rechecks the USB address and uses the single-book readback protocol.
use super::{Phase, Request, command, message, run};
use crate::{Job, LibraryBook, Settings, State};
use hanni_desktop::{
    catalog::{Catalog, export::suggested_name},
    layout::key,
};
use rune::{AppHandle, LiveRegion, TextEdit, Tx};
use std::{
    collections::{HashMap, HashSet},
    io::Write,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Debug)]
pub struct Document {
    pub name: String,
    pub size: u64,
    handle: u32,
    pub hash: Option<String>,
}
#[derive(Default)]
pub struct Snapshot {
    pub files: Vec<Document>,
    pub free: u64,
    pub capacity: u64,
    token: String,
    pub verified: bool,
    local: HashMap<String, String>,
    names: HashMap<String, usize>,
    hashes: HashSet<String>,
    pub titles: HashMap<String, String>,
}
impl Snapshot {
    fn parse(output: &str, verified: bool) -> Option<Self> {
        let mut lines = output.lines();
        let (token, free) = lines.next()?.split_once(' ')?;
        let numbers = token
            .split(':')
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        if numbers.len() != 4 {
            return None;
        }
        let mut files = Vec::new();
        for line in lines {
            let mut fields = line.splitn(4, '\t');
            let handle = fields.next()?.parse().ok()?;
            let size = fields.next()?.parse().ok()?;
            let hash = match fields.next()? {
                "-" => None,
                h if h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()) => {
                    Some(h.to_owned())
                }
                _ => return None,
            };
            files.push(Document {
                handle,
                size,
                hash,
                name: fields.next()?.to_owned(),
            });
        }
        files.sort_by_cached_key(|d| key(&d.name));
        Some(Self {
            names: files
                .iter()
                .enumerate()
                .map(|(i, f)| (key(&f.name), i))
                .collect(),
            hashes: files.iter().filter_map(|f| f.hash.clone()).collect(),
            files,
            free: free.parse().ok()?,
            capacity: numbers[3],
            token: token.into(),
            verified,
            local: HashMap::new(),
            titles: HashMap::new(),
        })
    }
    pub fn find(&self, name: &str) -> Option<&Document> {
        let wanted = key(name);
        self.files.get(*self.names.get(&wanted)?)
    }
}

fn scan(db: &Catalog, verify: bool) -> Result<Snapshot, String> {
    let out = command()?
        .arg(if verify { "verify" } else { "list" })
        .stderr(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(message(out.status.code(), false).into());
    }
    let mut snapshot = Snapshot::parse(&String::from_utf8_lossy(&out.stdout), verify)
        .ok_or("Invalid Kindle response. Refresh the device.")?;
    for b in db.library_books().map_err(|e| e.to_string())? {
        if b.kindle_format().is_some() {
            let (_, hash) = db.expected(&b.id, asset(&b)).map_err(|e| e.to_string())?;
            snapshot.titles.insert(hash.clone(), b.title);
            snapshot.local.insert(b.id, hash);
        }
    }
    Ok(snapshot)
}

fn remove(token: &str, file: &Document) -> Result<(), String> {
    let digest = file
        .hash
        .as_deref()
        .ok_or("Verify this file before removal.")?;
    let mut child = command()?
        .arg("remove")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let sent = writeln!(
        child.stdin.take().unwrap(),
        "{token}\n{}\n{digest}\n{}",
        file.handle,
        file.name
    );
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let expected = format!("{digest}\n");
    if sent.is_err() || !out.status.success() || !out.stdout.ends_with(expected.as_bytes()) {
        return Err(format!(
            "Could not confirm removal of {}. Refresh and verify the device again.",
            file.name
        ));
    }
    Ok(())
}
fn asset(b: &LibraryBook) -> Option<&str> {
    if b.kindle_format() == Some("azw3") {
        b.azw3.as_deref()
    } else {
        None
    }
}
pub fn filename(b: &LibraryBook) -> String {
    format!(
        "{}.{}",
        suggested_name(&b.title),
        b.kindle_format().unwrap_or("azw3")
    )
}
pub fn bytes(b: &LibraryBook) -> u64 {
    b.kindle_size()
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum Page {
    #[default]
    Pick,
    Review,
    Results,
    Device,
    Confirm,
}
#[derive(Default)]
pub struct Panel {
    pub usb: super::usb::Presence,
    pub open: bool,
    pub page: Page,
    pub selected: HashSet<String>,
    pub stems: HashMap<String, TextEdit>,
    pub marked: HashSet<String>,
    pub filter: TextEdit,
    pub snapshot: Option<Snapshot>,
    pub by_size: bool,
    pub only_remote: bool,
    pub stop: Option<Arc<AtomicBool>>,
    pub note: String,
    pub mounted: Option<Task>,
    pub results: Vec<(String, String)>,
    pub show_status: bool,
}
impl Panel {
    pub fn usb_changed(&mut self, usb: super::usb::Presence) {
        self.usb = usb;
        if self.mounted.take().is_some() {
            self.note = message(Some(6), false).into();
        }
        self.snapshot = None;
        self.marked.clear();
        if self.open && self.stop.is_none() {
            match self.page {
                Page::Review => self.page = Page::Pick,
                Page::Confirm => self.page = Page::Device,
                Page::Device => (),
                Page::Pick | Page::Results => return,
            }
            self.note = "USB connection changed. Check the Kindle again before continuing.".into();
        }
    }

    pub fn picked<'a>(&self, books: &'a [LibraryBook]) -> Vec<&'a LibraryBook> {
        books
            .iter()
            .filter(|b| self.selected.contains(&b.id))
            .collect()
    }
    pub fn filtered<'a>(&self, books: &'a [LibraryBook]) -> Vec<&'a LibraryBook> {
        let q = key(self.filter.text.trim());
        books
            .iter()
            .filter(|b| {
                matches!(b.format.as_str(), "epub" | "txt")
                    && (key(&b.title).contains(&q) || key(&b.author).contains(&q))
            })
            .collect()
    }
    pub fn status(&self, b: &LibraryBook) -> &'static str {
        let Some(snap) = &self.snapshot else {
            return "";
        };
        if snap
            .local
            .get(&b.id)
            .is_some_and(|h| snap.hashes.contains(h))
        {
            return "Verified";
        }
        if let Some(file) = snap.find(&filename(b)) {
            return if file.hash.is_some() && snap.local.contains_key(&b.id) {
                "Different"
            } else {
                "Name match"
            };
        }
        "—"
    }
}

pub enum Task {
    Scan(bool),
    Prepare,
    Send,
    Remove,
}
pub struct Work {
    usb: super::usb::Presence,
    task: Task,
    release: bool,
    books: Vec<LibraryBook>,
    stems: HashMap<String, String>,
    files: Vec<Document>,
    token: String,
    stop: Arc<AtomicBool>,
}
impl State {
    pub fn open_batch(&mut self, tx: &mut Tx) {
        self.device.open = true;
        self.show_filters = false;
        self.device_page(Page::Pick, tx);
    }
    pub fn open_device(&mut self, tx: &mut Tx) {
        self.device.open = true;
        self.show_filters = false;
        self.device_page(Page::Device, tx);
    }
    pub fn device_page(&mut self, page: Page, tx: &mut Tx) {
        if self.device.stop.is_some() {
            return;
        }
        self.device.mounted = None;
        self.device.page = page;
        self.device.filter = TextEdit::default();
        self.device.note.clear();
        self.device.marked.clear();
        if page == Page::Device {
            self.device_task(Task::Scan(false), tx)
        } else {
            tx.focus("device-search", true);
            tx.instant()
        }
    }
    pub fn close_device(&mut self, tx: &mut Tx) {
        if let Some(stop) = &self.device.stop {
            stop.store(true, Ordering::Relaxed);
            tx.announce("Stopping after the current operation", LiveRegion::Polite);
            tx.instant();
            return;
        }
        if self.device.page == Page::Confirm {
            self.device.page = Page::Device;
            tx.focus("device-search", true);
        } else {
            self.device.mounted = None;
            self.device.open = false;
            self.device.marked.clear();
            self.status.clear();
            tx.focus(
                if self.device.usb.single() && !self.compact.get() {
                    "device"
                } else {
                    "search"
                },
                true,
            );
        }
        tx.instant();
    }
    pub fn connect_device(&mut self, tx: &mut Tx) {
        if let Some(task) = self.device.mounted.take() {
            self.begin_task(task, true, tx);
        }
    }
    pub fn device_task(&mut self, task: Task, tx: &mut Tx) {
        self.begin_task(task, false, tx);
    }
    fn begin_task(&mut self, task: Task, release: bool, tx: &mut Tx) {
        let d = &mut self.device;
        if d.stop.is_some() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let books: Vec<_> = d.picked(&self.books).into_iter().cloned().collect();
        let mut stems = HashMap::new();
        if matches!(task, Task::Prepare | Task::Send) {
            for book in &books {
                let stem = d
                    .stems
                    .entry(book.id.clone())
                    .or_insert_with(|| TextEdit::new(suggested_name(&book.title)));
                stems.insert(book.id.clone(), stem.text.clone());
            }
        }
        let mut files = Vec::new();
        let mut token = String::new();
        if let Some(snap) = &d.snapshot {
            token = snap.token.clone();
            if matches!(task, Task::Remove) && d.page == Page::Confirm {
                files = snap
                    .files
                    .iter()
                    .filter(|f| d.marked.contains(&f.name))
                    .cloned()
                    .collect();
            }
        }
        d.marked.clear();
        d.results.clear();
        d.note = match task {
            Task::Scan(true) => "Verifying device files…",
            Task::Scan(false) => "Reading Kindle documents…",
            Task::Prepare => "Preparing selected books…",
            Task::Send => "Sending selected books…",
            Task::Remove => "Removing confirmed copies…",
        }
        .into();
        d.stop = Some(stop.clone());
        tx.announce(d.note.clone(), LiveRegion::Polite);
        let usb = d.usb.clone();
        self.send(Job::Device(Work {
            usb,
            task,
            release,
            stems,
            books,
            files,
            token,
            stop,
        }));
        tx.focus("device-stop", true);
        tx.instant();
    }
}

fn progress(ui: &AppHandle<State>, note: String) {
    ui.update(move |s, tx| {
        s.device.note = note;
        tx.announce(s.device.note.clone(), LiveRegion::Polite);
        tx.instant();
    });
}

fn send_one(db: &Catalog, b: &LibraryBook, token: &str, stem: &str) -> Result<Phase, String> {
    let mut session = None;
    let result = (|| {
        let Phase::Ready { token: current, .. } = run(db, Request::Probe, &mut session)? else {
            return Err("Device not ready".into());
        };
        if current != token {
            return Err(message(Some(6), false).into());
        }
        run(
            db,
            Request::Send {
                id: b.id.clone(),
                token: current,
                stem: stem.to_owned(),
                asset: asset(b).map(str::to_owned),
            },
            &mut session,
        )
    })();
    if let Some(mut child) = session {
        let _ = child.wait();
    }
    result
}

pub fn execute(db: &mut Catalog, work: Work, ui: &AppHandle<State>) {
    let Work {
        usb,
        task,
        release,
        stems,
        books,
        files,
        token,
        stop,
    } = work;
    let stopped = || stop.load(Ordering::Relaxed);
    // Never replay a write or removal as part of a desktop handoff.
    if matches!(task, Task::Scan(_) | Task::Prepare) && !stopped() {
        let result = super::mounted(&usb, release);
        if !matches!(result, Ok(false)) {
            ui.update(move |s, tx| {
                let d = &mut s.device;
                d.stop = None;
                d.snapshot = None;
                d.note = if usb != d.usb {
                    message(Some(6), false).into()
                } else if let Err(error) = result {
                    error
                } else if stop.load(Ordering::Relaxed) {
                    "Stopped.".into()
                } else {
                    d.mounted = Some(task);
                    super::MOUNTED.into()
                };
                tx.announce(d.note.clone(), LiveRegion::Polite);
                tx.focus(
                    if d.mounted.is_some() {
                        "device-connect"
                    } else {
                        "device-back"
                    },
                    true,
                );
                tx.instant();
            });
            return;
        }
    }
    let mut results = Vec::new();
    let mut done = Vec::new();
    let mut failure = None;
    let mut page = Page::Device;
    let mut updated = None;
    let mut summary = String::new();
    let mut snapshot = None;
    match task {
        Task::Scan(verify) => match scan(db, verify) {
            Ok(s) => {
                summary = format!(
                    "{} documents · {}",
                    s.files.len(),
                    if verify {
                        "SHA-256 checked for eligible files"
                    } else {
                        "Names and sizes only"
                    }
                );
                snapshot = Some(s)
            }
            Err(e) => failure = Some(e),
        },
        Task::Prepare => {
            page = Page::Pick;
            for (i, b) in books.iter().enumerate() {
                if stopped() {
                    break;
                }
                if b.format == "epub" && b.kindle_format().is_none() {
                    progress(
                        ui,
                        format!("Converting {} of {} · {}", i + 1, books.len(), b.title),
                    );
                    if let Err(e) = db.convert(&b.id, Settings::default(), &stop) {
                        failure = Some(format!("{}: {e}", b.title));
                        break;
                    }
                }
            }
            match db.library_books() {
                Ok(v) => updated = Some(v),
                Err(e) => failure = Some(e.to_string()),
            }
            if !stopped() && failure.is_none() {
                progress(ui, "Checking destination names and space…".into());
                match scan(db, false) {
                    Ok(s) => {
                        snapshot = Some(s);
                        page = Page::Review;
                        summary = "Review the destination before sending.".into()
                    }
                    Err(e) => failure = Some(e),
                }
            }
        }
        Task::Send => {
            page = Page::Results;
            for (i, b) in books.iter().enumerate() {
                if stopped() {
                    break;
                }
                let stem = &stems[&b.id];
                let name = format!("{stem}.{}", b.kindle_format().unwrap_or_default());
                progress(
                    ui,
                    format!(
                        "Sending and verifying {} of {} · {name}",
                        i + 1,
                        books.len()
                    ),
                );
                match send_one(db, b, &token, stem) {
                    Ok(Phase::Verified {
                        existing, cover, ..
                    }) => {
                        let status = if existing {
                            "Already verified"
                        } else {
                            "Sent and verified"
                        };
                        let thumb = match cover {
                            Some(true) => " · Cover verified",
                            Some(false) => " · Cover not verified",
                            None => "",
                        };
                        results.push((name, format!("{status}{thumb}")));
                        if cover != Some(false) {
                            done.push(b.id.clone())
                        }
                    }
                    Err(e) if e == message(Some(7), true) => {
                        results.push((name, "Name conflict · Preserved".into()))
                    }
                    Err(e) => {
                        failure = Some(format!("{name}: {e}"));
                        break;
                    }
                    _ => unreachable!(),
                }
            }
            summary = format!(
                "{} complete · {} pending",
                done.len(),
                books.len() - done.len()
            );
        }
        Task::Remove => {
            for (i, file) in files.iter().enumerate() {
                if stopped() {
                    break;
                }
                progress(
                    ui,
                    format!("Removing {} of {} · {}", i + 1, files.len(), file.name),
                );
                if let Err(e) = remove(&token, file) {
                    failure = Some(e);
                    break;
                }
                results.push((file.name.clone(), "Removed from Kindle".into()));
            }
            summary = format!(
                "Removed {} of {} device copies.",
                results.len(),
                files.len()
            );
            if failure.is_none() {
                match scan(db, false) {
                    Ok(s) => snapshot = Some(s),
                    Err(e) => failure = Some(e),
                }
            }
        }
    }
    if stopped() {
        summary = format!("Stopped. {summary}")
    }
    if let Some(e) = failure {
        summary = format!("{summary}\n{e}")
    }
    ui.update(move |s, tx| {
        if let Some(books) = updated {
            s.replace_books(books);
            s.refresh()
        }
        let d = &mut s.device;
        if usb != d.usb {
            snapshot = None;
            if page == Page::Review {
                page = Page::Pick;
            }
            summary.push_str("\nUSB connection changed. Check the Kindle again.");
        }
        d.page = page;
        d.snapshot = snapshot;
        d.results = results;
        d.stop = None;
        for id in done {
            d.selected.remove(&id);
            d.stems.remove(&id);
        }
        d.note = summary;
        d.only_remote = false;
        tx.announce(d.note.clone(), LiveRegion::Polite);
        tx.focus("device-back", true);
        tx.instant();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(id: &str, title: &str) -> LibraryBook {
        LibraryBook {
            details: Default::default(),
            search_text: String::new(),
            id: id.into(),
            title: title.into(),
            author: "Tester".into(),
            primary_author: "Tester".into(),
            favorite: false,
            added_at: 1,
            opened_at: 0,
            format: "txt".into(),
            generated: None,
            source_size: 5,
            generated_size: None,
            azw3: None,
            azw3_size: None,
            stored: vec!["txt".into()],
        }
    }

    #[test]
    fn usb_changes_update_library_actions_without_starting_a_transfer() {
        use super::super::usb::Presence;
        use rune::{Env, Runtime};
        let (send, jobs) = std::sync::mpsc::channel();
        let mut state = State {
            ready: true,
            jobs: Some(send),
            ..State::default()
        };
        state.replace_books(vec![book("sample", "A voyage")]);
        state.refresh();
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (1280., 820.),
            Env::new(true, 1.),
        );
        for (usb, visible) in [
            (Presence::Absent, false),
            (Presence::One("001/002".into()), true),
            (Presence::Multiple, false),
            (Presence::One("001/003".into()), true),
            (Presence::Absent, false),
        ] {
            ui.update(|s, tx| s.usb_changed(usb, tx));
            ui.frame(0.);
            let elements = ui.elements();
            for key in ["device", "device-batch", "kindle"] {
                assert_eq!(
                    elements
                        .iter()
                        .any(|e| e.key.as_deref() == Some(key) && !e.exiting),
                    visible,
                    "{key}"
                );
            }
            assert!(elements.iter().any(|e| e.key.as_deref() == Some("read")));
            assert_eq!(ui.state.selected.as_deref(), Some("sample"));
        }
        // Rendering the book may request its cover, never an MTP operation.
        assert!(jobs.try_iter().all(|job| matches!(job, Job::Cover(_))));
    }

    #[test]
    fn desktop_handoff_requires_confirmation_for_the_same_reader() {
        use super::super::usb::Presence;
        use rune::{Env, Runtime};
        let (send, jobs) = std::sync::mpsc::channel();
        let reader = Presence::One("001/003".into());
        let state = State {
            ready: true,
            jobs: Some(send),
            device: Panel {
                open: true,
                page: Page::Device,
                usb: reader.clone(),
                mounted: Some(Task::Scan(true)),
                ..Panel::default()
            },
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (1024., 768.),
            Env::new(false, 1.),
        );
        ui.frame(0.);
        assert!(
            ui.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("device-connect"))
        );
        ui.update(|s, tx| {
            s.close_device(tx);
            s.connect_device(tx);
        });
        assert!(jobs.try_recv().is_err());
        ui.update(|s, tx| {
            s.device.open = true;
            s.device.mounted = Some(Task::Scan(true));
            s.usb_changed(Presence::One("001/004".into()), tx);
            s.connect_device(tx);
        });
        assert!(jobs.try_recv().is_err());
        ui.update(|s, tx| {
            s.usb_changed(reader.clone(), tx);
            s.device.mounted = Some(Task::Scan(true));
            s.connect_device(tx);
            s.connect_device(tx);
        });
        assert!(matches!(jobs.try_recv(), Ok(Job::Device(Work {
            usb, release: true, task: Task::Scan(true), ..
        })) if usb == reader));
        assert!(jobs.try_recv().is_err());
    }

    #[test]
    fn disconnect_closes_an_idle_session_but_never_interrupts_sending() {
        use super::super::{Transfer, usb::Presence};
        use rune::{Env, Runtime};
        let (send, jobs) = std::sync::mpsc::channel();
        let state = State {
            jobs: Some(send),
            kindle: Some(Transfer {
                book: book("sample", "A voyage"),
                name: TextEdit::new("Voyage"),
                phase: Phase::Ready {
                    token: "session".into(),
                    free: 500,
                },
            }),
            ..State::default()
        };
        let mut ui = Runtime::new(
            state,
            crate::view::library,
            (1024., 768.),
            Env::new(false, 1.),
        );
        ui.update(|s, tx| s.usb_changed(Presence::Absent, tx));
        assert!(matches!(jobs.try_recv(), Ok(Job::Kindle(Request::Close))));
        assert!(matches!(
            ui.state.kindle.as_ref().unwrap().phase,
            Phase::Failed(_)
        ));
        ui.update(|s, tx| {
            s.usb_changed(Presence::One("001/002".into()), tx);
            s.kindle.as_mut().unwrap().phase = Phase::Sending;
            s.usb_changed(Presence::Absent, tx);
        });
        assert!(matches!(
            ui.state.kindle.as_ref().unwrap().phase,
            Phase::Sending
        ));
        assert!(jobs.try_recv().is_err());
    }

    #[test]
    fn disconnect_invalidates_review_but_keeps_selection_and_active_work() {
        use super::super::usb::Presence;
        let mut panel = Panel {
            open: true,
            page: Page::Review,
            snapshot: Some(Snapshot::default()),
            usb: Presence::One("001/002".into()),
            ..Panel::default()
        };
        panel.selected.insert("sample".into());
        panel.usb_changed(Presence::Absent);
        assert!(panel.snapshot.is_none() && panel.page == Page::Pick);
        assert!(panel.selected.contains("sample"));
        panel.usb_changed(Presence::One("001/003".into()));
        panel.stop = Some(Arc::new(AtomicBool::new(false)));
        panel.usb_changed(Presence::Absent);
        assert!(panel.open && !panel.stop.unwrap().load(Ordering::Relaxed));
    }

    #[test]
    fn matches_by_hash_even_after_rename_but_not_by_filename_alone() {
        let hash = "a".repeat(64);
        let other = "b".repeat(64);
        let mut scan=Snapshot::parse(&format!("1:2:3:9999 8888\n10\t5\t{hash}\tRenamed.txt\n11\t5\t{other}\tCAFÉ.txt\n12\t0\t-\tEmpty.txt\n"),true).unwrap();
        scan.local.insert("one".into(), hash);
        scan.local.insert("two".into(), "c".repeat(64));
        let panel = Panel {
            snapshot: Some(scan),
            ..Default::default()
        };
        assert_eq!(panel.status(&book("one", "Source")), "Verified");
        assert_eq!(panel.status(&book("two", "Cafe\u{301}")), "Different");
        assert_eq!(panel.status(&book("three", "Empty")), "Name match");
        assert_eq!(panel.status(&book("four", "Missing")), "—");
    }

    #[test]
    fn filtering_keeps_hidden_selections_and_does_not_conflate_editions() {
        let books = [book("1", "One"), book("2", "Two"), book("3", "Two")];
        let mut panel = Panel::default();
        panel.selected.extend(["1".into(), "3".into()]);
        panel.filter = TextEdit::new("two");
        assert_eq!(panel.filtered(&books).len(), 2);
        let ids = panel
            .picked(&books)
            .into_iter()
            .map(|b| b.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, ["1", "3"]);
    }
}
