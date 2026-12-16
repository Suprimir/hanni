//! Pixel operations for fixed-layout pages: trim, split, resize, tone, dither and encoding.
use super::super::{Error, Result};
use image::{
    DynamicImage, ExtendedColorType, GrayImage, ImageEncoder, RgbImage,
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType as PngFilter, PngEncoder},
    },
    imageops::{self, FilterType},
};

/// Interleaved 8-bit pixels with one (gray) or three (RGB) channels.
#[derive(Clone, Debug)]
pub struct Raster {
    pub w: u32,
    pub h: u32,
    pub ch: usize,
    pub data: Vec<u8>,
}

fn luma(p: &[u8]) -> u8 {
    if p.len() == 1 {
        p[0]
    } else {
        ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) >> 8) as u8
    }
}

impl Raster {
    pub fn white(w: u32, h: u32, ch: usize) -> Self {
        Self {
            w,
            h,
            ch,
            data: vec![255; w as usize * h as usize * ch],
        }
    }

    /// Composite straight-alpha RGBA over white.
    pub fn from_rgba(w: u32, h: u32, px: &[u8]) -> Option<Self> {
        if w == 0 || h == 0 || px.len() != w as usize * h as usize * 4 {
            return None;
        }
        let mut data = Vec::with_capacity(px.len() / 4 * 3);
        for p in px.as_chunks::<4>().0 {
            let a = u32::from(p[3]);
            for &c in &p[..3] {
                data.push(((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8);
            }
        }
        Some(Self { w, h, ch: 3, data })
    }

    pub fn from_image(img: DynamicImage) -> Self {
        if img.color().has_alpha() {
            let rgba = img.into_rgba8();
            let (w, h) = rgba.dimensions();
            Self::from_rgba(w, h, rgba.as_raw()).unwrap()
        } else {
            let rgb = img.into_rgb8();
            Self {
                w: rgb.width(),
                h: rgb.height(),
                ch: 3,
                data: rgb.into_raw(),
            }
        }
    }

    fn px(&self, x: u32, y: u32) -> &[u8] {
        let i = (y as usize * self.w as usize + x as usize) * self.ch;
        &self.data[i..i + self.ch]
    }

    pub fn luma_at(&self, x: u32, y: u32) -> u8 {
        luma(self.px(x, y))
    }

    pub fn to_gray(&self) -> Self {
        if self.ch == 1 {
            return self.clone();
        }
        let data = self
            .data
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| luma(p))
            .collect();
        Self {
            w: self.w,
            h: self.h,
            ch: 1,
            data,
        }
    }

    pub fn to_rgb(&self) -> Self {
        if self.ch == 3 {
            return self.clone();
        }
        let data = self.data.iter().flat_map(|&v| [v, v, v]).collect();
        Self {
            w: self.w,
            h: self.h,
            ch: 3,
            data,
        }
    }

    /// True when every pixel has equal channels, so one channel carries the whole page.
    pub fn gray_content(&self) -> bool {
        self.ch == 1
            || self
                .data
                .as_chunks::<3>()
                .0
                .iter()
                .all(|p| p[0] == p[1] && p[1] == p[2])
    }

    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Self {
        let row = self.w as usize * self.ch;
        let mut data = Vec::with_capacity(w as usize * h as usize * self.ch);
        for r in y..y + h {
            let start = r as usize * row + x as usize * self.ch;
            data.extend_from_slice(&self.data[start..start + w as usize * self.ch]);
        }
        Self {
            w,
            h,
            ch: self.ch,
            data,
        }
    }

    /// Split a landscape spread at its vertical center: (left, right).
    pub fn halves(&self) -> (Self, Self) {
        let left = self.w / 2;
        (
            self.crop(0, 0, left, self.h),
            self.crop(left, 0, self.w - left, self.h),
        )
    }

    /// Remove uniform margins. Keeps the page when nothing or almost nothing would remain.
    pub fn trim(self, tolerance: u8) -> Self {
        let (w, h) = (self.w as usize, self.h as usize);
        if w < 8 || h < 8 {
            return self;
        }
        let mut border = Vec::new();
        let step_x = (w / 64).max(1);
        let step_y = (h / 64).max(1);
        for x in (0..w).step_by(step_x) {
            border.push(self.luma_at(x as u32, 0));
            border.push(self.luma_at(x as u32, h as u32 - 1));
        }
        for y in (0..h).step_by(step_y) {
            border.push(self.luma_at(0, y as u32));
            border.push(self.luma_at(w as u32 - 1, y as u32));
        }
        border.sort_unstable();
        let background = i32::from(border[border.len() / 2]);
        let mut rows = vec![0u32; h];
        let mut cols = vec![0u32; w];
        for (y, row) in rows.iter_mut().enumerate() {
            for (x, col) in cols.iter_mut().enumerate() {
                if (i32::from(self.luma_at(x as u32, y as u32)) - background).abs()
                    > i32::from(tolerance)
                {
                    *row += 1;
                    *col += 1;
                }
            }
        }
        let row_min = (w as u32 / 300).max(2);
        let col_min = (h as u32 / 300).max(2);
        let (Some(top), Some(left)) = (
            rows.iter().position(|&n| n >= row_min),
            cols.iter().position(|&n| n >= col_min),
        ) else {
            return self;
        };
        let bottom = rows.iter().rposition(|&n| n >= row_min).unwrap();
        let right = cols.iter().rposition(|&n| n >= col_min).unwrap();
        let pad = (w.max(h) / 200).max(4);
        let (x0, y0) = (left.saturating_sub(pad), top.saturating_sub(pad));
        let (x1, y1) = ((right + pad + 1).min(w), (bottom + pad + 1).min(h));
        if x1 <= x0
            || y1 <= y0
            || (x1 - x0) * (y1 - y0) * 50 < w * h
            || (x1 - x0, y1 - y0) == (w, h)
        {
            return self;
        }
        self.crop(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32)
    }

    pub fn resize(self, w: u32, h: u32) -> Self {
        if (w, h) == (self.w, self.h) || w == 0 || h == 0 {
            return self;
        }
        if self.ch == 1 {
            let img = GrayImage::from_raw(self.w, self.h, self.data).unwrap();
            let out = imageops::resize(&img, w, h, FilterType::Lanczos3);
            Self {
                w,
                h,
                ch: 1,
                data: out.into_raw(),
            }
        } else {
            let img = RgbImage::from_raw(self.w, self.h, self.data).unwrap();
            let out = imageops::resize(&img, w, h, FilterType::Lanczos3);
            Self {
                w,
                h,
                ch: 3,
                data: out.into_raw(),
            }
        }
    }

    /// Shrink to fit the box. Pages are never enlarged.
    pub fn fit(self, max_w: Option<u32>, max_h: Option<u32>) -> Self {
        let sx = max_w.map_or(1.0, |m| f64::from(m) / f64::from(self.w));
        let sy = max_h.map_or(1.0, |m| f64::from(m) / f64::from(self.h));
        let scale = sx.min(sy).min(1.0);
        if scale >= 1.0 {
            return self;
        }
        let w = ((f64::from(self.w) * scale).round() as u32).max(1);
        let h = ((f64::from(self.h) * scale).round() as u32).max(1);
        self.resize(w, h)
    }

    pub fn resize_to_width(self, w: u32) -> Self {
        if w == self.w {
            return self;
        }
        let h = ((f64::from(self.h) * f64::from(w) / f64::from(self.w)).round() as u32).max(1);
        self.resize(w, h)
    }

    pub fn apply_lut(&mut self, lut: &[u8; 256]) {
        for v in &mut self.data {
            *v = lut[*v as usize];
        }
    }

    /// Floyd-Steinberg error diffusion to `levels` evenly spaced grays.
    pub fn dither(&mut self, levels: u32) {
        if self.ch != 1 {
            *self = self.to_gray();
        }
        let levels = levels.clamp(2, 256) as f32;
        let step = 255.0 / (levels - 1.0);
        let w = self.w as usize;
        let mut next = vec![0f32; w + 2];
        for y in 0..self.h as usize {
            let mut cur = std::mem::replace(&mut next, vec![0f32; w + 2]);
            let ltr = y % 2 == 0;
            for k in 0..w {
                let x = if ltr { k } else { w - 1 - k };
                let i = y * w + x;
                let v = (f32::from(self.data[i]) + cur[x + 1]).clamp(0.0, 255.0);
                let q = ((v / step).round() * step).clamp(0.0, 255.0);
                self.data[i] = q.round() as u8;
                let e = v - q;
                let d = if ltr { 1isize } else { -1 };
                let at = |dx: isize| (x as isize + 1 + dx) as usize;
                cur[at(d)] += e * 7.0 / 16.0;
                next[at(-d)] += e * 3.0 / 16.0;
                next[at(0)] += e * 5.0 / 16.0;
                next[at(d)] += e / 16.0;
            }
        }
    }

    fn compact(&self) -> std::borrow::Cow<'_, Self> {
        if self.ch == 3 && self.gray_content() {
            std::borrow::Cow::Owned(self.to_gray())
        } else {
            std::borrow::Cow::Borrowed(self)
        }
    }

    /// Encode as baseline JPEG. Returns the bytes and channel count of the stream.
    pub fn encode_jpeg(&self, quality: u8) -> Result<(Vec<u8>, usize)> {
        let r = self.compact();
        let mut out = Vec::new();
        let kind = if r.ch == 1 {
            ExtendedColorType::L8
        } else {
            ExtendedColorType::Rgb8
        };
        JpegEncoder::new_with_quality(&mut out, quality)
            .write_image(&r.data, r.w, r.h, kind)
            .map_err(|_| Error::Comic)?;
        Ok((out, r.ch))
    }

    pub fn encode_png(&self) -> Result<(Vec<u8>, usize)> {
        let r = self.compact();
        let mut out = Vec::new();
        let kind = if r.ch == 1 {
            ExtendedColorType::L8
        } else {
            ExtendedColorType::Rgb8
        };
        PngEncoder::new_with_quality(&mut out, CompressionType::Default, PngFilter::Adaptive)
            .write_image(&r.data, r.w, r.h, kind)
            .map_err(|_| Error::Comic)?;
        Ok((out, r.ch))
    }
}

/// Lookup table for contrast (around mid-gray) and gamma (above 1 brightens).
pub fn tone(contrast: f32, gamma: f32) -> Option<[u8; 256]> {
    if contrast == 1.0 && gamma == 1.0 {
        return None;
    }
    let mut lut = [0u8; 256];
    for (i, out) in lut.iter_mut().enumerate() {
        let v = (i as f32 / 255.0).powf(1.0 / gamma);
        *out = (((v - 0.5) * contrast + 0.5) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    Some(lut)
}

/// Estimate text skew in degrees (positive means lines descend to the right is not assumed;
/// use `rotate` with the returned value to straighten).
pub fn skew(gray: &Raster) -> f32 {
    let small = if gray.w.max(gray.h) > 800 {
        let s = 800.0 / f64::from(gray.w.max(gray.h));
        gray.clone().resize(
            (f64::from(gray.w) * s).round().max(1.0) as u32,
            (f64::from(gray.h) * s).round().max(1.0) as u32,
        )
    } else {
        gray.clone()
    };
    let (w, h) = (small.w as usize, small.h as usize);
    let mut sorted = small.data.clone();
    sorted.sort_unstable();
    let threshold = (u32::from(sorted[sorted.len() / 2]) * 3 / 4).min(200) as u8;
    let ink: Vec<(f32, f32)> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .filter(|&(x, y)| small.data[y * w + x] < threshold)
        .map(|(x, y)| (x as f32 - w as f32 / 2.0, y as f32 - h as f32 / 2.0))
        .collect();
    if ink.len() < 200 {
        return 0.0;
    }
    let score = |deg: f32| {
        let (s, c) = deg.to_radians().sin_cos();
        let size = w + h + 2;
        let mut bins = vec![0u32; size];
        for &(x, y) in &ink {
            let v = (-x * s + y * c + size as f32 / 2.0) as isize;
            if (0..size as isize).contains(&v) {
                bins[v as usize] += 1;
            }
        }
        bins.windows(2)
            .map(|p| (f64::from(p[0]) - f64::from(p[1])).powi(2))
            .sum::<f64>()
    };
    let mut best = (0.0f32, score(0.0));
    let mut deg = -6.0;
    while deg <= 6.0 {
        let s = score(deg);
        if s > best.1 {
            best = (deg, s);
        }
        deg += 0.5;
    }
    let center = best.0;
    let mut deg = center - 0.5;
    while deg <= center + 0.5 {
        let s = score(deg);
        if s > best.1 {
            best = (deg, s);
        }
        deg += 0.1;
    }
    // Ignore noise: demand a clear gain over the unrotated profile.
    if best.1 > score(0.0) * 1.05 {
        best.0
    } else {
        0.0
    }
}

/// Straighten by the angle returned from `skew`, filling with white and keeping the canvas size.
pub fn rotate(gray: &Raster, deg: f32) -> Raster {
    if deg.abs() < 0.2 {
        return gray.clone();
    }
    let (s, c) = deg.to_radians().sin_cos();
    let (w, h) = (gray.w as usize, gray.h as usize);
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let mut out = Raster::white(gray.w, gray.h, 1);
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            let (sx, sy) = (c * dx - s * dy + cx, s * dx + c * dy + cy);
            if sx < 0.0 || sy < 0.0 || sx >= (w - 1) as f32 || sy >= (h - 1) as f32 {
                continue;
            }
            let (x0, y0) = (sx as usize, sy as usize);
            let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
            let p = |xx: usize, yy: usize| f32::from(gray.data[yy * w + xx]);
            let v = p(x0, y0) * (1.0 - fx) * (1.0 - fy)
                + p(x0 + 1, y0) * fx * (1.0 - fy)
                + p(x0, y0 + 1) * (1.0 - fx) * fy
                + p(x0 + 1, y0 + 1) * fx * fy;
            out.data[y * w + x] = v.round() as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars(w: u32, h: u32) -> Raster {
        let mut r = Raster::white(w, h, 1);
        for y in 0..h {
            if (y / 8) % 2 == 0 && y > h / 5 && y < h * 4 / 5 {
                for x in w / 6..w * 5 / 6 {
                    r.data[(y * w + x) as usize] = 0;
                }
            }
        }
        r
    }

    #[test]
    fn trim_removes_margins_and_keeps_blank_pages() {
        let mut r = Raster::white(200, 300, 3);
        for y in 100..180 {
            for x in 60..140 {
                let i = (y * 200 + x) * 3;
                r.data[i..i + 3].copy_from_slice(&[10, 10, 10]);
            }
        }
        let t = r.clone().trim(24);
        assert!(
            t.w < 130 && t.h < 130 && t.w >= 80 && t.h >= 80,
            "{}x{}",
            t.w,
            t.h
        );
        let blank = Raster::white(200, 300, 3).trim(24);
        assert_eq!((blank.w, blank.h), (200, 300));
    }

    #[test]
    fn halves_cover_odd_widths() {
        let (a, b) = Raster::white(101, 10, 3).halves();
        assert_eq!((a.w, b.w), (50, 51));
    }

    #[test]
    fn resize_only_shrinks() {
        let r = Raster::white(400, 800, 3).fit(Some(200), Some(1000));
        assert_eq!((r.w, r.h), (200, 400));
        let r = Raster::white(100, 100, 1).fit(Some(300), Some(300));
        assert_eq!((r.w, r.h), (100, 100));
    }

    #[test]
    fn tone_and_dither() {
        assert!(tone(1.0, 1.0).is_none());
        let lut = tone(1.0, 2.0).unwrap();
        assert!(lut[64] > 64 && lut[0] == 0 && lut[255] == 255);
        let mut r = Raster {
            w: 64,
            h: 8,
            ch: 1,
            data: vec![100; 64 * 8],
        };
        r.dither(2);
        assert!(r.data.iter().all(|&v| v == 0 || v == 255));
        let dark = r.data.iter().filter(|&&v| v == 0).count() as f32 / 512.0;
        assert!((dark - 0.61).abs() < 0.1, "{dark}");
    }

    #[test]
    fn deskew_straightens_rotated_text() {
        let flat = bars(400, 500);
        assert!(skew(&flat).abs() < 0.3);
        let tilted = rotate(&flat, -3.0);
        let found = skew(&tilted);
        assert!(found.abs() > 2.0 && found.abs() < 4.0, "{found}");
        let fixed = rotate(&tilted, found);
        assert!(skew(&fixed).abs() < 1.0);
    }

    #[test]
    fn encoders_round_trip() {
        let r = Raster::white(33, 21, 3);
        let (jpeg, ch) = r.encode_jpeg(80).unwrap();
        assert_eq!(ch, 1);
        let img = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((img.width(), img.height()), (33, 21));
        let (png, _) = r.encode_png().unwrap();
        assert!(png.starts_with(b"\x89PNG"));
    }
}
