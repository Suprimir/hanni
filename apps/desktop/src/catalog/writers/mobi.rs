//! Legacy MOBI 6 (PalmDB, uncompressed UTF-8 text, EXTH metadata, GIF/JPEG/PNG
//! image records). Not KF8: no index records, no compression, no fonts.
use super::{Block, Book, Error, Result, inline, language, xml};

const RECORD: usize = 4096;

fn u16b(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_be_bytes());
}
fn u32b(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_be_bytes());
}
fn put(h: &mut [u8], at: usize, x: u32) {
    h[at - 0x10..at - 0x10 + 4].copy_from_slice(&x.to_be_bytes());
}

fn html(book: &Book, rec: &std::collections::BTreeMap<usize, usize>) -> String {
    let mut h = format!(
        "<html><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=utf-8\"/><title>{0}</title></head><body>\n",
        xml(&book.meta.title)
    );

    let mut byline = (!book.meta.authors.is_empty())
        .then(|| format!("<p><i>{}</i></p>\n", xml(&book.meta.authors.join(", "))));
    if !super::starts_with_title(book) {
        h.push_str(&format!("<h1>{}</h1>\n", xml(&book.meta.title)));
        if let Some(credit) = byline.take() {
            h.push_str(&credit);
        }
    }
    for (n, chapter) in book.chapters.iter().enumerate() {
        if n > 0 {
            h.push_str("<mbp:pagebreak/>");
        }
        h.push_str(&format!("<a id=\"c{}\" name=\"c{}\"></a>\n", n + 1, n + 1));
        for b in chapter {
            match b {
                Block::Heading(level, runs) => {
                    let t = inline(runs, ("b", "i", "code"), "<br/>", xml);
                    h.push_str(&format!("<h{level}>{t}</h{level}>\n"));
                }
                Block::Para {
                    runs,
                    indent,
                    quote,
                } => {
                    let t = inline(runs, ("b", "i", "code"), "<br/>", xml);
                    let depth = if *quote { (*indent).max(1) } else { 0 };
                    let pad = " "
                        .repeat(usize::from(indent - if *quote { 1.min(*indent) } else { 0 }) * 4);
                    h.push_str(&"<blockquote>".repeat(depth.into()));
                    h.push_str(&format!("<p>{pad}{t}</p>"));
                    h.push_str(&"</blockquote>".repeat(depth.into()));
                    h.push('\n');
                }
                Block::Pre(t) => {
                    for l in t.split('\n') {
                        h.push_str(&format!("<p><code>{}</code></p>\n", xml(l)));
                    }
                }
                Block::Image { id, alt } => {
                    if let Some(r) = rec.get(id) {
                        h.push_str(&format!(
                            "<div align=\"center\"><img recindex=\"{r:05}\" alt=\"{}\"/></div>\n",
                            xml(alt)
                        ));
                    }
                }
                Block::Rule => h.push_str("<hr/>\n"),
            }
            if let Some(credit) = byline.take() {
                h.push_str(&credit);
            }
        }
    }
    h.push_str("</body></html>");
    h
}

pub(super) fn write(book: &Book) -> Result<Vec<u8>> {
    let images = super::used_images(book, &["image/png", "image/jpeg", "image/gif"]);
    let order: Vec<usize> = images.keys().copied().collect();
    let rec: std::collections::BTreeMap<usize, usize> = order
        .iter()
        .enumerate()
        .map(|(i, id)| (*id, i + 1))
        .collect();
    let text = html(book, &rec).into_bytes();

    // Text records end on UTF-8 character boundaries, so no trailing data.
    let mut records: Vec<Vec<u8>> = vec![Vec::new()];
    let mut pos = 0;
    while pos < text.len() {
        let mut end = (pos + RECORD).min(text.len());
        while end < text.len() && end > pos && (text[end] & 0xC0) == 0x80 {
            end -= 1;
        }
        records.push(text[pos..end].to_vec());
        pos = end;
    }
    let text_records = records.len() - 1;
    if text_records == 0 || text_records > 60_000 {
        return Err(Error::KindleLimit);
    }
    for id in &order {
        records.push(images[id].data.to_vec());
    }
    let flis_index = records.len();
    records.push(
        b"FLIS\0\0\0\x08\0\x41\0\0\0\0\0\0\xff\xff\xff\xff\0\x01\0\x03\0\0\0\x03\0\0\0\x01\xff\xff\xff\xff".to_vec(),
    );
    let mut fcis = b"FCIS\0\0\0\x14\0\0\0\x10\0\0\0\x01\0\0\0\0".to_vec();
    u32b(&mut fcis, text.len() as u32);
    fcis.extend_from_slice(b"\0\0\0\0\0\0\0\x20\0\0\0\x08\0\x01\0\x01\0\0\0\0");
    let fcis_index = records.len();
    records.push(fcis);
    records.push(vec![0xe9, 0x8e, 0x0d, 0x0a]);

    // EXTH metadata.
    let mut exth_records: Vec<(u32, Vec<u8>)> = Vec::new();
    for a in &book.meta.authors {
        exth_records.push((100, a.as_bytes().to_vec()));
    }
    for (kind, v) in [
        (101, &book.meta.publisher),
        (103, &book.meta.description),
        (106, &book.meta.date),
        (524, &language(&book.meta.language).unwrap_or_default()),
        (503, &book.meta.title),
    ] {
        if !v.is_empty() {
            exth_records.push((kind, v.as_bytes().to_vec()));
        }
    }
    if let Some(c) = book.cover.and_then(|c| rec.get(&c)) {
        exth_records.push((201, ((c - 1) as u32).to_be_bytes().to_vec()));
        exth_records.push((202, ((c - 1) as u32).to_be_bytes().to_vec()));
    }
    let mut exth = Vec::new();
    exth.extend_from_slice(b"EXTH");
    let size: usize = exth_records.iter().map(|(_, d)| 8 + d.len()).sum::<usize>() + 12;
    u32b(&mut exth, size as u32);
    u32b(&mut exth, exth_records.len() as u32);
    for (kind, data) in &exth_records {
        u32b(&mut exth, *kind);
        u32b(&mut exth, 8 + data.len() as u32);
        exth.extend_from_slice(data);
    }
    while exth.len() % 4 != 0 {
        exth.push(0);
    }

    let name = book.meta.title.as_bytes();
    let first_image = if images.is_empty() {
        u32::MAX
    } else {
        text_records as u32 + 1
    };
    let mut h = vec![0u8; 232];
    h[..4].copy_from_slice(b"MOBI");
    put(&mut h, 0x14, 232);
    put(&mut h, 0x18, 2);
    put(&mut h, 0x1c, 65001);
    put(&mut h, 0x20, uuid::Uuid::new_v4().as_u128() as u32);
    put(&mut h, 0x24, 6);
    for at in (0x28..=0x4c).step_by(4) {
        put(&mut h, at, u32::MAX);
    }
    put(&mut h, 0x50, text_records as u32 + 1);
    put(&mut h, 0x54, 16 + 232 + exth.len() as u32);
    put(&mut h, 0x58, name.len() as u32);
    put(
        &mut h,
        0x5c,
        if book.meta.language.starts_with("en") {
            9
        } else {
            0
        },
    );
    put(&mut h, 0x68, 6);
    put(&mut h, 0x6c, first_image);
    put(&mut h, 0x80, 0x50);
    put(&mut h, 0xa4, u32::MAX);
    put(&mut h, 0xa8, u32::MAX);
    h[0xc0 - 0x10..0xc0 - 0x10 + 2].copy_from_slice(&1u16.to_be_bytes());
    h[0xc2 - 0x10..0xc2 - 0x10 + 2].copy_from_slice(&(text_records as u16).to_be_bytes());
    put(&mut h, 0xc4, 1);
    put(&mut h, 0xc8, fcis_index as u32);
    put(&mut h, 0xcc, 1);
    put(&mut h, 0xd0, flis_index as u32);
    put(&mut h, 0xd4, 1);
    put(&mut h, 0xe0, u32::MAX);
    put(&mut h, 0xe8, u32::MAX);
    put(&mut h, 0xec, u32::MAX);
    put(&mut h, 0xf4, u32::MAX);

    let mut r0 = Vec::new();
    u16b(&mut r0, 1); // no compression
    u16b(&mut r0, 0);
    u32b(&mut r0, text.len() as u32);
    u16b(&mut r0, text_records as u16);
    u16b(&mut r0, RECORD as u16);
    u16b(&mut r0, 0);
    u16b(&mut r0, 0);
    r0.extend_from_slice(&h);
    r0.extend_from_slice(&exth);
    r0.extend_from_slice(name);
    r0.extend_from_slice(&[0; 4]);
    while r0.len() % 4 != 0 {
        r0.push(0);
    }
    records[0] = r0;

    // PalmDB container.
    let mut out = Vec::new();
    let mut label: Vec<u8> = book
        .meta
        .title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c as u8
            } else {
                b'_'
            }
        })
        .take(31)
        .collect();
    label.resize(32, 0);
    out.extend_from_slice(&label);
    u16b(&mut out, 0);
    u16b(&mut out, 0);
    let now = (super::unix_now() + 2_082_844_800) as u32;
    for t in [now, now, 0] {
        u32b(&mut out, t);
    }
    for _ in 0..3 {
        u32b(&mut out, 0);
    }
    out.extend_from_slice(b"BOOKMOBI");
    u32b(&mut out, 2 * records.len() as u32 - 1);
    u32b(&mut out, 0);
    u16b(&mut out, records.len() as u16);
    let mut offset = 78 + 8 * records.len() + 2;
    for (i, r) in records.iter().enumerate() {
        u32b(&mut out, offset as u32);
        out.push(0);
        out.extend_from_slice(&(2 * i as u32).to_be_bytes()[1..]);
        offset += r.len();
    }
    out.extend_from_slice(&[0, 0]);
    for r in &records {
        out.extend_from_slice(r);
    }
    Ok(out)
}
