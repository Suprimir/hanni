//! An open comic, with the limits of Hanni and the pages used last.
use crate::Res;
use minji::{Comic, ComicPage, Image};
use serde_json::{Value, json};
use std::io::{Read, Seek, SeekFrom};

const MAX_PAGES: usize = 10_000;
const MAX_SIDE: u32 = 32_000;
/// Pixels of the pages that are kept, 192 MiB if all of them are in color.
const KEPT: u64 = 48 << 20;

/// The most bytes that a file can have, before and after unpacking it.
#[derive(Clone, Copy)]
struct Limits {
    packed: u64,
    unpacked: u64,
}

const CBZ: Limits = Limits {
    packed: 1 << 30,
    unpacked: 2 << 30,
};
/// A page can need all the ones before it, so they stay in memory.
const CBR: Limits = Limits {
    packed: 256 << 20,
    unpacked: 512 << 20,
};

pub struct Book<R> {
    comic: Comic<R>,
    is_cbr: bool,
    /// Bytes that can still be unpacked by `file`.
    left: u64,
    sizes: Vec<Option<(u32, u32)>>,
    /// The last one is the one used most recently.
    kept: Vec<(usize, ComicPage)>,
}

impl<R: Read + Seek + Send + 'static> Book<R> {
    pub fn open(mut reader: R) -> Res<Self> {
        let mut start = [0; 4];
        reader.read_exact(&mut start).map_err(|_| 2)?;
        let is_cbr = &start == b"Rar!";
        let limits = if is_cbr { CBR } else { CBZ };
        if reader.seek(SeekFrom::End(0)).map_err(|_| 2)? > limits.packed {
            return Err(2);
        }
        let comic = Comic::new(reader).map_err(|_| 2)?;
        let pages = comic.page_count();
        // Nothing is written with these names, but no honest comic has them.
        let is_odd = |name: &str| name.starts_with('/') || name.split('/').any(|part| part == "..");
        if pages > MAX_PAGES || (0..pages).any(|i| comic.page_name(i).is_none_or(is_odd)) {
            return Err(2);
        }
        Ok(Self {
            comic,
            is_cbr,
            left: limits.unpacked,
            sizes: vec![None; pages],
            kept: vec![],
        })
    }
}

impl<R: Read + Seek> Book<R> {
    pub fn len(&self) -> usize {
        self.sizes.len()
    }

    pub fn name(&self, page: usize) -> Option<&str> {
        self.comic.page_name(page)
    }

    pub fn info(&self) -> Value {
        let info = self.comic.info();
        let clean = |text: &Option<String>| {
            let text = text.as_deref().unwrap_or_default();
            text.chars().take(512).collect::<String>()
        };
        json!({
            "pages": self.len(),
            "title": clean(&info.title),
            "author": clean(&info.author),
            "rtl": info.right_to_left,
        })
    }

    /// Before accepting a comic, see that all its pages are pictures.
    pub fn check(&mut self) -> Res<()> {
        let mut left = self.left;
        for i in 0..self.len() {
            self.size(i).map_err(|_| 2)?;
            if self.is_cbr {
                let file = self.comic.page_file(i).map_err(|_| 2)?;
                left = left.checked_sub(file.len() as u64).ok_or(2)?;
            }
        }
        Ok(())
    }

    /// In pixels, usually without decoding the page.
    pub fn size(&mut self, page: usize) -> Res<(u32, u32)> {
        if let Some(size) = self.sizes[page] {
            return Ok(size);
        }
        let size = self.comic.page_size(page).map_err(|_| 3)?;
        if size.0.max(size.1) > MAX_SIDE {
            return Err(3);
        }
        self.sizes[page] = Some(size);
        Ok(size)
    }

    fn pixels(&mut self, page: usize) -> Res<u64> {
        let (w, h) = self.size(page)?;
        Ok(u64::from(w) * u64::from(h))
    }

    pub fn page(&mut self, page: usize) -> Res<&ComicPage> {
        let entry = match self.kept.iter().position(|(i, _)| *i == page) {
            Some(at) => self.kept.remove(at),
            None => {
                // Make room first: decoding needs both the file and the page in memory.
                let mut total = self.pixels(page)?;
                for i in 0..self.kept.len() {
                    total += self.pixels(self.kept[i].0)?;
                }
                while total > KEPT && !self.kept.is_empty() {
                    let (old, _) = self.kept.remove(0);
                    total -= self.pixels(old)?;
                }
                (page, self.comic.load(page).map_err(|_| 3)?)
            }
        };
        self.kept.push(entry);
        Ok(&self.kept[self.kept.len() - 1].1)
    }

    /// Decodes a page that will be needed soon, if it fits with the `shown` ones. A damaged one
    /// is an error only when it is asked for.
    pub fn prepare(&mut self, page: usize, shown: &[usize]) {
        let mut total = 0;
        for &i in shown.iter().chain([&page]) {
            let Ok(pixels) = self.pixels(i) else {
                return;
            };
            total += pixels;
        }
        if total <= KEPT {
            let _ = self.page(page);
        }
    }

    /// A whole page, as large as fits in a box.
    pub fn fitted(&mut self, page: usize, w: u32, h: u32) -> Res<Image> {
        let size = self.size(page)?;
        let (pw, ph) = (f64::from(size.0), f64::from(size.1));
        let scale = (f64::from(w) / pw).min(f64::from(h) / ph);
        let side = |length: f64, max: u32| ((length * scale).round() as u32).clamp(1, max);
        self.draw(page, side(pw, w), side(ph, h))
    }

    /// A page prepared to recognize its text: about 1900 pixels wide, with small scans enlarged
    /// at most twice and tall strips bounded in total size.
    pub fn legible(&mut self, page: usize) -> Res<Image> {
        let size = self.size(page)?;
        let (w, h) = (f64::from(size.0), f64::from(size.1));
        let scale = [1900. / w, (16_000_000. / (w * h)).sqrt(), 30_000. / h]
            .into_iter()
            .fold(2., f64::min);
        let side = |length: f64| ((length * scale) as u32).max(1);
        self.draw(page, side(w), side(h))
    }

    fn draw(&mut self, page: usize, w: u32, h: u32) -> Res<Image> {
        self.page(page)?.draw(w, h).map_err(|_| 3)
    }

    /// The file of a page and its format. A GIF becomes a PNG, so conversions only handle three.
    pub fn file(&mut self, page: usize) -> Res<(Vec<u8>, &'static str)> {
        let mut file = self.comic.page_file(page).map_err(|_| 3)?;
        self.left = self.left.checked_sub(file.len() as u64).ok_or(3)?;
        // The extension is often wrong.
        let format = match file.as_slice() {
            [0x89, b'P', b'N', b'G', ..] => "png",
            [0xff, 0xd8, ..] => "jpeg",
            [b'R', b'I', b'F', b'F', ..] => "webp",
            [b'G', b'I', b'F', ..] => {
                let image = self.comic.page(page).map_err(|_| 3)?;
                file.clear();
                image.write_png(&mut file).map_err(|_| 3)?;
                "png"
            }
            _ => return Err(3),
        };
        Ok((file, format))
    }
}
