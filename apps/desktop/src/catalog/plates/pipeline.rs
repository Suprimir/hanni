//! Page adaptation: crop, split, webtoon strip, tone, dither and encode. Output is bounded.
use super::super::{Error, Result};
use super::{
    options::Options,
    raster::{Raster, tone},
};
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX_PAGES: usize = 20000;
const MAX_BYTES: usize = super::super::fixed::MAX_CBZ as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    Png,
    Webp,
    Gif,
}

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Gif => "gif",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Webp => "image/webp",
            Self::Gif => "image/gif",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "jpeg" | "jpg" => Some(Self::Jpeg),
            "png" => Some(Self::Png),
            "webp" => Some(Self::Webp),
            "gif" => Some(Self::Gif),
            _ => None,
        }
    }
}

pub struct Encoded {
    pub data: Vec<u8>,
    pub format: Format,
    pub w: u32,
    pub h: u32,
    /// Channels in the encoded stream: 1 gray, 3 RGB.
    pub channels: usize,
}

/// Rows of the continuous vertical strip waiting to be sliced.
struct Strip {
    w: u32,
    ch: usize,
    h: u32,
    data: Vec<u8>,
}

pub struct Engine<'a> {
    o: &'a Options,
    rtl: bool,
    cancel: &'a AtomicBool,
    fail: Error,
    lut: Option<[u8; 256]>,
    strip: Option<Strip>,
    pages: Vec<Encoded>,
    bytes: usize,
}

impl<'a> Engine<'a> {
    pub fn new(o: &'a Options, rtl: bool, cancel: &'a AtomicBool, comic: bool) -> Self {
        Self {
            o,
            rtl,
            cancel,
            fail: if comic { Error::Comic } else { Error::Pdf },
            lut: tone(o.contrast, o.gamma),
            strip: None,
            pages: Vec::new(),
            bytes: 0,
        }
    }

    pub fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    fn store(&mut self, page: Encoded) -> Result<()> {
        self.bytes += page.data.len();
        if self.pages.len() >= MAX_PAGES || self.bytes > MAX_BYTES {
            return Err(std::mem::replace(&mut self.fail, Error::Invalid));
        }
        self.pages.push(page);
        Ok(())
    }

    /// Keep an original image untouched. Only valid when the options are neutral.
    pub fn keep(&mut self, data: Vec<u8>, format: Format, w: u32, h: u32) -> Result<()> {
        self.check()?;
        self.store(Encoded {
            data,
            format,
            w,
            h,
            channels: 3,
        })
    }

    pub fn push(&mut self, mut page: Raster) -> Result<()> {
        self.check()?;
        if let Some(tolerance) = self.o.crop {
            page = page.trim(tolerance);
        }
        if self.o.grayscale || self.o.dither.is_some() {
            page = page.to_gray();
        } else if page.ch == 1 {
            page = page.to_rgb();
        }
        if self.o.webtoon {
            let width = self
                .strip
                .as_ref()
                .map_or_else(|| self.o.width.unwrap_or(page.w).clamp(16, 4096), |s| s.w);
            return self.stack(page.resize_to_width(width));
        }
        if self.o.split && page.w >= 2 && f64::from(page.w) > f64::from(page.h) * 1.2 {
            let (left, right) = page.halves();
            let order = if self.rtl {
                [right, left]
            } else {
                [left, right]
            };
            for half in order {
                self.emit(half.fit(self.o.width, self.o.height))?;
            }
            return Ok(());
        }
        self.emit(page.fit(self.o.width, self.o.height))
    }

    fn target(&self, width: u32) -> u32 {
        self.o
            .height
            .unwrap_or_else(|| (u64::from(width) * 4 / 3) as u32)
            .clamp(16, 8192)
    }

    fn stack(&mut self, page: Raster) -> Result<()> {
        let strip = self.strip.get_or_insert_with(|| Strip {
            w: page.w,
            ch: page.ch,
            h: 0,
            data: Vec::new(),
        });
        let page = if page.ch == strip.ch {
            page
        } else if strip.ch == 1 {
            page.to_gray()
        } else {
            page.to_rgb()
        };
        strip.h += page.h;
        strip.data.extend_from_slice(&page.data);
        self.slice(false)
    }

    /// Cut full screens from the strip, preferring a blank row in the last 30%.
    fn slice(&mut self, last: bool) -> Result<()> {
        loop {
            self.check()?;
            let Some(strip) = &self.strip else {
                return Ok(());
            };
            let target = self.target(strip.w);
            if strip.h == 0 || (strip.h <= target && !last) {
                return Ok(());
            }
            let rows = if strip.h <= target {
                strip.h
            } else {
                let row = strip.w as usize * strip.ch;
                let blank = |y: u32| {
                    let r = &strip.data[y as usize * row..][..row];
                    let (mut lo, mut hi) = (255u8, 0u8);
                    for p in r.chunks_exact(strip.ch) {
                        let v = if strip.ch == 1 {
                            p[0]
                        } else {
                            ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29)
                                >> 8) as u8
                        };
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                    hi - lo <= 12
                };
                (target * 7 / 10..target)
                    .rev()
                    .find(|&y| blank(y))
                    .map_or(target, |y| y + 1)
            };
            let strip = self.strip.as_mut().unwrap();
            let cut = rows as usize * strip.w as usize * strip.ch;
            let piece = Raster {
                w: strip.w,
                h: rows,
                ch: strip.ch,
                data: strip.data.drain(..cut).collect(),
            };
            strip.h -= rows;
            self.emit(piece)?;
        }
    }

    fn emit(&mut self, mut page: Raster) -> Result<()> {
        self.check()?;
        if let Some(lut) = &self.lut {
            page.apply_lut(lut);
        }
        let (data, format, channels) = if let Some(levels) = self.o.dither {
            page.dither(levels);
            let (data, ch) = page.encode_png()?;
            (data, Format::Png, ch)
        } else {
            let (data, ch) = page.encode_jpeg(self.o.quality.unwrap_or(85))?;
            (data, Format::Jpeg, ch)
        };
        self.store(Encoded {
            data,
            format,
            w: page.w,
            h: page.h,
            channels,
        })
    }

    pub fn finish(mut self) -> Result<Vec<Encoded>> {
        self.slice(true)?;
        if self.pages.is_empty() {
            return Err(self.fail);
        }
        Ok(self.pages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(o: &Options, rtl: bool, pages: Vec<Raster>) -> Vec<Encoded> {
        let cancel = AtomicBool::new(false);
        let mut e = Engine::new(o, rtl, &cancel, true);
        for p in pages {
            e.push(p).unwrap();
        }
        e.finish().unwrap()
    }

    #[test]
    fn splits_spreads_in_reading_order() {
        let mut spread = Raster::white(400, 200, 3);
        for y in 0..200 {
            for x in 0..200 {
                let i = (y * 400 + x) * 3;
                spread.data[i..i + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
        let o = Options {
            split: true,
            ..Options::default()
        };
        let ltr = run(&o, false, vec![spread.clone()]);
        let rtl = run(&o, true, vec![spread]);
        assert_eq!(ltr.len(), 2);
        let dark = |e: &Encoded| {
            image::load_from_memory(&e.data)
                .unwrap()
                .to_luma8()
                .get_pixel(100, 100)
                .0[0]
                < 60
        };
        assert!(dark(&ltr[0]) && !dark(&ltr[1]));
        assert!(!dark(&rtl[0]) && dark(&rtl[1]));
    }

    #[test]
    fn webtoon_slices_at_blank_rows_and_keeps_all_rows() {
        let o = Options {
            webtoon: true,
            width: Some(100),
            height: Some(100),
            ..Options::default()
        };
        let mut page = Raster::white(100, 130, 3);
        // Content rows 0..60 and 90..130 (not uniform) leave a blank gutter 60..90.
        for y in (0..60).chain(90..130) {
            for x in 0..100 {
                let i = (y * 100 + x) * 3;
                page.data[i..i + 3].copy_from_slice(&[(x * 2) as u8; 3]);
            }
        }
        let out = run(&o, false, vec![page.clone(), page]);
        assert_eq!(out.iter().map(|p| p.h).sum::<u32>(), 260);
        assert!(out.iter().all(|p| p.w == 100 && p.h <= 100));
        assert_eq!(out[0].h, 90);
    }

    #[test]
    fn dither_emits_gray_png() {
        let o = Options {
            dither: Some(4),
            ..Options::default()
        };
        let out = run(&o, false, vec![Raster::white(32, 32, 3)]);
        assert_eq!((out[0].format, out[0].channels), (Format::Png, 1));
    }
}
