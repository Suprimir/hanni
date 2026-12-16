//! PDF and comic decoders live in separate processes. No file paths or document actions cross
//! the protocol; the renderer sees the same verified bytes as search.
use super::{Error, Result};
use serde_json::Value;
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
};
pub const MAX: u64 = 256 << 20;
#[derive(Clone)]
pub struct Document {
    pub comic: bool,
    pub rtl: bool,
    pub bytes: Arc<Vec<u8>>,
    pub pages: usize,
    pub title: String,
    pub author: Option<String>,
}
pub fn helper(comic: bool) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let installed = exe.with_file_name(if comic { "hanni-comic" } else { "hanni-pdf" });
    if installed.is_file() {
        return Some(installed);
    }
    let dir = exe.parent()?;
    let root = if dir.ends_with("deps") {
        dir.parent()?
    } else {
        dir
    };
    (if comic {
        option_env!("HANNI_COMIC_BUILD")
    } else {
        option_env!("HANNI_PDF_BUILD")
    })
    .map(PathBuf::from)
    .filter(|p| p.starts_with(root.join("build")) && p.is_file())
}
pub fn comic(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("cbz") || s.eq_ignore_ascii_case("cbr"))
}
pub fn bytes(input: impl Read, path: &std::path::Path) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    input.take(MAX + 1).read_to_end(&mut data)?;
    if comic(path) {
        let rar = path.extension().unwrap().eq_ignore_ascii_case("cbr");
        if data.len() as u64 > MAX
            || !data.starts_with(if rar { b"Rar!\x1a\x07" } else { b"PK\x03\x04" })
        {
            return Err(Error::Comic);
        }
    } else if data.len() as u64 > MAX || !data.starts_with(b"%PDF-") {
        return Err(Error::Pdf);
    }
    Ok(data)
}
fn request<T>(
    data: &[u8],
    mode: &str,
    start: usize,
    read: impl FnOnce(&mut dyn Read) -> Result<T>,
) -> Result<T> {
    let comic = !data.starts_with(b"%PDF-");
    let missing = || {
        if comic {
            Error::ComicEngine
        } else {
            Error::PdfEngine
        }
    };
    let mut child = Command::new(helper(comic).ok_or_else(missing)?)
        .arg(mode)
        .arg(start.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| missing())?;
    let result = (|| {
        let mut input = child.stdin.take().unwrap();
        input.write_all(&(data.len() as u32).to_be_bytes())?;
        input.write_all(data)?;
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
    pub fn open(data: Vec<u8>) -> Result<Self> {
        let info = request(&data, "info", 0, report)?;
        let pages = info["pages"]
            .as_u64()
            .filter(|n| (1..=10000).contains(n))
            .ok_or(Error::Pdf)? as usize;
        Ok(Self {
            comic: !data.starts_with(b"%PDF-"),
            rtl: info["rtl"] == true,
            bytes: Arc::new(data),
            pages,
            title: info["title"].as_str().unwrap_or_default().to_string(),
            author: info["author"]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(String::from),
        })
    }
    pub fn thumbs(&self, start: usize) -> Result<Vec<image::RgbaImage>> {
        if start >= self.pages {
            return Err(Error::Invalid);
        }
        request(&self.bytes, "thumb", start, |out| {
            (start..(start + 6).min(self.pages))
                .map(|_| image(out))
                .collect()
        })
    }
    pub(super) fn text(&self, mut page: impl FnMut(usize, &str)) -> Result<()> {
        if self.comic {
            return Err(Error::Comic);
        }
        request(&self.bytes, "text", 0, |out| {
            for i in 0..self.pages {
                let info = report(out)?;
                page(i, info["text"].as_str().ok_or(Error::Pdf)?);
            }
            Ok(())
        })
    }
}
