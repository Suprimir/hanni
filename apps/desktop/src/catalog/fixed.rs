//! PDF and comic decoders live in separate processes. No file paths or document actions cross
//! the protocol; the renderer sees the same verified bytes as search.
use super::{Error, Result, lettering::Lettering};
use serde_json::Value;
use std::{
    io::{Read, Seek, Write},
    path::PathBuf,
    process::{Child, Stdio},
    sync::{Arc, Mutex, atomic::AtomicBool},
};
pub const MAX: u64 = 256 << 20;
pub const MAX_CBZ: u64 = 1 << 30;
pub const MAX_CBZ_UNPACKED: u64 = 2 << 30;

pub(super) fn limit(path: &std::path::Path) -> u64 {
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("cbz"))
    {
        MAX_CBZ
    } else {
        MAX
    }
}

pub(super) fn frame_limit(data: &[u8]) -> usize {
    if data.starts_with(b"PK\x03\x04") {
        MAX_CBZ as usize
    } else {
        MAX as usize
    }
}

// One snapshot lives in the helper. Clones share the same request/response
// lock so a thumbnail batch cannot consume a viewport frame, or vice versa.
#[derive(Clone)]
enum Source {
    Bytes(Arc<Vec<u8>>),
    Reader(Arc<ComicSession>),
}

struct ComicSession {
    path: PathBuf,
    size: u64,
    hash: String,
    reader: Mutex<Option<ComicReader>>,
    lettering: Lettering,
}

impl ComicSession {
    fn request<T>(&self, msg: &Value, read: impl FnOnce(&mut dyn Read) -> Result<T>) -> Result<T> {
        let mut slot = self.reader.lock().map_err(|_| Error::Comic)?;
        // A failed response may leave a partial frame in the pipe. Discard
        // that process; the next request opens and verifies a fresh snapshot.
        let mut reader = match slot.take() {
            Some(reader) => reader,
            None => ComicReader::open(&self.path, self.size, &self.hash)?.0,
        };
        let response = reader.request(msg, read)?;
        *slot = Some(reader);
        Ok(response)
    }
}

struct ComicReader(Child);

impl Drop for ComicReader {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl ComicReader {
    fn open(path: &std::path::Path, size: u64, hash: &str) -> Result<(Self, Value)> {
        if size > limit(path) {
            return Err(Error::Comic);
        }
        let mut file = std::fs::File::open(path)?;
        if file.metadata()?.len() != size {
            return Err(Error::Damaged);
        }
        let mut reader = ComicReader(
            crate::helper_command(helper(true).ok_or(Error::ComicEngine)?)
                .arg("reader")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| Error::ComicEngine)?,
        );
        let input = reader.0.stdin.as_mut().unwrap();
        input.write_all(&(size as u32).to_be_bytes())?;
        // The helper waits for approval before parsing. On mismatch Drop
        // terminates it, including when a file changed size during the read.
        let (actual, digest) =
            super::import::fingerprint_to(Read::by_ref(&mut file).take(size), &mut *input)?;
        if actual != size || digest != hash || file.read(&mut [0])? != 0 {
            return Err(Error::Damaged);
        }
        input.write_all(&[1])?;
        let info = report(reader.0.stdout.as_mut().unwrap()).map_err(|_| Error::Comic)?;
        Ok((reader, info))
    }

    fn request<T>(
        &mut self,
        msg: &Value,
        read: impl FnOnce(&mut dyn Read) -> Result<T>,
    ) -> Result<T> {
        writeln!(self.0.stdin.as_mut().unwrap(), "{msg}")?;
        read(self.0.stdout.as_mut().unwrap())
    }
}

#[derive(Clone)]
pub struct Document {
    pub comic: bool,
    pub rtl: bool,
    source: Source,
    pub pages: usize,
    pub title: String,
    pub author: Option<String>,
}
pub fn helper(comic: bool) -> Option<PathBuf> {
    if comic {
        super::helpers::executable("hanni-comic", option_env!("HANNI_COMIC_BUILD"))
    } else {
        super::helpers::executable("hanni-pdf", None)
    }
}
pub fn comic(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("cbz") || s.eq_ignore_ascii_case("cbr"))
}
pub fn bytes(input: impl Read, path: &std::path::Path) -> Result<Vec<u8>> {
    let max = limit(path);
    let mut data = Vec::new();
    input.take(max + 1).read_to_end(&mut data)?;
    validate(&data, data.len() as u64, path)?;
    Ok(data)
}

fn validate(header: &[u8], size: u64, path: &std::path::Path) -> Result<()> {
    if comic(path) {
        let rar = path.extension().unwrap().eq_ignore_ascii_case("cbr");
        if size > limit(path)
            || !header.starts_with(if rar { b"Rar!\x1a\x07" } else { b"PK\x03\x04" })
        {
            return Err(Error::Comic);
        }
    } else if size > MAX || !header.starts_with(b"%PDF-") {
        return Err(Error::Pdf);
    }
    Ok(())
}

// Import and cover scans only need the helper's reply, not a retained copy.
fn file_request<T>(
    file: &mut std::fs::File,
    path: &std::path::Path,
    mode: &str,
    read: impl FnOnce(&mut dyn Read) -> Result<T>,
) -> Result<T> {
    file.rewind()?;
    let size = file.metadata()?.len();
    let mut header = [0; 6];
    if size >= 6 {
        file.read_exact(&mut header)?;
        file.rewind()?;
    }
    validate(&header, size, path)?;
    send(comic(path), mode, 0, file, size, read)
}

pub fn file_cover(path: &std::path::Path) -> Result<image::RgbaImage> {
    let mut file = std::fs::File::open(path)?;
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("cbz"))
    {
        let size = file.metadata()?.len();
        return cbz_preview(&mut file, size).map(|(_, image)| image);
    }
    file_request(&mut file, path, "cover", image)
}

// For a one-shot CBZ scan, inherit the read-only handle, never the path.
// The interactive reader still receives the verified snapshot over its pipe.
pub(super) fn cbz_preview(
    file: &mut std::fs::File,
    size: u64,
) -> Result<(hanni_core::Preview, image::RgbaImage)> {
    if !(4..=MAX_CBZ).contains(&size) {
        return Err(Error::Comic);
    }
    file.rewind()?;
    let mut child = crate::helper_command(helper(true).ok_or(Error::ComicEngine)?)
        .arg("import")
        .arg(size.to_string())
        .stdin(Stdio::from(file.try_clone()?))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::ComicEngine)?;
    let result = (|| {
        let mut out = child.stdout.take().unwrap();
        let info = report(&mut out)?;
        Ok((metadata(&info), image(&mut out)?))
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    if !child.wait()?.success() {
        return Err(Error::Comic);
    }
    result
}

pub(super) fn preview(
    file: &mut std::fs::File,
    path: &std::path::Path,
) -> Result<hanni_core::Preview> {
    let info = file_request(file, path, "info", report)?;
    Ok(metadata(&info))
}

fn metadata(info: &Value) -> hanni_core::Preview {
    hanni_core::Preview {
        title: info["title"].as_str().unwrap_or_default().to_string(),
        author: info["author"]
            .as_str()
            .filter(|v| !v.is_empty())
            .map(String::from),
    }
}

fn request<T>(
    data: &[u8],
    mode: &str,
    start: usize,
    read: impl FnOnce(&mut dyn Read) -> Result<T>,
) -> Result<T> {
    if data.len() > frame_limit(data) {
        return Err(if data.starts_with(b"%PDF-") {
            Error::Pdf
        } else {
            Error::Comic
        });
    }
    let comic = !data.starts_with(b"%PDF-");
    send(comic, mode, start, data, data.len() as u64, read)
}

fn send<T>(
    comic: bool,
    mode: &str,
    start: usize,
    data: impl Read,
    size: u64,
    read: impl FnOnce(&mut dyn Read) -> Result<T>,
) -> Result<T> {
    let missing = || {
        if comic {
            Error::ComicEngine
        } else {
            Error::PdfEngine
        }
    };
    let mut child = crate::helper_command(helper(comic).ok_or_else(missing)?)
        .arg(mode)
        .arg(start.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| missing())?;
    let result = (|| {
        let mut input = child.stdin.take().unwrap();
        input.write_all(&(size as u32).to_be_bytes())?;
        if std::io::copy(&mut data.take(size), &mut input)? != size {
            return Err(Error::Damaged);
        }
        drop(input);
        read(&mut child.stdout.take().unwrap())
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    if !child.wait()?.success() {
        return Err(if comic { Error::Comic } else { Error::Pdf });
    }
    result
}
fn report(out: &mut dyn Read) -> Result<Value> {
    let mut len = [0; 4];
    out.read_exact(&mut len)?;
    let n = u32::from_be_bytes(len) as usize;
    if n > 2 << 20 {
        return Err(Error::Pdf);
    }
    let mut json = vec![0; n];
    out.read_exact(&mut json)?;
    serde_json::from_slice(&json).map_err(|_| Error::Pdf)
}
fn image(out: &mut dyn Read) -> Result<image::RgbaImage> {
    let info = report(out)?;
    let w = info["w"].as_u64().unwrap_or(0);
    let h = info["h"].as_u64().unwrap_or(0);
    if !(1..=380).contains(&w) || !(1..=570).contains(&h) {
        return Err(Error::Pdf);
    }
    let mut img = image::RgbaImage::new(w as u32, h as u32);
    out.read_exact(&mut img)?;
    Ok(img)
}
pub fn cover(input: impl Read, path: &std::path::Path) -> Result<image::RgbaImage> {
    request(&bytes(input, path)?, "cover", 0, image)
}
impl Document {
    pub(super) fn reader(
        path: &std::path::Path,
        size: u64,
        hash: &str,
        library: &std::path::Path,
    ) -> Result<Self> {
        let (reader, info) = ComicReader::open(path, size, hash)?;
        let session = ComicSession {
            path: path.to_owned(),
            size,
            hash: hash.to_owned(),
            reader: Mutex::new(Some(reader)),
            lettering: Lettering::new(library, hash),
        };
        Self::from_info(info, true, Source::Reader(Arc::new(session)))
    }

    pub fn open(data: Vec<u8>) -> Result<Self> {
        let info = request(&data, "info", 0, report)?;
        Self::from_info(
            info,
            !data.starts_with(b"%PDF-"),
            Source::Bytes(Arc::new(data)),
        )
    }

    fn from_info(info: Value, comic: bool, source: Source) -> Result<Self> {
        let pages = info["pages"]
            .as_u64()
            .filter(|n| (1..=10000).contains(n))
            .ok_or(if comic { Error::Comic } else { Error::Pdf })? as usize;
        let meta = metadata(&info);
        Ok(Self {
            comic,
            rtl: info["rtl"] == true,
            source,
            pages,
            title: meta.title,
            author: meta.author,
        })
    }
    pub(super) fn bytes(&self) -> Result<&[u8]> {
        match &self.source {
            Source::Bytes(bytes) => Ok(bytes),
            Source::Reader(_) => Err(Error::Invalid),
        }
    }

    fn comic(&self) -> Result<&ComicSession> {
        match &self.source {
            Source::Reader(reader) => Ok(reader),
            Source::Bytes(_) => Err(Error::Invalid),
        }
    }

    /// Read the lettering on one page with local OCR and keep it beside the library.
    /// Returns the number of separate texts found. The archive is not modified.
    pub fn recognize(&self, page: usize, languages: &str, cancel: &AtomicBool) -> Result<usize> {
        if page >= self.pages {
            return Err(Error::Invalid);
        }
        let comic = self.comic()?;
        let msg = serde_json::json!({"op":"pixels","section":page});
        let image = comic.request(&msg, |out| {
            let info = report(out)?;
            let [w, h] = ["w", "h"].map(|key| info[key].as_u64().unwrap_or(0));
            if w == 0 || h == 0 || w > 1900 || h > 30000 || w * h > 16_000_000 {
                return Err(Error::Comic);
            }
            let mut data = vec![0; (w * h * 4) as usize];
            out.read_exact(&mut data)?;
            super::plates::Raster::from_rgba(w as u32, h as u32, &data).ok_or(Error::Comic)
        })?;
        comic.lettering.recognize(page, &image, languages, cancel)
    }

    /// Read every page not yet read with these languages, from `start` to the end and then
    /// the ones before it. Each page is kept as soon as it is read, so a cancelled run
    /// continues where it stopped. `progress` gets the page just read and how many are
    /// done. Returns how many pages could not be read.
    pub fn recognize_all(
        &self,
        start: usize,
        languages: &str,
        cancel: &AtomicBool,
        mut progress: impl FnMut(Option<usize>, usize),
    ) -> Result<usize> {
        let comic = self.comic()?;
        let start = start.min(self.pages);
        let todo: Vec<_> = (start..self.pages)
            .chain(0..start)
            .filter(|&i| !comic.lettering.has(i, languages))
            .collect();
        let mut done = self.pages - todo.len();
        progress(None, done);
        let (mut failed, mut streak) = (0, 0);
        for &page in &todo {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            match self.recognize(page, languages, cancel) {
                Ok(_) => streak = 0,
                Err(e @ (Error::Cancelled | Error::Io(_) | Error::ComicEngine)) => return Err(e),
                Err(e) => {
                    failed += 1;
                    streak += 1;
                    // One bad page is skipped; a broken setup is not worth 200 attempts.
                    if streak == 3 || failed == todo.len() {
                        return Err(e);
                    }
                }
            }
            done += 1;
            progress(Some(page), done);
        }
        Ok(failed)
    }

    /// Correct the recognized text under a mark, or write the text of an area without
    /// any. It is kept when the page is recognized again.
    pub fn correct_text(&self, page: usize, areas: &[[f32; 4]], text: &str) -> Result<()> {
        if page >= self.pages || text.chars().count() > 4096 {
            return Err(Error::Invalid);
        }
        self.comic()?.lettering.correct(page, areas, text)
    }

    /// The text `correct_text` would replace; empty where there is none.
    pub fn correctable_text(&self, page: usize, areas: &[[f32; 4]]) -> String {
        self.comic()
            .map(|c| c.lettering.correctable(page, areas))
            .unwrap_or_default()
    }

    /// The current text under a mark.
    pub fn marked_text(&self, page: usize, areas: &[[f32; 4]]) -> String {
        self.comic()
            .map(|c| c.lettering.quote(page, areas))
            .unwrap_or_default()
    }

    /// Search the pages read so far. `skipped` counts the ones without text yet.
    pub fn find_text(&self, query: &str) -> super::notebook::Matches {
        self.comic()
            .map(|c| c.lettering.find(self.pages, query))
            .unwrap_or_default()
    }

    /// Whether all pages on the last frame have been read.
    pub fn text_ready(&self) -> bool {
        self.comic().is_ok_and(|c| c.lettering.ready())
    }

    /// Text positions on the last frame, in its pixels.
    pub fn text_outlines(&self) -> Vec<[f32; 4]> {
        self.comic()
            .map(|c| c.lettering.outlines())
            .unwrap_or_default()
    }

    pub fn comic_frame(&self, msg: &Value) -> Result<(Value, Vec<u8>)> {
        let reader = self.comic()?;
        if msg["op"] == "preview" {
            return Ok((reader.lettering.preview(msg), vec![]));
        }
        if matches!(msg["op"].as_str(), Some("thumb" | "pixels"))
            || msg["section"]
                .as_u64()
                .is_some_and(|i| i >= self.pages as u64)
        {
            return Err(Error::Invalid);
        }
        let (mut info, mut frame) =
            reader.request(msg, |out| super::publisher::read_frame(out, msg))?;
        reader.lettering.annotate(msg, &mut info, &mut frame)?;
        Ok((info, frame))
    }

    pub fn thumbs(&self, start: usize) -> Result<Vec<image::RgbaImage>> {
        if start >= self.pages {
            return Err(Error::Invalid);
        }
        let read = |out: &mut dyn Read| {
            (start..(start + 6).min(self.pages))
                .map(|_| image(out))
                .collect()
        };
        match &self.source {
            Source::Bytes(bytes) => request(bytes, "thumb", start, read),
            Source::Reader(reader) => {
                reader.request(&serde_json::json!({"op":"thumb","section":start}), read)
            }
        }
    }
    /// The text of each page, or None where it cannot be read.
    pub(super) fn text(&self, mut page: impl FnMut(usize, Option<&str>)) -> Result<()> {
        if self.comic {
            return Err(Error::Comic);
        }
        request(self.bytes()?, "text", 0, |out| {
            for i in 0..self.pages {
                let info = report(out)?;
                page(i, info["text"].as_str());
            }
            Ok(())
        })
    }
}

/// A line of the contents of a PDF.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Heading {
    pub title: String,
    pub level: usize,
    /// A page and a point in fractions of it, if the heading goes anywhere.
    pub place: Option<(usize, f32, f32)>,
}

/// The reader's viewport of a PDF. A page can still take the helper down, for example when it asks
/// for too much memory. The next request starts another one where the last good page was.
pub struct PdfView {
    doc: Document,
    helper: Option<PdfHelper>,
    good: Option<Value>,
}

struct PdfHelper(Child);

impl Drop for PdfHelper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl PdfHelper {
    fn open(data: &[u8]) -> Result<Self> {
        let mut helper = Self(
            crate::helper_command(helper(false).ok_or(Error::PdfEngine)?)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| Error::PdfEngine)?,
        );
        let input = helper.0.stdin.as_mut().unwrap();
        input.write_all(&(data.len() as u32).to_be_bytes())?;
        input.write_all(data)?;
        Ok(helper)
    }

    fn ask(&mut self, msg: &Value) -> Result<(Value, Vec<u8>)> {
        writeln!(self.0.stdin.as_mut().unwrap(), "{msg}")?;
        super::publisher::read_frame(self.0.stdout.as_mut().unwrap(), msg)
    }
}

impl PdfView {
    pub fn new(doc: Document) -> Self {
        Self {
            doc,
            helper: None,
            good: None,
        }
    }

    pub fn frame(&mut self, msg: &Value) -> Result<(Value, Vec<u8>)> {
        // Taken until it answers, so a failed one is dropped.
        let mut helper = match self.helper.take() {
            Some(helper) => helper,
            None => {
                let mut helper = PdfHelper::open(self.doc.bytes()?)?;
                if let Some(good) = &self.good {
                    helper.ask(good)?;
                }
                helper
            }
        };
        let (info, pixels) = helper.ask(msg)?;
        self.helper = Some(helper);
        if !matches!(msg["op"].as_str(), Some("preview" | "select" | "contents")) {
            let mut good = msg.clone();
            good["op"] = "layout".into();
            good["section"] = info["section"].clone();
            good["anchor"] = info["anchor"].clone();
            good["style"][3] = info["pan"].clone();
            good["target"] = Value::Null;
            self.good = Some(good);
        }
        Ok((info, pixels))
    }
}
