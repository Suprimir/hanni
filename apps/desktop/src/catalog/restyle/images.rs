//! Bounded image transformation and deterministic cover generation.
use super::options::{Format, Images};
use image::{
    DynamicImage, ImageDecoder, ImageReader, Limits, Rgb, RgbImage,
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType as PngFilter, PngEncoder},
        webp::WebPEncoder,
    },
    imageops::FilterType,
};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use unicode_normalization::UnicodeNormalization;

/// Largest image (in pixels) decoded or encoded.
const MAX_PIXELS: u64 = 40_000_000;

pub(super) fn format_of(media: &str, path: &str) -> Option<Format> {
    match media.to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => return Some(Format::Jpeg),
        "image/png" => return Some(Format::Png),
        "image/webp" => return Some(Format::Webp),
        _ => {}
    }
    match super::refs::extension(path).as_str() {
        "jpg" | "jpeg" if media.starts_with("image/") => Some(Format::Jpeg),
        "png" if media.starts_with("image/") => Some(Format::Png),
        "webp" if media.starts_with("image/") => Some(Format::Webp),
        _ => None,
    }
}

fn limits() -> Limits {
    let mut l = Limits::default();
    l.max_image_width = Some(16_384);
    l.max_image_height = Some(16_384);
    l.max_alloc = Some(512 << 20);
    l
}

fn decode(data: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    reader.limits(limits());
    let (w, h) = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    if u64::from(w) * u64::from(h) > MAX_PIXELS || w == 0 || h == 0 {
        return None;
    }
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(o) = orientation {
        image.apply_orientation(o);
    }
    Some(image)
}

fn flatten(image: &DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let rgba = image.to_rgba8();
    let mut out = RgbImage::new(rgba.width(), rgba.height());
    for (x, y, p) in rgba.enumerate_pixels() {
        let a = u32::from(p[3]);
        let mix = |c: u8| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8;
        out.put_pixel(x, y, Rgb([mix(p[0]), mix(p[1]), mix(p[2])]));
    }
    out
}

fn encode(image: &DynamicImage, format: Format, quality: u8, gray: bool) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    match format {
        Format::Jpeg => {
            let rgb = flatten(image);
            let image = if gray {
                DynamicImage::ImageLuma8(DynamicImage::ImageRgb8(rgb).to_luma8())
            } else {
                DynamicImage::ImageRgb8(rgb)
            };
            JpegEncoder::new_with_quality(&mut out, quality)
                .encode_image(&image)
                .ok()?;
        }
        Format::Png => {
            let encoder =
                PngEncoder::new_with_quality(&mut out, CompressionType::Best, PngFilter::Adaptive);
            image.write_with_encoder(encoder).ok()?;
        }
        Format::Webp => {
            let image = if image.color().has_alpha() {
                DynamicImage::ImageRgba8(image.to_rgba8())
            } else {
                DynamicImage::ImageRgb8(image.to_rgb8())
            };
            image
                .write_with_encoder(WebPEncoder::new_lossless(&mut out))
                .ok()?;
        }
    }
    Some(out)
}

/// Transforms one book image. `None` keeps the original bytes: undecodable or oversized
/// images, and results that are not smaller when no pixel or format change was requested.
pub(super) fn transform(data: &[u8], source: Format, p: &Images) -> Option<(Vec<u8>, Format)> {
    let mut image = decode(data)?;
    let target = p.format.unwrap_or(source);
    let mut pixels_changed = false;
    if p.width.is_some() || p.height.is_some() {
        let (bw, bh) = (p.width.unwrap_or(u32::MAX), p.height.unwrap_or(u32::MAX));
        if image.width() > bw || image.height() > bh {
            image = image.resize(bw, bh, FilterType::Lanczos3);
            pixels_changed = true;
        }
    }
    if let Some(c) = p.contrast.filter(|c| *c != 0.0) {
        image = image.adjust_contrast(c);
        pixels_changed = true;
    }
    if p.grayscale {
        image = image.grayscale();
        pixels_changed = true;
    }
    let out = encode(&image, target, p.quality.unwrap_or(85), p.grayscale)?;
    if !pixels_changed && target == source && out.len() >= data.len() {
        return None;
    }
    Some((out, target))
}

/// Validates a user-chosen cover. JPEG and PNG pass through unchanged; other
/// decodable formats become PNG.
pub(super) fn user_cover(data: &[u8]) -> Option<(Vec<u8>, Format)> {
    let guessed = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?
        .format()?;
    let image = decode(data)?;
    match guessed {
        image::ImageFormat::Jpeg => Some((data.to_vec(), Format::Jpeg)),
        image::ImageFormat::Png => Some((data.to_vec(), Format::Png)),
        _ => encode(&image, Format::Png, 90, false).map(|d| (d, Format::Png)),
    }
}

const GLYPHS: &[(char, [u8; 7])] = &[
    (
        'A',
        [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
    ),
    (
        'B',
        [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
    ),
    (
        'C',
        [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
    ),
    (
        'D',
        [
            0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110,
        ],
    ),
    (
        'E',
        [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
    ),
    (
        'F',
        [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
    ),
    (
        'G',
        [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111,
        ],
    ),
    (
        'H',
        [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
    ),
    (
        'I',
        [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
    ),
    (
        'J',
        [
            0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100,
        ],
    ),
    (
        'K',
        [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
    ),
    (
        'L',
        [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
    ),
    (
        'M',
        [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
    ),
    (
        'N',
        [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
    ),
    (
        'O',
        [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
    ),
    (
        'P',
        [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
    ),
    (
        'Q',
        [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
    ),
    (
        'R',
        [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
    ),
    (
        'S',
        [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
    ),
    (
        'T',
        [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
    ),
    (
        'U',
        [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
    ),
    (
        'V',
        [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
    ),
    (
        'W',
        [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001,
        ],
    ),
    (
        'X',
        [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
    ),
    (
        'Y',
        [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
    ),
    (
        'Z',
        [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
    ),
    (
        '0',
        [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
    ),
    (
        '1',
        [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
    ),
    (
        '2',
        [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
    ),
    (
        '3',
        [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
    ),
    (
        '4',
        [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
    ),
    (
        '5',
        [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
    ),
    (
        '6',
        [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
    ),
    (
        '7',
        [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
    ),
    (
        '8',
        [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
    ),
    (
        '9',
        [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
    ),
    ('.', [0, 0, 0, 0, 0, 0b01100, 0b01100]),
    (',', [0, 0, 0, 0, 0b01100, 0b00100, 0b01000]),
    (':', [0, 0b01100, 0b01100, 0, 0b01100, 0b01100, 0]),
    (
        '!',
        [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0, 0b00100],
    ),
    (
        '?',
        [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0, 0b00100],
    ),
    ('\'', [0b00100, 0b00100, 0b01000, 0, 0, 0, 0]),
    ('-', [0, 0, 0, 0b11111, 0, 0, 0]),
    (
        '(',
        [
            0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010,
        ],
    ),
    (
        ')',
        [
            0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000,
        ],
    ),
    (
        '&',
        [
            0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101,
        ],
    ),
    (
        '/',
        [
            0b00001, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b10000,
        ],
    ),
    ('+', [0, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0]),
];

fn fold(text: &str) -> String {
    text.nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .flat_map(|c| c.to_uppercase())
        .map(|c| match c {
            ' ' | '\t' | '\n' | '\r' => ' ',
            '’' | '‘' | '"' | '“' | '”' => '\'',
            '–' | '—' | '_' => '-',
            c if GLYPHS.iter().any(|(g, _)| *g == c) => c,
            _ => '?',
        })
        .collect()
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        while word.len() > width {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            lines.push(word.drain(..width).collect());
        }
        let word: String = word.into_iter().collect();
        if line.is_empty() {
            line = word;
        } else if line.chars().count() + 1 + word.chars().count() <= width {
            line.push(' ');
            line.push_str(&word);
        } else {
            lines.push(std::mem::replace(&mut line, word));
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn draw(image: &mut RgbImage, text: &str, scale: u32, y: u32, colour: Rgb<u8>) {
    let advance = 6 * scale;
    let width = text.chars().count() as u32 * advance - scale;
    let mut x = (image.width().saturating_sub(width)) / 2;
    for c in text.chars() {
        if let Some((_, rows)) = GLYPHS.iter().find(|(g, _)| *g == c) {
            for (ry, row) in rows.iter().enumerate() {
                for cx in 0..5u32 {
                    if row >> (4 - cx) & 1 == 1 {
                        for dy in 0..scale {
                            for dx in 0..scale {
                                let (px, py) = (x + cx * scale + dx, y + ry as u32 * scale + dy);
                                if px < image.width() && py < image.height() {
                                    image.put_pixel(px, py, colour);
                                }
                            }
                        }
                    }
                }
            }
        }
        x += advance;
    }
}

fn hsl(h: f32, s: f32, l: f32) -> Rgb<u8> {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let f = |v: f32| ((v + m) * 255.0).round() as u8;
    Rgb([f(r), f(g), f(b)])
}

/// Renders a 800x1200 PNG cover from the title and authors. The colour is derived
/// from the text, so the same book always gets the same cover. Only Latin letters,
/// digits and basic punctuation are drawn; other characters appear as `?`.
pub(super) fn generate(title: &str, author: &str) -> Vec<u8> {
    let digest = Sha256::digest(format!("{title}\n{author}"));
    let hue = (u16::from(digest[0]) << 8 | u16::from(digest[1])) as f32 % 360.0;
    let background = hsl(hue, 0.45, 0.22);
    let accent = hsl((hue + 30.0) % 360.0, 0.55, 0.62);
    let ink = Rgb([245, 242, 235]);
    let (w, h) = (800u32, 1200u32);
    let mut image = RgbImage::from_pixel(w, h, background);
    for (x, y) in (0..w).flat_map(|x| (0..h).map(move |y| (x, y))) {
        let edge = x.min(y).min(w - 1 - x).min(h - 1 - y);
        if (36..44).contains(&edge) {
            image.put_pixel(x, y, accent);
        }
    }
    let title = fold(if title.trim().is_empty() {
        "Untitled"
    } else {
        title
    });
    let (scale, lines) = [10u32, 8, 6, 5, 4, 3]
        .into_iter()
        .map(|s| (s, wrap(&title, ((w - 160) / (6 * s)) as usize)))
        .find(|(s, l)| l.len() as u32 * 9 * s <= 620)
        .unwrap_or_else(|| (3, wrap(&title, ((w - 160) / 18) as usize)));
    let shown = lines.iter().take(((620 / (9 * scale)) as usize).max(1));
    let mut y = 180;
    for line in shown {
        draw(&mut image, line, scale, y, ink);
        y += 9 * scale;
    }
    for x in 160..w - 160 {
        for t in 0..6 {
            image.put_pixel(x, y + 30 + t, accent);
        }
    }
    let author = fold(author);
    let lines = wrap(&author, ((w - 160) / 30) as usize);
    let mut y = h - 160 - 12 * 5.min(lines.len() as u32).min(3);
    for line in lines.iter().take(3) {
        draw(&mut image, line, 5, y, ink);
        y += 45;
    }
    let mut out = Vec::new();
    let encoder =
        PngEncoder::new_with_quality(&mut out, CompressionType::Best, PngFilter::Adaptive);
    DynamicImage::ImageRgb8(image)
        .write_with_encoder(encoder)
        .expect("in-memory PNG encoding");
    out
}
