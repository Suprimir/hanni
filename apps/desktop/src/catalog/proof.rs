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
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    io::{Cursor, Read, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError},
    },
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
/// the requested size, one screen per page. Limits: inputs up to 256 MiB, canvases from
/// 120x100 to 4096x4096, at most 10,000 fixed pages and 512 EPUB spine documents (pages
/// of later documents are unreachable and uncounted).
pub fn page(
    data: &[u8],
    format: &str,
    index: usize,
    width: u32,
    height: u32,
) -> Option<(Vec<u8>, usize)> {
    if !(MIN_W..=MAX_W).contains(&width)
        || !(MIN_H..=MAX_H).contains(&height)
        || data.is_empty()
        || data.len() > MAX
    {
        return None;
    }
    match format.to_ascii_lowercase().as_str() {
        "pdf" if data.starts_with(b"%PDF-") => fixed_page(data, index, width, height),
        "cbz" if data.starts_with(b"PK\x03\x04") => fixed_page(data, index, width, height),
        "cbr" if data.starts_with(b"Rar!\x1a\x07") => fixed_page(data, index, width, height),
        "epub" | "kepub" if data.starts_with(b"PK\x03\x04") => {
            flow_page(data, index, width, height)
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Helper process plumbing

struct Session {
    child: Arc<Mutex<Child>>,
    input: ChildStdin,
    output: ChildStdout,
    _stop: mpsc::Sender<()>,
}
impl Session {
    fn start(path: PathBuf, args: &[&str], layout: bool, secs: u64) -> Option<Self> {
        let mut cmd = Command::new(path);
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
                    "--disable-gpu --disable-background-networking --disable-component-update --disable-breakpad",
                );
        }
        let mut child = cmd.spawn().ok()?;
        let input = child.stdin.take()?;
        let output = child.stdout.take()?;
        let child = Arc::new(Mutex::new(child));
        let (stop, wait) = mpsc::channel::<()>();
        let watched = child.clone();
        std::thread::spawn(move || {
            // Dropping the session disconnects the channel, which is not a timeout.
            if let Err(RecvTimeoutError::Timeout) = wait.recv_timeout(Duration::from_secs(secs)) {
                let mut c = watched.lock().unwrap_or_else(|e| e.into_inner());
                let _ = c.kill();
            }
        });
        Some(Self {
            child,
            input,
            output,
            _stop: stop,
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
impl Drop for Session {
    fn drop(&mut self) {
        let mut c = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = c.kill();
        let _ = c.wait();
    }
}

// ---------------------------------------------------------------------------
// Fixed layout

fn fixed_page(data: &[u8], index: usize, w: u32, h: u32) -> Option<(Vec<u8>, usize)> {
    // `Document::open` validates the bytes in the isolated helper and reports page count.
    let doc = fixed::Document::open(data.to_vec()).ok()?;
    if index >= doc.pages {
        return None;
    }
    let path = fixed::helper(doc.comic)?;
    if doc.comic {
        // The comic view protocol paints one JSON request into one full RGBA frame.
        let mut s = Session::start(path, &[], false, FIXED_SECS)?;
        s.frame(data)?;
        // [original, fit, zoom, pan, reverse, spread]: fit the whole page, no spread.
        let msg = json!({"op":"layout","w":w,"h":h,"section":index,"anchor":0,
            "style":[0,1,100,0,0,0]});
        s.line(&msg.to_string())?;
        s.report()?;
        let rgba = s.pixels(w, h)?;
        return Some((rgba, doc.pages));
    }
    // PDF batch service: "render N W H SPLIT" returns a raster fitted inside the box.
    let mut s = Session::start(path, &["batch"], false, FIXED_SECS)?;
    s.frame(data)?;
    s.line(&format!("render {index} {w} {h} 0"))?;
    let info = s.report()?;
    let (iw, ih) = (info["w"].as_u64()?, info["h"].as_u64()?);
    if iw == 0 || ih == 0 || iw > w as u64 || ih > h as u64 {
        return None;
    }
    let src = s.pixels(iw as u32, ih as u32)?;
    Some((center(&src, iw as u32, ih as u32, w, h), doc.pages))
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

/// Page counts per spine document, kept for the last book and canvas so stepping through
/// pages costs one document layout instead of a full recount.
static COUNTS: Mutex<Option<(u64, Vec<usize>)>> = Mutex::new(None);

fn layout_helper() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let installed = exe.with_file_name("hanni-layout");
    if installed.is_file() {
        return Some(installed);
    }
    let dir = exe.parent()?;
    let root = if dir.ends_with("deps") {
        dir.parent()?
    } else {
        dir
    };
    option_env!("HANNI_PUBLISHER_BUILD")
        .map(PathBuf::from)
        .filter(|p| p.starts_with(root.join("build")) && p.is_file())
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

fn key(data: &[u8], w: u32, h: u32) -> u64 {
    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    (w, h, STYLE).hash(&mut hasher);
    hasher.finish()
}

fn flow_page(data: &[u8], index: usize, w: u32, h: u32) -> Option<(Vec<u8>, usize)> {
    let book = open_epub(data)?;
    let paths = spine_paths(&book)?;
    let key = key(data, w, h);
    let known = COUNTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|(k, c)| *k == key && c.len() == paths.len())
        .map(|(_, c)| c.clone());
    if let Some(c) = &known
        && index >= c.iter().sum::<usize>()
    {
        return None;
    }

    let mut s = Session::start(layout_helper()?, &[], true, FLOW_SECS)?;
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

    let ask =
        |s: &mut Session, section: usize, op: &str, delta: usize| -> Option<(Value, Vec<u8>)> {
            let msg = json!({"marks":[],"pick":null,"targets":[],"w":w,"h":h,
            "path":paths[section],"fragment":"","style":STYLE,"anchor":0,"legacy":0,
            "quote":"","op":op,"delta":delta,"section":section});
            s.line(&msg.to_string())?;
            let info = s.report()?;
            let rgba = s.pixels(w, h)?;
            Some((info, rgba))
        };
    let pages_of =
        |info: &Value| (info["count"].as_u64().unwrap_or(1) as usize).clamp(1, MAX_SECTION_PAGES);

    if let Some(counts) = known {
        let (mut base, mut found) = (0, None);
        for (i, n) in counts.iter().enumerate() {
            if index < base + n {
                found = Some((i, index - base));
                break;
            }
            base += n;
        }
        let (section, k) = found?;
        let (_, mut rgba) = ask(&mut s, section, "start", 0)?;
        if k > 0 {
            rgba = ask(&mut s, section, "turn", k)?.1;
        }
        return Some((rgba, counts.iter().sum()));
    }

    // Unknown counts: lay out each document once. The frame for the target page comes
    // from the document that contains it (one extra turn when it is not its first page).
    let started = Instant::now();
    let (mut counts, mut base, mut hit) = (Vec::new(), 0usize, None);
    for section in 0..paths.len() {
        if started.elapsed() > Duration::from_secs(COUNT_SECS) {
            break;
        }
        let (info, rgba) = ask(&mut s, section, "start", 0)?;
        let n = pages_of(&info);
        if hit.is_none() && index >= base && index < base + n {
            let k = index - base;
            hit = Some(if k == 0 {
                rgba
            } else {
                ask(&mut s, section, "turn", k)?.1
            });
        }
        counts.push(n);
        base += n;
    }
    let complete = counts.len() == paths.len();
    // Past the deadline, assume one page for each document that was never measured.
    let total = base + (paths.len() - counts.len());
    let rgba = hit?;
    if complete {
        *COUNTS.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, counts));
    }
    Some((rgba, total))
}

#[cfg(test)]
mod tests {
    use super::*;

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
