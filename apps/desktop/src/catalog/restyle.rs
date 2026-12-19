//! Bounded, local restyling of reflowable EPUB books.
//!
//! [`apply`] takes EPUB bytes and a JSON options object and returns a new EPUB. Without
//! options the input bytes are returned unchanged. Nothing is fetched from the network
//! and the book can never name a file to read: only `font_path` and `cover_path` in the
//! options (chosen by the user) are opened.
mod css;
mod images;
mod opf;
pub(super) mod options;
mod refs;

use super::{Error, Result};
use options::{Change, Format, Generate, Options};
use refs::Redirects;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Cursor, Read, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

/// Validate a single override with the same rules used when writing the book.
pub fn valid_metadata_field(key: &str, value: &Value) -> bool {
    options::Options::parse(&serde_json::json!({"metadata":{(key):value}})).is_ok()
}

const MAX_INPUT: usize = 64 << 20;
const MAX_UNPACKED: u64 = 256 << 20;
const MAX_ENTRIES: usize = 10_000;
const MAX_FONT: u64 = 16 << 20;
const MAX_COVER: u64 = 32 << 20;
const EMBEDDED_FAMILY: &str = "Hanni Embedded";
const OBFUSCATION: [&str; 2] = [
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#RC",
];

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

struct Archive {
    entries: Vec<Option<(String, Vec<u8>)>>,
    index: HashMap<String, usize>,
    lower: HashSet<String>,
}

impl Archive {
    fn read(data: &[u8], cancel: &AtomicBool) -> Result<Self> {
        if data.len() > MAX_INPUT {
            return Err(Error::KindleLimit);
        }
        let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|_| Error::Reader)?;
        if zip.len() > MAX_ENTRIES {
            return Err(Error::KindleLimit);
        }
        let mut a = Archive {
            entries: Vec::new(),
            index: HashMap::new(),
            lower: HashSet::new(),
        };
        let mut total = 0u64;
        for i in 0..zip.len() {
            check(cancel)?;
            let file = zip.by_index(i).map_err(|_| Error::Reader)?;
            if file.is_dir() {
                continue;
            }
            let name = file.name().map_err(|_| Error::Reader)?.into_owned();
            let unsafe_name = name.is_empty()
                || name.starts_with('/')
                || name.contains(['\\', '\0'])
                || name.split('/').any(|p| p == ".." || p.is_empty());
            let link = file.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000);
            if unsafe_name || link || a.index.contains_key(&name) {
                return Err(Error::Reader);
            }
            let mut buf = Vec::new();
            file.take(MAX_UNPACKED - total + 1)
                .read_to_end(&mut buf)
                .map_err(|_| Error::Reader)?;
            total += buf.len() as u64;
            if total > MAX_UNPACKED {
                return Err(Error::KindleLimit);
            }
            a.put(&name, buf);
        }
        Ok(a)
    }

    fn get(&self, name: &str) -> Option<&[u8]> {
        self.index
            .get(name)
            .and_then(|i| self.entries[*i].as_ref())
            .map(|e| e.1.as_slice())
    }

    fn put(&mut self, name: &str, data: Vec<u8>) {
        match self.index.get(name) {
            Some(i) => self.entries[*i] = Some((name.to_string(), data)),
            None => {
                self.index.insert(name.to_string(), self.entries.len());
                self.lower.insert(name.to_ascii_lowercase());
                self.entries.push(Some((name.to_string(), data)));
            }
        }
    }

    fn remove(&mut self, name: &str) {
        if let Some(i) = self.index.remove(name) {
            self.entries[i] = None;
            self.lower.remove(&name.to_ascii_lowercase());
        }
    }

    fn names(&self) -> Vec<String> {
        self.entries.iter().flatten().map(|e| e.0.clone()).collect()
    }

    fn text(&self, name: &str) -> Option<&str> {
        self.get(name).and_then(|d| std::str::from_utf8(d).ok())
    }

    /// A path that exists nowhere in the book (compared case-insensitively).
    fn unique(&self, path: &str) -> String {
        let (stem, ext) = match path.rsplit_once('.') {
            Some((s, e)) if !e.contains('/') => (s, format!(".{e}")),
            _ => (path, String::new()),
        };
        let mut candidate = path.to_string();
        let mut n = 0;
        while self.lower.contains(&candidate.to_ascii_lowercase()) {
            n += 1;
            candidate = format!("{stem}-{n}{ext}");
        }
        candidate
    }

    fn write(&self, cancel: &AtomicBool) -> Result<Vec<u8>> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut order: Vec<&(String, Vec<u8>)> = self.entries.iter().flatten().collect();
        order.sort_by_key(|e| e.0 != "mimetype");
        for (name, data) in order {
            check(cancel)?;
            let packed = matches!(
                refs::extension(name).as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "woff" | "woff2" | "zip"
            );
            let opts = if name == "mimetype" || packed {
                stored
            } else {
                deflated
            };
            zip.start_file(name.as_str(), opts)?;
            zip.write_all(data)?;
        }
        let out = zip.finish()?.into_inner();
        if out.len() > MAX_INPUT {
            return Err(Error::KindleLimit);
        }
        Ok(out)
    }
}

fn read_local(path: &Path, max: u64) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() || meta.len() > max {
        return Err(Error::Invalid);
    }
    let mut buf = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > max || buf.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(buf)
}

fn container(a: &Archive) -> Result<String> {
    let text = a.text("META-INF/container.xml").ok_or(Error::Reader)?;
    let doc = roxmltree::Document::parse(opf::strip_bom(text)).map_err(|_| Error::Reader)?;
    let root = doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "rootfile")
        .find(|n| {
            n.attribute("media-type")
                .is_none_or(|m| m == "application/oebps-package+xml")
        })
        .and_then(|n| n.attribute("full-path"))
        .ok_or(Error::Reader)?;
    let path = refs::normalize(root).ok_or(Error::Reader)?;
    if a.get(&path).is_none() {
        return Err(Error::Reader);
    }
    Ok(path)
}

/// Paths of font-obfuscated resources; any other protection is refused.
fn protection(a: &Archive) -> Result<HashSet<String>> {
    if a.get("META-INF/rights.xml").is_some() || a.get("META-INF/sinf.xml").is_some() {
        return Err(Error::Reader);
    }
    let mut locked = HashSet::new();
    let Some(text) = a.text("META-INF/encryption.xml") else {
        return if a.get("META-INF/encryption.xml").is_some() {
            Err(Error::Reader)
        } else {
            Ok(locked)
        };
    };
    let doc = roxmltree::Document::parse(opf::strip_bom(text)).map_err(|_| Error::Reader)?;
    for n in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "EncryptedData")
    {
        let algorithm = n
            .descendants()
            .find(|d| d.tag_name().name() == "EncryptionMethod")
            .and_then(|d| d.attribute("Algorithm"))
            .ok_or(Error::Reader)?;
        if !OBFUSCATION.contains(&algorithm) {
            return Err(Error::Reader);
        }
        let uri = n
            .descendants()
            .find(|d| d.tag_name().name() == "CipherReference")
            .and_then(|d| d.attribute("URI"))
            .ok_or(Error::Reader)?;
        locked.insert(refs::resolve("", uri).ok_or(Error::Reader)?);
    }
    Ok(locked)
}

fn drop_protection(a: &mut Archive, removed: &HashSet<String>) {
    let Some(text) = a.text("META-INF/encryption.xml").map(str::to_string) else {
        return;
    };
    let Ok(doc) = roxmltree::Document::parse(opf::strip_bom(&text)) else {
        return;
    };
    let text = opf::strip_bom(&text);
    let mut spans = Vec::new();
    let mut kept = 0;
    for n in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "EncryptedData")
    {
        let target = n
            .descendants()
            .find(|d| d.tag_name().name() == "CipherReference")
            .and_then(|d| d.attribute("URI"))
            .and_then(|u| refs::resolve("", u));
        if target.is_some_and(|t| removed.contains(&t)) {
            spans.push(n.range());
        } else {
            kept += 1;
        }
    }
    if kept == 0 {
        a.remove("META-INF/encryption.xml");
        return;
    }
    let mut out = text.to_string();
    for r in spans.into_iter().rev() {
        out.replace_range(r, "");
    }
    a.put("META-INF/encryption.xml", out.into_bytes());
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Image,
    Font,
}

struct Res {
    id: String,
    orig: Option<String>,
    path: String,
    original_media: String,
    media: String,
    kind: Kind,
    format: Option<Format>,
    cover: bool,
    locked: bool,
    gone: bool,
    into: Option<usize>,
}

fn font_media(media: &str, path: &str) -> bool {
    let m = media.to_ascii_lowercase();
    m.starts_with("font/")
        || m.contains("font")
        || m == "application/vnd.ms-opentype"
        || matches!(
            refs::extension(path).as_str(),
            "ttf" | "otf" | "woff" | "woff2" | "eot"
        )
}

fn with_extension(path: &str, ext: &str) -> String {
    let name_at = path.rfind('/').map_or(0, |i| i + 1);
    match path[name_at..].rfind('.') {
        Some(i) => format!("{}.{ext}", &path[..name_at + i]),
        None => format!("{path}.{ext}"),
    }
}

fn fresh(ids: &mut HashSet<String>, base: &str) -> String {
    let mut id = base.to_string();
    let mut n = 0;
    while ids.contains(&id) {
        n += 1;
        id = format!("{base}-{n}");
    }
    ids.insert(id.clone());
    id
}

fn font_kind(data: &[u8]) -> Option<(&'static str, &'static str)> {
    match data.get(..4)? {
        [0, 1, 0, 0] | b"true" | b"ttcf" => Some(("ttf", "font/ttf")),
        b"OTTO" => Some(("otf", "font/otf")),
        b"wOFF" => Some(("woff", "font/woff")),
        b"wOF2" => Some(("woff2", "font/woff2")),
        _ => None,
    }
}

/// Restyles `data` (an unprotected, reflowable EPUB) according to `options`.
///
/// See [`options`] for accepted keys. Invalid options give [`Error::Invalid`], an
/// unreadable, protected or fixed-layout book [`Error::Reader`], exceeded size limits
/// [`Error::KindleLimit`] and a set `cancel` flag [`Error::Cancelled`].
pub fn apply(data: &[u8], options: &Value, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let o = Options::parse(options)?;
    check(cancel)?;
    let mut a = Archive::read(data, cancel)?;
    match a.get("mimetype") {
        Some(m) if m.starts_with(b"application/epub+zip") => {}
        _ => return Err(Error::Reader),
    }
    let locked = protection(&a)?;
    let opf_path = container(&a)?;
    let opf_text = a.text(&opf_path).ok_or(Error::Reader)?.to_string();
    let pkg = opf::parse(&opf_text, &opf_path)?;
    if o.is_noop(pkg.cover.is_some()) {
        return Ok(data.to_vec());
    }

    let mut ids: HashSet<String> = pkg.items.iter().map(|i| i.id.clone()).collect();
    let mut plan = opf::Plan::default();
    let mut res: Vec<Res> = Vec::new();
    for (n, item) in pkg.items.iter().enumerate() {
        if a.get(&item.path).is_none() {
            continue;
        }
        let format = images::format_of(&item.media, &item.path);
        let kind = if item.media.starts_with("image/") {
            Kind::Image
        } else if font_media(&item.media, &item.path) {
            Kind::Font
        } else {
            continue;
        };
        res.push(Res {
            id: item.id.clone(),
            orig: Some(item.path.clone()),
            path: item.path.clone(),
            original_media: item.media.clone(),
            media: item.media.clone(),
            kind,
            format,
            cover: pkg.cover == Some(n),
            locked: locked.contains(&item.path),
            gone: false,
            into: None,
        });
    }

    // Cover: replace, generate or drop.
    let existing = res.iter().position(|r| r.cover);
    let title = match &o.metadata.title {
        Change::Set(t) => t.clone(),
        _ => pkg.title.clone(),
    };
    let author = match &o.metadata.author {
        Change::Set(v) => v.join(", "),
        Change::Clear => String::new(),
        Change::Keep => pkg.authors.join(", "),
    };
    let new_cover = if let Some(path) = &o.cover_path {
        let bytes = read_local(path, MAX_COVER)?;
        Some(images::user_cover(&bytes).ok_or(Error::Invalid)?)
    } else if o.generate_cover == Generate::Always
        || (o.generate_cover == Generate::Missing && (existing.is_none() || !o.keep_cover))
    {
        Some((images::generate(&title, &author), Format::Png))
    } else {
        None
    };
    match (new_cover, existing) {
        (Some((bytes, format)), Some(i)) => {
            let r = &mut res[i];
            let same = images::format_of(&r.media, &r.path) == Some(format)
                && matches!(
                    refs::extension(&r.path).as_str(),
                    "jpg" | "jpeg" | "png" | "webp"
                );
            if same {
                a.put(&r.path.clone(), bytes);
            } else {
                let new = a.unique(&with_extension(&r.path, format.extension()));
                a.remove(&r.path);
                a.put(&new, bytes);
                r.path = new;
            }
            r.media = format.media().to_string();
            r.format = Some(format);
            r.kind = Kind::Image;
            r.locked = false;
        }
        (Some((bytes, format)), None) => {
            let path = a.unique(&format!(
                "{}images/hanni-cover.{}",
                pkg.dir,
                format.extension()
            ));
            a.put(&path, bytes);
            let id = fresh(&mut ids, "hanni-cover-image");
            plan.cover_meta = Some(id.clone());
            res.push(Res {
                id,
                orig: None,
                path,
                original_media: String::new(),
                media: format.media().to_string(),
                kind: Kind::Image,
                format: Some(format),
                cover: true,
                locked: false,
                gone: false,
                into: None,
            });
        }
        (None, Some(i)) if !o.keep_cover => {
            res[i].gone = true;
            res[i].cover = false;
            plan.drop_cover_meta = true;
        }
        _ => {}
    }

    if !o.keep_images {
        for r in res.iter_mut().filter(|r| r.kind == Kind::Image && !r.cover) {
            r.gone = true;
        }
    }
    if o.strip_fonts {
        for r in res.iter_mut().filter(|r| r.kind == Kind::Font) {
            r.gone = true;
        }
    }

    if o.images.active() {
        for r in res
            .iter_mut()
            .filter(|r| r.kind == Kind::Image && !r.gone && !r.locked)
        {
            check(cancel)?;
            let (Some(format), Some(bytes)) = (r.format, a.get(&r.path)) else {
                continue;
            };
            let Some((out, new)) = images::transform(bytes, format, &o.images) else {
                continue;
            };
            if new != format {
                let path = a.unique(&with_extension(&r.path, new.extension()));
                a.remove(&r.path);
                a.put(&path, out);
                r.path = path;
                r.media = new.media().to_string();
                r.format = Some(new);
            } else {
                a.put(&r.path.clone(), out);
            }
        }
    }

    if o.deduplicate {
        let mut order: Vec<usize> = (0..res.len()).collect();
        order.sort_by_key(|i| !res[*i].cover);
        let mut seen: HashMap<Vec<u8>, usize> = HashMap::new();
        for i in order {
            check(cancel)?;
            let r = &res[i];
            if r.gone || r.locked {
                continue;
            }
            let Some(bytes) = a.get(&r.path) else {
                continue;
            };
            let key = Sha256::digest(bytes).to_vec();
            match seen.get(&key) {
                Some(c) => {
                    res[i].gone = true;
                    res[i].into = Some(*c);
                }
                None => {
                    seen.insert(key, i);
                }
            }
        }
    }

    // Redirects, archive removal and manifest plan.
    let mut redirects: Redirects = HashMap::new();
    let mut removed_paths: HashSet<String> = HashSet::new();
    for r in &res {
        if r.gone {
            if let Some(orig) = &r.orig {
                let target = r.into.map(|c| res[c].path.clone());
                redirects.insert(orig.clone(), target);
            }
            if r.orig.is_some() {
                plan.remove.insert(r.id.clone());
            }
            a.remove(&r.path);
            removed_paths.insert(r.path.clone());
            if let Some(orig) = &r.orig {
                removed_paths.insert(orig.clone());
            }
        } else if let Some(orig) = &r.orig {
            if &r.path != orig {
                redirects.insert(orig.clone(), Some(r.path.clone()));
            }
            if r.media != r.original_media {
                plan.media.insert(r.id.clone(), r.media.clone());
            }
        } else {
            let href = r.path.strip_prefix(&pkg.dir).unwrap_or(&r.path).to_string();
            let properties =
                (r.cover && pkg.version.starts_with('3')).then(|| "cover-image".to_string());
            plan.add.push(opf::NewItem {
                id: r.id.clone(),
                href,
                media: r.media.clone(),
                properties,
            });
        }
    }
    if o.strip_fonts {
        drop_protection(&mut a, &removed_paths);
    }

    // Embedded font and override stylesheet.
    let mut face_url = None;
    if let Some(path) = &o.font_path {
        let bytes = read_local(path, MAX_FONT)?;
        let (ext, media) = font_kind(&bytes).ok_or(Error::Invalid)?;
        let font_path = a.unique(&format!("{}fonts/hanni-embedded.{ext}", pkg.dir));
        a.put(&font_path, bytes);
        plan.add.push(opf::NewItem {
            id: fresh(&mut ids, "hanni-embedded-font"),
            href: font_path
                .strip_prefix(&pkg.dir)
                .unwrap_or(&font_path)
                .to_string(),
            media: media.to_string(),
            properties: None,
        });
        face_url = Some(font_path);
    }
    let mut link: Option<String> = None;
    let existing_css = pkg
        .items
        .iter()
        .find(|i| {
            i.media == "text/css"
                && i.path
                    .rsplit('/')
                    .next()
                    .is_some_and(|n| n.starts_with(css::STEM))
        })
        .map(|i| i.path.clone());
    let css_path = existing_css
        .clone()
        .unwrap_or_else(|| a.unique(&format!("{}{}.css", pkg.dir, css::STEM)));
    let face = face_url
        .as_ref()
        .map(|p| (EMBEDDED_FAMILY, refs::relative(refs::dir_of(&css_path), p)));
    if let Some(sheet) = css::build(&o, face.as_ref().map(|(n, u)| (*n, u.as_str()))) {
        a.put(&css_path, sheet.into_bytes());
        if existing_css.is_none() {
            plan.add.push(opf::NewItem {
                id: fresh(&mut ids, "hanni-restyle-css"),
                href: css_path
                    .strip_prefix(&pkg.dir)
                    .unwrap_or(&css_path)
                    .to_string(),
                media: "text/css".into(),
                properties: None,
            });
        }
        link = Some(css_path.clone());
    }
    let documents: HashSet<String> = pkg
        .items
        .iter()
        .filter(|i| matches!(i.media.as_str(), "application/xhtml+xml" | "text/html"))
        .map(|i| i.path.clone())
        .collect();

    // Rewrite every text document once.
    for name in a.names() {
        check(cancel)?;
        if !refs::is_text_document(&name) {
            continue;
        }
        let Some(text) = a.text(&name) else { continue };
        let mut current = std::borrow::Cow::Borrowed(text);
        let ext = refs::extension(&name);
        if o.strip_fonts
            && matches!(ext.as_str(), "css" | "xhtml" | "html" | "htm" | "svg")
            && let Some(t) = css::strip_font_faces(&current)
        {
            current = t.into();
        }
        if let Some(t) = refs::rewrite(&current, refs::dir_of(&name), &redirects, ext == "css") {
            current = t.into();
        }
        if let Some(sheet) = &link
            && documents.contains(&name)
            && let Some(t) = css::link(
                &current,
                &refs::encode(&refs::relative(refs::dir_of(&name), sheet)),
            )
        {
            current = t.into();
        }
        if current != text {
            let out = current.into_owned().into_bytes();
            a.put(&name, out);
        }
    }

    let text = a.text(&opf_path).ok_or(Error::Reader)?.to_string();
    let edited = opf::edit(&text, &plan, &o.metadata)?;
    a.put(&opf_path, edited.into_bytes());
    a.write(cancel)
}
