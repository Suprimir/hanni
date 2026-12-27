//! Framed conversation with the sandbox-style hanni-pdf and hanni-comic helpers. Only verified
//! bytes go in; no paths, actions or scripts cross the pipe. Dropping a session kills the helper.
use super::super::{Error, Result, fixed};
use super::{options::Options, raster::Raster, text::Word};
use serde_json::Value;
use std::{
    io::{BufReader, Read, Write},
    process::{Child, ChildStdin, ChildStdout, Stdio},
};

const FRAME: usize = 32 << 20;

pub struct Helper {
    child: Child,
    stdin: Option<ChildStdin>,
    out: BufReader<ChildStdout>,
    comic: bool,
}

impl Helper {
    fn spawn(comic: bool, mode: &str, data: &[u8]) -> Result<Self> {
        let missing = || {
            if comic {
                Error::ComicEngine
            } else {
                Error::PdfEngine
            }
        };
        let mut child = crate::helper_command(fixed::helper(comic).ok_or_else(missing)?)
            .arg(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| missing())?;
        let mut stdin = child.stdin.take().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut helper = Self {
            child,
            stdin: None,
            out,
            comic,
        };
        if data.len() > fixed::frame_limit(data) {
            return Err(helper.fail());
        }
        stdin
            .write_all(&(data.len() as u32).to_be_bytes())
            .and_then(|()| stdin.write_all(data))
            .and_then(|()| stdin.flush())
            .map_err(|_| helper.fail())?;
        helper.stdin = Some(stdin);
        Ok(helper)
    }

    fn fail(&self) -> Error {
        if self.comic { Error::Comic } else { Error::Pdf }
    }

    fn command(&mut self, line: &str) -> Result<()> {
        let error = self.fail();
        let stdin = self.stdin.as_mut().ok_or(error)?;
        let sent = writeln!(stdin, "{line}").and_then(|()| stdin.flush());
        sent.map_err(|_| self.fail())
    }

    fn frame(&mut self) -> Result<Value> {
        let mut len = [0; 4];
        self.out.read_exact(&mut len).map_err(|_| self.fail())?;
        let n = u32::from_be_bytes(len) as usize;
        if n > FRAME {
            return Err(self.fail());
        }
        let mut json = vec![0; n];
        self.out.read_exact(&mut json).map_err(|_| self.fail())?;
        serde_json::from_slice(&json).map_err(|_| self.fail())
    }

    fn payload(&mut self, n: usize) -> Result<Vec<u8>> {
        let mut data = vec![0; n];
        self.out.read_exact(&mut data).map_err(|_| self.fail())?;
        Ok(data)
    }

    fn done(mut self) -> Result<()> {
        drop(self.stdin.take());
        let ok = self.child.wait().map_err(|_| self.fail())?.success();
        if ok { Ok(()) } else { Err(self.fail()) }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn count(info: &Value, helper: &Helper) -> Result<usize> {
    info["pages"]
        .as_u64()
        .filter(|n| (1..=10000).contains(n))
        .map(|n| n as usize)
        .ok_or_else(|| helper.fail())
}

fn author(info: &Value) -> Option<String> {
    info["author"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(String::from)
}

pub struct Pdf {
    helper: Helper,
    pub pages: usize,
    pub title: String,
    pub author: Option<String>,
}

impl Pdf {
    pub fn open(data: &[u8]) -> Result<Self> {
        if !data.starts_with(b"%PDF-") {
            return Err(Error::Pdf);
        }
        let mut helper = Helper::spawn(false, "batch", data)?;
        let info = helper.frame()?;
        Ok(Self {
            pages: count(&info, &helper)?,
            title: info["title"].as_str().unwrap_or_default().to_string(),
            author: author(&info),
            helper,
        })
    }

    /// Positioned words in PDF points plus the page height.
    pub fn words(&mut self, page: usize) -> Result<(f64, Vec<Word>)> {
        self.helper.command(&format!("words {page}"))?;
        let info = self.helper.frame()?;
        let height = info["h"].as_f64().ok_or(Error::Pdf)?;
        let mut words = Vec::new();
        for w in info["words"].as_array().ok_or(Error::Pdf)? {
            let f = |i: usize| w[i].as_f64().filter(|v| v.is_finite());
            if let (Some(x), Some(y), Some(width), Some(h), Some(text)) =
                (f(0), f(1), f(2), f(3), w[4].as_str())
            {
                words.push(Word {
                    x,
                    y,
                    w: width,
                    h,
                    text: text.to_string(),
                });
            }
        }
        Ok((height, words))
    }

    /// Where a range of the text of a page is, as fractions of the page and one box per line.
    pub fn area(&mut self, page: usize, start: i32, end: i32) -> Result<Vec<[f32; 4]>> {
        self.helper.command(&format!("area {page} {start} {end}"))?;
        let mut info = self.helper.frame()?;
        serde_json::from_value(info["area"].take()).map_err(|_| Error::Pdf)
    }

    /// Render fitted to the box; `split` doubles the box of landscape pages.
    pub fn render(&mut self, page: usize, w: u32, h: u32, split: bool) -> Result<Raster> {
        self.helper
            .command(&format!("render {page} {w} {h} {}", u8::from(split)))?;
        let info = self.helper.frame()?;
        let (iw, ih) = (
            info["w"].as_u64().unwrap_or(0),
            info["h"].as_u64().unwrap_or(0),
        );
        if !(1..=8192).contains(&iw) || !(1..=8192).contains(&ih) || iw * ih > 40_000_000 {
            return Err(Error::Pdf);
        }
        let px = self.helper.payload(iw as usize * ih as usize * 4)?;
        Raster::from_rgba(iw as u32, ih as u32, &px).ok_or(Error::Pdf)
    }
}

pub struct Page {
    pub format: String,
    pub data: Vec<u8>,
    pub w: u32,
    pub h: u32,
}

pub struct Comic {
    helper: Helper,
    left: usize,
    pub title: String,
    pub author: Option<String>,
    pub rtl: bool,
}

impl Comic {
    pub fn open(data: &[u8]) -> Result<Self> {
        if !(data.starts_with(b"PK\x03\x04") || data.starts_with(b"Rar!\x1a\x07")) {
            return Err(Error::Comic);
        }
        let mut helper = Helper::spawn(true, "raw", data)?;
        let info = helper.frame()?;
        let pages = count(&info, &helper)?;
        Ok(Self {
            title: info["title"].as_str().unwrap_or_default().to_string(),
            author: author(&info),
            rtl: info["rtl"] == true,
            left: pages,
            helper,
        })
    }

    /// Next page in natural reading order, or None after the last one.
    pub fn next(&mut self) -> Result<Option<Page>> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        let info = self.helper.frame()?;
        let n = info["len"].as_u64().filter(|n| (1..=64 << 20).contains(n));
        let (Some(n), Some(w), Some(h)) = (n, info["w"].as_u64(), info["h"].as_u64()) else {
            return Err(Error::Comic);
        };
        Ok(Some(Page {
            format: info["format"].as_str().unwrap_or_default().to_string(),
            data: self.helper.payload(n as usize)?,
            w: w as u32,
            h: h as u32,
        }))
    }

    pub fn finish(self) -> Result<()> {
        self.helper.done()
    }
}

/// Box for rendering PDF pages: the requested size, else a sensible reading default.
pub fn render_box(o: &Options) -> (u32, u32) {
    let w = o.width.unwrap_or(1600).min(4096);
    let h = o
        .height
        .map_or(if o.width.is_some() { 4096 } else { 2400 }, |h| h.min(4096));
    (w, if o.webtoon { 4096 } else { h })
}
