//! Containers for adapted pages: CBZ, PDF and fixed-layout EPUB. No scripts, links or fonts.
use super::super::{Error, Result};
use super::pipeline::{Encoded, Format};
use std::{
    fmt::Write as _,
    io::{Cursor, Write},
    time::{SystemTime, UNIX_EPOCH},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub struct Meta {
    pub title: String,
    pub author: Option<String>,
    pub rtl: bool,
}

fn xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn entry(
    zip: &mut ZipWriter<Cursor<Vec<u8>>>,
    name: &str,
    data: &[u8],
    stored: bool,
) -> Result<()> {
    let method = if stored {
        CompressionMethod::Stored
    } else {
        CompressionMethod::Deflated
    };
    zip.start_file(
        name,
        SimpleFileOptions::default().compression_method(method),
    )?;
    zip.write_all(data)?;
    Ok(())
}

fn digits(n: usize) -> usize {
    n.to_string().len().max(4)
}

pub fn cbz(pages: &[Encoded], meta: &Meta) -> Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let width = digits(pages.len());
    for (i, p) in pages.iter().enumerate() {
        entry(
            &mut zip,
            &format!("{:0width$}.{}", i + 1, p.format.ext()),
            &p.data,
            true,
        )?;
    }
    let mut info = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<ComicInfo>");
    let _ = write!(info, "<Title>{}</Title>", xml(&meta.title));
    if let Some(a) = &meta.author {
        let _ = write!(info, "<Writer>{}</Writer>", xml(a));
    }
    let _ = writeln!(
        info,
        "<PageCount>{}</PageCount><Manga>{}</Manga></ComicInfo>",
        pages.len(),
        if meta.rtl { "YesAndRightToLeft" } else { "No" }
    );
    entry(&mut zip, "ComicInfo.xml", info.as_bytes(), false)?;
    Ok(zip.finish()?.into_inner())
}

/// PDF text string: literal for printable ASCII, UTF-16BE hex otherwise.
fn pdf_text(s: &str) -> String {
    if s.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        let mut out = String::from("(");
        for c in s.chars() {
            if matches!(c, '(' | ')' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out + ")"
    } else {
        let mut out = String::from("<FEFF");
        for u in s.encode_utf16() {
            let _ = write!(out, "{u:04X}");
        }
        out + ">"
    }
}

/// Concatenated IDAT data of an 8-bit, non-interlaced gray or RGB PNG made by this module.
fn idat(png: &[u8]) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut at = 8;
    while at + 12 <= png.len() {
        let n = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        let end = at + 8 + n;
        if end + 4 > png.len() {
            break;
        }
        match &png[at + 4..at + 8] {
            b"IHDR" if n == 13 && (png[at + 16], png[at + 20]) != (8, 0) => {
                return Err(Error::Comic);
            }
            b"IDAT" => data.extend_from_slice(&png[at + 8..end]),
            _ => {}
        }
        at = end + 4;
    }
    if data.is_empty() {
        Err(Error::Comic)
    } else {
        Ok(data)
    }
}

pub fn pdf(pages: &[Encoded], meta: &Meta) -> Result<Vec<u8>> {
    let n = pages.len();
    let mut out = b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = vec![0usize; 4 + 3 * n];
    let mut object = |out: &mut Vec<u8>, num: usize, head: &str, stream: Option<&[u8]>| {
        offsets[num] = out.len();
        let _ = write!(out, "{num} 0 obj\n{head}");
        if let Some(s) = stream {
            out.extend_from_slice(b"\nstream\n");
            out.extend_from_slice(s);
            out.extend_from_slice(b"\nendstream");
        }
        out.extend_from_slice(b"\nendobj\n");
    };
    let direction = if meta.rtl {
        " /ViewerPreferences << /Direction /R2L >>"
    } else {
        ""
    };
    object(
        &mut out,
        1,
        &format!("<< /Type /Catalog /Pages 2 0 R /PageLayout /SinglePage{direction} >>"),
        None,
    );
    let kids: String = (0..n).map(|i| format!("{} 0 R ", 4 + 3 * i)).collect();
    object(
        &mut out,
        2,
        &format!("<< /Type /Pages /Count {n} /Kids [{kids}] >>"),
        None,
    );
    let mut info = format!("<< /Title {} /Producer (Hanni)", pdf_text(&meta.title));
    if let Some(a) = &meta.author {
        let _ = write!(info, " /Author {}", pdf_text(a));
    }
    object(&mut out, 3, &(info + " >>"), None);
    for (i, p) in pages.iter().enumerate() {
        let (page, content, image) = (4 + 3 * i, 5 + 3 * i, 6 + 3 * i);
        // Treat pixels as 150 dpi so ordinary page sizes stay within PDF limits.
        let (w, h) = (f64::from(p.w) * 0.48, f64::from(p.h) * 0.48);
        object(
            &mut out,
            page,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.2} {h:.2}] /Resources << /XObject << /Im0 {image} 0 R >> >> /Contents {content} 0 R >>"
            ),
            None,
        );
        let draw = format!("q {w:.2} 0 0 {h:.2} 0 0 cm\n/Im0 Do\nQ");
        object(
            &mut out,
            content,
            &format!("<< /Length {} >>", draw.len()),
            Some(draw.as_bytes()),
        );
        let space = if p.channels == 1 {
            "/DeviceGray"
        } else {
            "/DeviceRGB"
        };
        let (filter, body) = match p.format {
            Format::Jpeg => ("/Filter /DCTDecode".to_string(), p.data.clone()),
            Format::Png => (
                format!(
                    "/Filter /FlateDecode /DecodeParms << /Predictor 15 /Colors {} /BitsPerComponent 8 /Columns {} >>",
                    p.channels, p.w
                ),
                idat(&p.data)?,
            ),
            Format::Webp | Format::Gif => return Err(Error::Comic),
        };
        object(
            &mut out,
            image,
            &format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {space} /BitsPerComponent 8 {filter} /Length {} >>",
                p.w,
                p.h,
                body.len()
            ),
            Some(&body),
        );
    }
    let xref = out.len();
    let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", offsets.len());
    for off in &offsets[1..] {
        let _ = writeln!(out, "{off:010} 00000 n ");
    }
    let _ = write!(
        out,
        "trailer\n<< /Size {} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        offsets.len()
    );
    Ok(out)
}

fn timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

pub fn epub(pages: &[Encoded], meta: &Meta) -> Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    entry(&mut zip, "mimetype", b"application/epub+zip", true)?;
    entry(
        &mut zip,
        "META-INF/container.xml",
        b"<?xml version=\"1.0\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>\n",
        false,
    )?;
    let width = digits(pages.len());
    let (mut manifest, mut spine, mut toc) = (String::new(), String::new(), String::new());
    for (i, p) in pages.iter().enumerate() {
        let id = format!("p{:0width$}", i + 1);
        let image = format!("images/{id}.{}", p.format.ext());
        let cover = if i == 0 {
            " properties=\"cover-image\""
        } else {
            ""
        };
        let _ = writeln!(
            manifest,
            "<item id=\"{id}\" href=\"{id}.xhtml\" media-type=\"application/xhtml+xml\"/>"
        );
        let _ = writeln!(
            manifest,
            "<item id=\"i{id}\" href=\"{image}\" media-type=\"{}\"{cover}/>",
            p.format.mime()
        );
        let _ = writeln!(spine, "<itemref idref=\"{id}\"/>");
        let _ = writeln!(toc, "<li><a href=\"{id}.xhtml\">Page {}</a></li>", i + 1);
        let page = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><meta charset=\"utf-8\"/><title>Page {n}</title><meta name=\"viewport\" content=\"width={w}, height={h}\"/><style>html,body{{margin:0;padding:0;width:{w}px;height:{h}px}}img{{display:block;width:{w}px;height:{h}px}}</style></head><body><img src=\"{image}\" alt=\"Page {n}\"/></body></html>\n",
            n = i + 1,
            w = p.w,
            h = p.h
        );
        entry(
            &mut zip,
            &format!("OEBPS/{id}.xhtml"),
            page.as_bytes(),
            false,
        )?;
        entry(&mut zip, &format!("OEBPS/{image}"), &p.data, true)?;
    }
    let nav = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><meta charset=\"utf-8\"/><title>{t}</title></head><body><nav epub:type=\"toc\"><ol>\n{toc}</ol></nav></body></html>\n",
        t = xml(&meta.title)
    );
    entry(&mut zip, "OEBPS/nav.xhtml", nav.as_bytes(), false)?;
    let creator = meta.author.as_ref().map_or(String::new(), |a| {
        format!("<dc:creator>{}</dc:creator>", xml(a))
    });
    let direction = if meta.rtl {
        " page-progression-direction=\"rtl\""
    } else {
        ""
    };
    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id\" prefix=\"rendition: http://www.idpf.org/vocab/rendition/#\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"id\">urn:uuid:{uuid}</dc:identifier><dc:title>{t}</dc:title>{creator}<dc:language>und</dc:language><meta property=\"dcterms:modified\">{when}</meta><meta property=\"rendition:layout\">pre-paginated</meta><meta property=\"rendition:orientation\">auto</meta><meta property=\"rendition:spread\">none</meta></metadata><manifest>\n<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n{manifest}</manifest><spine{direction}>\n{spine}</spine></package>\n",
        uuid = uuid::Uuid::new_v4(),
        t = xml(&meta.title),
        when = timestamp()
    );
    entry(&mut zip, "OEBPS/content.opf", opf.as_bytes(), false)?;
    Ok(zip.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::super::raster::Raster;
    use super::*;

    fn page(c: usize, png: bool) -> Encoded {
        let r = Raster::white(40, 30, c);
        let (data, channels) = if png {
            r.encode_png().unwrap()
        } else {
            r.encode_jpeg(80).unwrap()
        };
        Encoded {
            data,
            format: if png { Format::Png } else { Format::Jpeg },
            w: 40,
            h: 30,
            channels,
        }
    }

    #[test]
    fn pdf_structure_has_valid_xref() {
        let meta = Meta {
            title: "Café (1)".into(),
            author: Some("A".into()),
            rtl: true,
        };
        let pdf = pdf(&[page(3, false), page(1, true)], &meta).unwrap();
        let find = |needle: &str| {
            pdf.windows(needle.len())
                .position(|w| w == needle.as_bytes())
        };
        assert!(
            find("/Direction /R2L").is_some()
                && find("/Count 2").is_some()
                && find("<FEFF").is_some()
        );
        let xref = find("xref\n0 ").unwrap();
        let table = String::from_utf8_lossy(&pdf[xref..]).into_owned();
        let rows: Vec<&str> = table.lines().skip(2).take(10).collect();
        assert_eq!(rows.len(), 10);
        for (num, row) in rows.iter().enumerate().skip(1) {
            let off: usize = row[..10].parse().unwrap();
            assert!(
                pdf[off..].starts_with(format!("{num} 0 obj").as_bytes()),
                "{num}"
            );
        }
    }

    #[test]
    fn epub_is_fixed_layout_without_scripts() {
        let meta = Meta {
            title: "A & B".into(),
            author: None,
            rtl: true,
        };
        let bytes = epub(&[page(3, false)], &meta).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert_eq!(zip.by_index(0).unwrap().name().unwrap(), "mimetype");
        let mut opf = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("OEBPS/content.opf").unwrap(), &mut opf)
            .unwrap();
        assert!(opf.contains("pre-paginated") && opf.contains("rtl") && opf.contains("A &amp; B"));
        assert!(!opf.contains("script"));
    }

    #[test]
    fn timestamp_has_iso_shape() {
        let t = timestamp();
        assert_eq!((t.len(), &t[4..5], &t[10..11]), (20, "-", "T"));
    }

    #[test]
    fn cbz_names_sort_and_declare_direction() {
        let meta = Meta {
            title: "T".into(),
            author: Some("W".into()),
            rtl: true,
        };
        let bytes = cbz(&[page(3, false), page(3, false)], &meta).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert_eq!(zip.by_index(0).unwrap().name().unwrap(), "0001.jpg");
        let mut info = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("ComicInfo.xml").unwrap(), &mut info)
            .unwrap();
        assert!(info.contains("YesAndRightToLeft") && info.contains("<Writer>W</Writer>"));
    }
}
