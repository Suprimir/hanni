//! Offline visual proofing: render one page of a source or converted book to RGBA.
//!
//! Fixed layout (PDF, CBZ, CBR) goes to the isolated `hanni-pdf` / `hanni-comic`
//! helpers; reflowable EPUB and KEPUB go to the isolated `hanni-layout` helper. Book
//! bytes travel over stdin using the same length-prefixed frames as the reader. No
//! paths, files, URLs or network access cross the boundary, and every helper runs
//! under a wall-clock watchdog. Any failure, missing helper or out-of-range request
//! yields `None`; callers fall back to native text.
use super::fixed;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::VecDeque,
    io::{Cursor, Read, Write},
    path::PathBuf,
    process::{ChildStdin, ChildStdout, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

/// Largest accepted input and the same total asset budget the reader uses.
const MAX: usize = 256 << 20;
const MAX_ASSET: usize = 64 << 20;
const MAX_ASSETS: usize = 10_000;
/// Reflowable books count at most this many spine documents.
const MAX_SECTIONS: usize = 512;
/// Pages counted per spine document are clamped to this value.
const MAX_SECTION_PAGES: usize = 2_000;
/// Wall-clock cap for one `page` call on a fixed layout helper.
const FIXED_SECS: u64 = 40;
/// Wall-clock cap for one `page` call on the layout helper (including counting).
const FLOW_SECS: u64 = 60;
/// Bound the lifetime and expanded archive size of a parked Qt process.
const IDLE_SECS: u64 = 12;
const MAX_RETAINED_ASSETS: usize = 32 << 20;
/// Stop counting sections after this long and estimate the remainder.
const COUNT_SECS: u64 = 45;
const MIN_W: u32 = 120;
const MAX_W: u32 = 4096;
const MIN_H: u32 = 100;
const MAX_H: u32 = 4096;
/// Reflow style: [publisher CSS, paginated, size, sans, margin, theme, leading, spacing].
/// The converted book's own CSS is shown, so conversion regressions stay visible.
const STYLE: [i32; 8] = [1, 1, 20, 0, 1, 0, 1, 0];

/// Render page `index` (0-based) of `data` into `width`x`height` RGBA, returning the
/// pixels (`width * height * 4` bytes) and the total number of pages.
///
/// `format` is `pdf`, `cbz`, `cbr`, `epub` or `kepub` (case-insensitive). Fixed layout
/// pages are fitted onto the canvas, centered; reflowable pages are laid out at exactly
/// the requested size, one screen per page. Limits: CBZ up to 1 GiB, other inputs up to 256 MiB, canvases from
/// 120x100 to 4096x4096, at most 10,000 fixed pages and 512 EPUB spine documents (pages
/// of later documents are unreachable and uncounted).
pub fn page(
    data: &[u8],
    format: &str,
    index: usize,
    width: u32,
    height: u32,
) -> Option<(Vec<u8>, usize)> {
    page_with_progress(
        &mut Renderer::default(),
        data,
        format,
        index,
        width,
        height,
        &|_| true,
    )
}

/// The callback receives the requested pixels once available, then None between
/// remaining sections. Returning false cancels without caching partial counts.
pub(super) fn page_with_progress(
    renderer: &mut Renderer,
    data: &[u8],
    format: &str,
    index: usize,
    width: u32,
    height: u32,
    progress: &dyn Fn(Option<&[u8]>) -> bool,
) -> Option<(Vec<u8>, usize)> {
    if !(MIN_W..=MAX_W).contains(&width)
        || !(MIN_H..=MAX_H).contains(&height)
        || data.is_empty()
        || data.len()
            > if format.eq_ignore_ascii_case("cbz") {
                fixed::MAX_CBZ as usize
            } else {
                MAX
            }
    {
        return None;
    }
    let format = format.to_ascii_lowercase();
    if !matches!(format.as_str(), "epub" | "kepub") {
        renderer.warm = None;
    }
    match format.as_str() {
        "pdf" if data.starts_with(b"%PDF-") => fixed_page(data, index, width, height),
        "cbz" if data.starts_with(b"PK\x03\x04") => fixed_page(data, index, width, height),
        "cbr" if data.starts_with(b"Rar!\x1a\x07") => fixed_page(data, index, width, height),
        "epub" | "kepub" if data.starts_with(b"PK\x03\x04") => flow_page(
            renderer,
            (Sha256::digest(data).into(), width, height),
            index,
            progress,
            || Some(Cow::Borrowed(data)),
        ),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Helper process plumbing

struct Session {
    #[cfg(test)]
    pid: u32,
    input: ChildStdin,
    output: ChildStdout,
    timeout: mpsc::Sender<u64>,
}
impl Session {
    fn start(path: PathBuf, args: &[&str], layout: bool, secs: u64) -> Option<Self> {
        let mut cmd = crate::helper_command(path);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if layout {
            cmd.env("QT_QPA_PLATFORM", "offscreen")
                .env("QT_SCALE_FACTOR", "1")
                .env_remove("QT_SCREEN_SCALE_FACTORS")
                .env_remove("QTWEBENGINE_REMOTE_DEBUGGING")
                .env_remove("QTWEBENGINE_DISABLE_SANDBOX")
                .env(
                    "QTWEBENGINE_CHROMIUM_FLAGS",
                    "--disable-gpu --disable-checker-imaging --disable-background-networking --disable-component-update --disable-breakpad",
                );
        }
        let mut child = cmd.spawn().ok()?;
        let input = child.stdin.take()?;
        let output = child.stdout.take()?;
        #[cfg(test)]
        let pid = child.id();
        // The watchdog owns cleanup. Closing a preview drops the sender and
        // must not wait for Qt or its child processes on the UI thread.
        let (timeout, wait) = mpsc::channel::<u64>();
        std::thread::spawn(move || {
            let mut deadline = secs;
            while let Ok(next) = wait.recv_timeout(Duration::from_secs(deadline)) {
                deadline = next;
            }
            let _ = child.kill();
            let _ = child.wait();
        });
        Some(Self {
            #[cfg(test)]
            pid,
            input,
            output,
            timeout,
        })
    }
    /// Read one `u32` big-endian length-prefixed JSON report (at most 1 MiB).
    fn report(&mut self) -> Option<Value> {
        let mut len = [0u8; 4];
        self.output.read_exact(&mut len).ok()?;
        let n = u32::from_be_bytes(len) as usize;
        if n > 1 << 20 {
            return None;
        }
        let mut json = vec![0u8; n];
        self.output.read_exact(&mut json).ok()?;
        serde_json::from_slice(&json).ok()
    }
    fn pixels(&mut self, w: u32, h: u32) -> Option<Vec<u8>> {
        let mut rgba = vec![0u8; w as usize * h as usize * 4];
        self.output.read_exact(&mut rgba).ok()?;
        Some(rgba)
    }
    fn frame(&mut self, bytes: &[u8]) -> Option<()> {
        self.input
            .write_all(&(u32::try_from(bytes.len()).ok()?).to_be_bytes())
            .ok()?;
        self.input.write_all(bytes).ok()
    }
    fn line(&mut self, text: &str) -> Option<()> {
        self.input.write_all(text.as_bytes()).ok()?;
        self.input.write_all(b"\n").ok()?;
        self.input.flush().ok()
    }
}

// ---------------------------------------------------------------------------
// Fixed layout

fn fixed_page(data: &[u8], index: usize, w: u32, h: u32) -> Option<(Vec<u8>, usize)> {
    let comic = !data.starts_with(b"%PDF-");
    let path = fixed::helper(comic)?;
    if comic {
        // The comic view protocol paints one JSON request into one full RGBA frame.
        let mut s = Session::start(path, &[], false, FIXED_SECS)?;
        s.frame(data)?;
        // [original, fit, zoom, pan, reverse, spread]: fit the whole page, no spread.
        let msg = json!({"op":"layout","w":w,"h":h,"section":index,"anchor":0,
            "style":[0,1,100,0,0,0]});
        s.line(&msg.to_string())?;
        let pages = s.report()?["count"]
            .as_u64()
            .filter(|n| (1..=10_000).contains(n))? as usize;
        if index >= pages {
            return None;
        }
        let rgba = s.pixels(w, h)?;
        return Some((rgba, pages));
    }
    // PDF batch service: "render N W H SPLIT" returns a raster fitted inside the box.
    let mut s = Session::start(path, &["batch"], false, FIXED_SECS)?;
    s.frame(data)?;
    // The batch helper sends document metadata before the first render response.
    s.input.flush().ok()?;
    let pages = s.report()?["pages"]
        .as_u64()
        .filter(|n| (1..=10_000).contains(n))? as usize;
    if index >= pages {
        return None;
    }
    s.line(&format!("render {index} {w} {h} 0"))?;
    let info = s.report()?;
    let (iw, ih) = (info["w"].as_u64()?, info["h"].as_u64()?);
    if iw == 0 || ih == 0 || iw > w as u64 || ih > h as u64 {
        return None;
    }
    let src = s.pixels(iw as u32, ih as u32)?;
    Some((center(&src, iw as u32, ih as u32, w, h), pages))
}

/// Center `src` on an opaque white canvas, flattening any transparency onto white.
fn center(src: &[u8], sw: u32, sh: u32, w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![255u8; w as usize * h as usize * 4];
    let (x0, y0) = (((w - sw) / 2) as usize, ((h - sh) / 2) as usize);
    for y in 0..sh as usize {
        let from = &src[y * sw as usize * 4..(y + 1) * sw as usize * 4];
        let at = ((y0 + y) * w as usize + x0) * 4;
        for (px, to) in from
            .as_chunks::<4>()
            .0
            .iter()
            .zip(out[at..].as_chunks_mut::<4>().0)
        {
            let a = px[3] as u32;
            for c in 0..3 {
                to[c] = ((px[c] as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
            }
            to[3] = 255;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Reflowable

/// Retain only complete layouts on the rendering thread. The document digest
/// includes embedded fonts, images and styles. Never retain the book itself.
struct LayoutCache {
    key: LayoutKey,
    counts: Vec<usize>,
    frames: VecDeque<(usize, Vec<u8>)>,
}

impl LayoutCache {
    fn remember(&mut self, index: usize, rgba: &[u8]) {
        // Keep the opening page and two recent pages (at most 3.1 MiB).
        if rgba.len() > 450 * 600 * 4 {
            return;
        }
        if self.frames.len() == 3 {
            self.frames.remove(usize::from(self.frames[0].0 == 0));
        }
        if index == 0 {
            self.frames.push_front((index, rgba.to_vec()));
        } else {
            self.frames.push_back((index, rgba.to_vec()));
        }
    }
}

thread_local! {
    static LAYOUT: RefCell<Option<LayoutCache>> = const { RefCell::new(None) };
}

fn open_epub(data: &[u8]) -> Option<boko::Book> {
    // Same zip-bomb guard as the Kindle importer, before the parser inflates anything.
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).ok()?;
    if zip.len() > MAX_ASSETS {
        return None;
    }
    let mut total = 0u64;
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).ok()?;
        total = total.saturating_add(entry.size());
        if total > MAX as u64 || entry.size() > MAX_ASSET as u64 {
            return None;
        }
    }
    drop(zip);
    let book = boko::Book::from_bytes(data, boko::Format::Epub).ok()?;
    (!book.spine().is_empty()).then_some(book)
}

fn spine_paths(book: &boko::Book) -> Option<Vec<String>> {
    let mut paths: Vec<String> = Vec::new();
    for item in book.spine() {
        let path = book.source_id(item.id)?;
        if paths.last().is_some_and(|p| p == path) {
            continue;
        }
        paths.push(path.to_owned());
        if paths.len() >= MAX_SECTIONS {
            break;
        }
    }
    (!paths.is_empty()).then_some(paths)
}

type LayoutKey = ([u8; 32], u32, u32);

/// Owned by one live preview, never shared across books or comparison panes.
#[derive(Default)]
pub struct Renderer {
    warm: Option<Box<Layout>>,
}

struct Layout {
    key: LayoutKey,
    session: Session,
    paths: Vec<String>,
    retain: bool,
}

impl Renderer {
    pub(super) fn normalized_page(
        &mut self,
        input: (&str, &[u8]),
        index: usize,
        w: u32,
        h: u32,
        progress: &dyn Fn(Option<&[u8]>) -> bool,
        normalize: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Option<(Vec<u8>, usize)> {
        if !(MIN_W..=MAX_W).contains(&w) || !(MIN_H..=MAX_H).contains(&h) {
            return None;
        }
        // Domain-separate adapters and native ZIP inputs. Never key on a path
        // or user-supplied identifier.
        let (format, bytes) = input;
        let hash = Sha256::new()
            .chain_update(b"proof:")
            .chain_update(format.as_bytes())
            .chain_update([0])
            .chain_update(bytes)
            .finalize();
        flow_page(self, (hash.into(), w, h), index, progress, || {
            let epub = normalize()?;
            (epub.len() <= MAX && epub.starts_with(b"PK\x03\x04")).then_some(Cow::Owned(epub))
        })
    }

    fn park(&mut self, layout: Box<Layout>) {
        if layout.retain && layout.session.timeout.send(IDLE_SECS).is_ok() {
            self.warm = Some(layout);
        }
    }
}

impl Layout {
    fn open(data: &[u8], key: LayoutKey) -> Option<Box<Self>> {
        let book = open_epub(data)?;
        let paths = spine_paths(&book)?;
        let mut s = Session::start(super::helpers::layout()?, &[], true, FLOW_SECS)?;
        // The same stream the reader sends: header, then (name, bytes) for every asset.
        let files = book.list_assets();
        if files.len() > MAX_ASSETS {
            return None;
        }
        let sections: Vec<_> = paths
            .iter()
            .enumerate()
            .map(|(i, p)| json!([p, "", format!("Section {}", i + 1)]))
            .collect();
        let header = json!({"sections":sections,"count":files.len()});
        s.frame(header.to_string().as_bytes())?;
        let mut left = MAX;
        for name in files {
            let bytes = book.load_asset(name).ok()?;
            if name.len() > 65535 || bytes.len() > MAX_ASSET || bytes.len() > left {
                return None;
            }
            left -= bytes.len();
            s.frame(name.as_bytes())?;
            s.frame(&bytes)?;
        }
        drop(book);
        s.frame(include_bytes!("../layout.js"))?;

        Some(Box::new(Self {
            key,
            session: s,
            paths,
            retain: MAX - left <= MAX_RETAINED_ASSETS,
        }))
    }
    fn ask(&mut self, section: usize, op: &str, delta: usize) -> Option<(Value, Vec<u8>)> {
        let (_, w, h) = self.key;
        let s = &mut self.session;
        let mut msg = json!({"marks":[],"pick":null,"targets":[],"w":w,"h":h,
            "path":self.paths[section],"fragment":"","style":STYLE,"anchor":0,"legacy":0,
            "quote":"","op":op,"delta":delta,"section":section});
        // The preview envelope returns just JSON, without a compositor
        // wait or pixel transfer. layout.js still measures the same CSS.
        if op == "count" {
            msg["op"] = json!("preview");
            msg["countOnly"] = json!(true);
        }
        s.line(&msg.to_string())?;
        let info = s.report()?;
        if op == "count" {
            info["count"].as_u64()?;
            return Some((info, Vec::new()));
        }
        let rgba = s.pixels(w, h)?;
        Some((info, rgba))
    }
    fn render(&mut self, index: usize, counts: &[usize]) -> Option<Vec<u8>> {
        if counts.len() != self.paths.len() {
            return None;
        }
        let (mut base, mut found) = (0, None);
        for (i, n) in counts.iter().enumerate() {
            if index < base + n {
                found = Some((i, index - base));
                break;
            }
            base += n;
        }
        let (section, k) = found?;
        // Absolute positioning avoids briefly scrolling to the chapter start
        // and capturing that unnecessary intermediate frame on every turn.
        let (info, rgba) = self.ask(section, "proof", k)?;
        (info["page"].as_u64()? == k as u64 + 1).then_some(rgba)
    }
}

fn flow_page<'a>(
    renderer: &mut Renderer,
    key: LayoutKey,
    index: usize,
    progress: &dyn Fn(Option<&[u8]>) -> bool,
    load: impl FnOnce() -> Option<Cow<'a, [u8]>>,
) -> Option<(Vec<u8>, usize)> {
    if renderer.warm.as_ref().is_some_and(|l| l.key != key) {
        renderer.warm = None;
    }
    let known = LAYOUT.with_borrow(|slot| {
        let layout = slot.as_ref().filter(|cache| cache.key == key)?;
        let frame = layout
            .frames
            .iter()
            .find(|(i, _)| *i == index)
            .map(|(_, rgba)| rgba.clone());
        Some((layout.counts.clone(), frame))
    });
    let known = match known {
        Some((counts, Some(frame))) => return Some((frame, counts.iter().sum())),
        Some((counts, None)) if index >= counts.iter().sum::<usize>() => return None,
        Some((counts, None)) => Some(counts),
        None => None,
    };
    let pages_of =
        |info: &Value| (info["count"].as_u64().unwrap_or(1) as usize).clamp(1, MAX_SECTION_PAGES);

    // A warm helper owns exactly one immutable archive. On expiry or pipe
    // failure discard it and retry once from the verified bytes.
    if let Some(counts) = known {
        let warm = renderer.warm.take().and_then(|mut layout| {
            layout.session.timeout.send(FLOW_SECS).ok()?;
            let rgba = layout.render(index, &counts)?;
            Some((layout, rgba))
        });
        let (layout, rgba) = if let Some(result) = warm {
            result
        } else {
            if !progress(None) {
                return None;
            }
            let mut layout = Layout::open(&load()?, key)?;
            let rgba = layout.render(index, &counts)?;
            (layout, rgba)
        };
        if counts.iter().sum::<usize>() > 1 {
            renderer.park(layout);
        }
        LAYOUT.with_borrow_mut(|slot| {
            if let Some(cache) = slot.as_mut().filter(|c| c.key == key) {
                cache.remember(index, &rgba);
            }
        });
        return Some((rgba, counts.iter().sum()));
    }
    renderer.warm = None;
    let mut layout = Layout::open(&load()?, key)?;
    let sections = layout.paths.len();
    // Unknown counts: lay out each document once. The frame for the target page comes
    // from the document that contains it (one extra turn when it is not its first page).
    let started = Instant::now();
    let (mut counts, mut base, mut hit) = (Vec::new(), 0usize, None);
    for section in 0..sections {
        if started.elapsed() > Duration::from_secs(COUNT_SECS) {
            break;
        }
        if !progress(None) {
            return None;
        }
        let op = if hit.is_some() { "count" } else { "start" };
        let (info, rgba) = layout.ask(section, op, 0)?;
        let n = pages_of(&info);
        if hit.is_none() && index >= base && index < base + n {
            let k = index - base;
            hit = Some(if k == 0 {
                rgba
            } else {
                let (info, rgba) = layout.ask(section, "proof", k)?;
                if info["page"].as_u64()? != k as u64 + 1 {
                    return None;
                }
                rgba
            });
            if section + 1 < sections && !progress(hit.as_deref()) {
                return None;
            }
        }
        counts.push(n);
        base += n;
    }
    let complete = counts.len() == sections;
    // Past the deadline, assume one page for each document that was never measured.
    let total = base + (sections - counts.len());
    let rgba = hit?;
    if complete {
        if total > 1 {
            renderer.park(layout);
        }
        let mut layout = LayoutCache {
            key,
            counts,
            frames: VecDeque::new(),
        };
        layout.remember(index, &rgba);
        LAYOUT.set(Some(layout));
    }
    Some((rgba, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progressive_page_matches_full_layout_and_cancel_does_not_cache_partial_counts() {
        use std::{cell::RefCell, sync::atomic::AtomicBool};
        if crate::catalog::helpers::layout().is_none() {
            return;
        }
        let story = b"Chapter 1\n\nFirst island.\n\nChapter 2\n\nSecond island.\n\nChapter 3\n\nHome again.";
        let data = crate::catalog::rebuild::text(
            story,
            &json!({"headings":true}),
            &AtomicBool::new(false),
        )
        .unwrap();
        let early = RefCell::new(None);
        let render = |finish: bool| {
            page_with_progress(
                &mut Renderer::default(),
                &data,
                "epub",
                0,
                450,
                600,
                &|frame| {
                    if let Some(rgba) = frame {
                        early.replace(Some(rgba.to_vec()));
                        return finish;
                    }
                    true
                },
            )
        };
        assert!(render(false).is_none());
        assert!(early.take().is_some());
        let (first, total) = render(true).unwrap();
        assert_eq!(total, 3);
        assert!(early.take().unwrap() == first);
        let (last, n) = page(&data, "epub", total - 1, 450, 600).unwrap();
        assert_eq!(n, total);
        assert!(last != first);
        let (again, n) = page(&data, "epub", 0, 450, 600).unwrap();
        assert!(again == first && n == total);
        // Independently measure all sections with pixel capture, bypassing the cache.
        LAYOUT.set(None);
        let (full, n) = page(&data, "epub", total - 1, 450, 600).unwrap();
        assert_eq!(n, total);
        assert!(full == last);
    }

    #[test]
    fn live_renderer_reuses_one_book_only_and_matches_fresh_pages() {
        if crate::catalog::helpers::layout().is_none() {
            return;
        }
        let book = |title: &str| {
            let mut story = String::new();
            for chapter in 1..=3 {
                story.push_str(&format!("Chapter {chapter}\n\n"));
                for line in 1..=20 {
                    story.push_str(&format!(
                        "{title}, island {chapter}. Line {line} of the voyage across the ocean.\n\n"
                    ));
                }
            }
            crate::catalog::rebuild::text(
                story.as_bytes(),
                &json!({"headings":true}),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap()
        };
        let a = book("North");
        let b = book("South");
        let mut live = Renderer::default();
        let render = |r: &mut Renderer, data: &[u8], i| {
            page_with_progress(r, data, "epub", i, 450, 600, &|_| true).unwrap()
        };
        let (first, total) = render(&mut live, &a, 0);
        let pid = live.warm.as_ref().unwrap().session.pid;
        let boundary = LAYOUT.with_borrow(|c| c.as_ref().unwrap().counts[0]);
        assert!(boundary > 2);
        for i in [1, 2, boundary, boundary + 1, total - 1, 1] {
            let (warm, n) = render(&mut live, &a, i);
            assert_eq!(n, total);
            assert_eq!(live.warm.as_ref().unwrap().session.pid, pid);
            LAYOUT.with_borrow_mut(|c| c.as_mut().unwrap().frames.clear());
            let (fresh, n) = page(&a, "epub", i, 450, 600).unwrap();
            assert_eq!(n, total);
            assert!(warm == fresh, "live pixels differed on page {i}");
        }
        let (other, _) = render(&mut live, &b, 0);
        assert_ne!(pid, live.warm.as_ref().unwrap().session.pid);
        assert!(first != other);
        let (restored, _) = render(&mut live, &a, 0);
        assert!(restored == first);
    }

    #[test]
    fn page_turn_reuses_normalization_but_format_changes_invalidate_it() {
        if crate::catalog::helpers::layout().is_none() {
            return;
        }
        let mut renderer = Renderer::default();
        let text = b"Chapter 1\n\nThe pier.\n\nChapter 2\n\nThe lighthouse.";
        let (_, total) = renderer
            .normalized_page(("txt", text), 0, 450, 600, &|_| true, || {
                crate::catalog::rebuild::text(
                    text,
                    &json!({"headings":true}),
                    &std::sync::atomic::AtomicBool::new(false),
                )
                .ok()
            })
            .unwrap();
        assert_eq!(total, 2);
        let (_, n) = renderer
            .normalized_page(("txt", text), 1, 450, 600, &|_| true, || {
                panic!("normalized twice")
            })
            .unwrap();
        assert_eq!(n, total);
        assert!(
            renderer
                .normalized_page(("html", text), 0, 450, 600, &|_| true, || None)
                .is_none()
        );
        assert!(renderer.warm.is_none());
    }

    #[test]
    fn preview_frames_follow_content_and_canvas() {
        use std::sync::atomic::AtomicBool;
        if crate::catalog::helpers::layout().is_none() {
            return;
        }
        let cancel = AtomicBool::new(false);
        let original = crate::catalog::rebuild::text(
            b"The lighthouse keeper opened the window.",
            &json!({}),
            &cancel,
        )
        .unwrap();
        let restyled = crate::catalog::restyle::apply(
            &original,
            &json!({"style":"custom","font_size":145,"color":"#990000"}),
            &cancel,
        )
        .unwrap();
        let (first, _) = page(&original, "epub", 0, 450, 600).unwrap();
        let (changed, _) = page(&restyled, "epub", 0, 450, 600).unwrap();
        assert!(changed != first);
        let (resized, _) = page(&restyled, "epub", 0, 600, 450).unwrap();
        assert!(resized != changed);
        assert!(page(&restyled, "epub", 100, 600, 450).is_none());
        let (restored, _) = page(&original, "epub", 0, 450, 600).unwrap();
        assert!(restored == first);
    }

    #[test]
    fn rejects_bad_requests() {
        let pdf = b"%PDF-1.4\n";
        assert!(page(pdf, "pdf", 0, 10, 10).is_none());
        assert!(page(pdf, "pdf", 0, 5000, 400).is_none());
        assert!(page(b"", "pdf", 0, 400, 400).is_none());
        assert!(page(b"junk", "epub", 0, 400, 400).is_none());
        assert!(page(pdf, "cbz", 0, 400, 400).is_none());
        assert!(page(pdf, "txt", 0, 400, 400).is_none());
    }

    #[test]
    fn centers_and_flattens() {
        // One half-transparent black pixel in a 3x3 canvas lands in the middle over white.
        let out = center(&[0, 0, 0, 128], 1, 1, 3, 3);
        assert_eq!(out.len(), 36);
        assert_eq!(&out[16..20], &[127, 127, 127, 255]);
        assert_eq!(&out[0..4], &[255, 255, 255, 255]);
    }
}
