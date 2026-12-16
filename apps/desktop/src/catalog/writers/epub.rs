//! KEPUB: EPUB 3 with Kobo span markup (one span per sentence) and wrapper
//! divs. Only XHTML, one stylesheet and raster images are written.
use super::{Block, Book, Result, contents, inline, language, xml};
use std::io::{Cursor, Write};
use uuid::Uuid;
use zip::{ZipWriter, write::SimpleFileOptions};

const CSS: &str = "body{margin:0;padding:0}h1,h2,h3,h4,h5,h6{margin:1.2em 0 .5em;line-height:1.25}p{margin:.6em 0;text-align:left}\
blockquote,.q{margin-left:1.5em;font-style:italic}pre{white-space:pre-wrap}.image{text-align:center;margin:1em 0}img{max-width:100%;height:auto}hr{margin:1.5em 0}\
.i1{margin-left:1.5em}.i2{margin-left:3em}.i3{margin-left:4.5em}.i4{margin-left:6em}.i5{margin-left:7.5em}.i6{margin-left:9em}.i7{margin-left:10.5em}.i8{margin-left:12em}";

/// Split into sentences, keeping trailing spaces with the sentence.
fn sentences(s: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut out = Vec::new();
    let (mut start, mut i, mut term) = (0, 0, false);
    while i < chars.len() {
        let c = chars[i].1;
        if matches!(
            c,
            '.' | '!' | '?' | '\u{2026}' | '\u{3002}' | '\u{ff01}' | '\u{ff1f}'
        ) {
            term = true;
        } else if term
            && matches!(
                c,
                '"' | '\'' | '\u{201d}' | '\u{2019}' | ')' | ']' | '\u{bb}'
            )
        {
        } else if term && c.is_whitespace() {
            let mut j = i;
            while j < chars.len() && chars[j].1.is_whitespace() {
                j += 1;
            }
            let end = chars.get(j).map_or(s.len(), |x| x.0);
            out.push(&s[start..end]);
            start = end;
            i = j;
            term = false;
            continue;
        } else {
            term = false;
        }
        i += 1;
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

struct Spans {
    paragraph: usize,
    span: usize,
}
impl Spans {
    fn wrap(&mut self, text: &str) -> String {
        sentences(text)
            .into_iter()
            .map(|s| {
                self.span += 1;
                format!(
                    "<span class=\"koboSpan\" id=\"kobo.{}.{}\">{}</span>",
                    self.paragraph,
                    self.span,
                    xml(s)
                )
            })
            .collect()
    }
    fn next(&mut self) {
        self.paragraph += 1;
        self.span = 0;
    }
}

pub(super) fn write(book: &Book) -> Result<Vec<u8>> {
    let images = super::used_images(book, &["image/png", "image/jpeg", "image/gif"]);
    let lang = language(&book.meta.language).unwrap_or_else(|| "und".into());
    let title = xml(&book.meta.title);
    let id = if book.meta.identifier.is_empty() {
        format!("urn:uuid:{}", Uuid::new_v4())
    } else {
        book.meta.identifier.clone()
    };
    let toc = contents(book);

    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflate = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    z.start_file("mimetype", stored)?;
    z.write_all(b"application/epub+zip")?;
    z.start_file("META-INF/container.xml", deflate)?;
    z.write_all(b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>\n")?;
    z.start_file("OEBPS/style.css", deflate)?;
    z.write_all(CSS.as_bytes())?;

    let mut manifest = String::from(
        "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n<item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>\n<item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>\n",
    );
    let mut spine = String::new();
    for (n, ch) in book.chapters.iter().enumerate() {
        let mut spans = Spans {
            paragraph: 0,
            span: 0,
        };
        let mut body = String::new();
        for b in ch {
            spans.next();
            match b {
                Block::Heading(level, runs) => {
                    let t = inline(runs, ("b", "i", "code"), "<br/>", |t| spans.wrap(t));
                    body.push_str(&format!("<h{level}>{t}</h{level}>\n"));
                }
                Block::Para {
                    runs,
                    indent,
                    quote,
                } => {
                    let t = inline(runs, ("b", "i", "code"), "<br/>", |t| spans.wrap(t));
                    let mut class = Vec::new();
                    if *quote {
                        class.push("q".to_owned());
                    }
                    if *indent > 0 {
                        class.push(format!("i{}", (*indent).min(8)));
                    }
                    if class.is_empty() {
                        body.push_str(&format!("<p>{t}</p>\n"));
                    } else {
                        body.push_str(&format!("<p class=\"{}\">{t}</p>\n", class.join(" ")));
                    }
                }
                Block::Pre(t) => {
                    let t = spans.wrap(t);
                    body.push_str(&format!("<pre>{t}</pre>\n"));
                }
                Block::Image { id, alt } => {
                    if images.contains_key(id) {
                        body.push_str(&format!(
                            "<div class=\"image\"><span class=\"koboSpan\" id=\"kobo.{}.1\"><img src=\"../images/img{id}.{}\" alt=\"{}\"/></span></div>\n",
                            spans.paragraph,
                            images[id].ext(),
                            xml(alt)
                        ));
                    }
                }
                Block::Rule => body.push_str("<hr/>\n"),
            }
        }
        let page = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"{lang}\" lang=\"{lang}\">\n<head><meta charset=\"utf-8\"/><title>{}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"../style.css\"/></head>\n<body>\n<div id=\"book-columns\"><div id=\"book-inner\">\n{body}</div></div>\n</body>\n</html>\n",
            xml(&toc[n].1)
        );
        z.start_file(format!("OEBPS/text/ch{:04}.xhtml", n + 1), deflate)?;
        z.write_all(page.as_bytes())?;
        manifest.push_str(&format!(
            "<item id=\"ch{0}\" href=\"text/ch{0:04}.xhtml\" media-type=\"application/xhtml+xml\"/>\n",
            n + 1
        ));
        spine.push_str(&format!("<itemref idref=\"ch{}\"/>\n", n + 1));
    }
    for (i, img) in &images {
        z.start_file(format!("OEBPS/images/img{i}.{}", img.ext()), stored)?;
        z.write_all(&img.data)?;
        let cover = if book.cover == Some(*i) {
            " properties=\"cover-image\""
        } else {
            ""
        };
        manifest.push_str(&format!(
            "<item id=\"img{i}\" href=\"images/img{i}.{}\" media-type=\"{}\"{cover}/>\n",
            img.ext(),
            img.mime
        ));
    }

    let mut nav = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><meta charset=\"utf-8\"/><title>Contents</title></head><body><nav epub:type=\"toc\" id=\"toc\"><ol>\n",
    );
    let mut ncx = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\"><head><meta name=\"dtb:uid\" content=\"{}\"/><meta name=\"dtb:depth\" content=\"1\"/></head><docTitle><text>{title}</text></docTitle><navMap>\n",
        xml(&id)
    );
    for (i, t) in &toc {
        nav.push_str(&format!(
            "<li><a href=\"text/ch{:04}.xhtml\">{}</a></li>\n",
            i + 1,
            xml(t)
        ));
        ncx.push_str(&format!(
            "<navPoint id=\"n{0}\" playOrder=\"{0}\"><navLabel><text>{1}</text></navLabel><content src=\"text/ch{0:04}.xhtml\"/></navPoint>\n",
            i + 1,
            xml(t)
        ));
    }
    nav.push_str("</ol></nav></body></html>\n");
    ncx.push_str("</navMap></ncx>\n");
    z.start_file("OEBPS/nav.xhtml", deflate)?;
    z.write_all(nav.as_bytes())?;
    z.start_file("OEBPS/toc.ncx", deflate)?;
    z.write_all(ncx.as_bytes())?;

    let mut meta = format!(
        "<dc:identifier id=\"bookid\">{}</dc:identifier>\n<dc:title>{title}</dc:title>\n<dc:language>{lang}</dc:language>\n",
        xml(&id)
    );
    for a in &book.meta.authors {
        meta.push_str(&format!("<dc:creator>{}</dc:creator>\n", xml(a)));
    }
    for (tag, v) in [
        ("publisher", &book.meta.publisher),
        ("date", &book.meta.date),
        ("description", &book.meta.description),
    ] {
        if !v.is_empty() {
            meta.push_str(&format!("<dc:{tag}>{}</dc:{tag}>\n", xml(v)));
        }
    }
    if let Some(c) = book.cover.filter(|c| images.contains_key(c)) {
        meta.push_str(&format!("<meta name=\"cover\" content=\"img{c}\"/>\n"));
    }
    meta.push_str(&format!(
        "<meta property=\"dcterms:modified\">{}</meta>\n",
        super::iso_now()
    ));
    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"bookid\" xml:lang=\"{lang}\">\n<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n{meta}</metadata>\n<manifest>\n{manifest}</manifest>\n<spine toc=\"ncx\">\n{spine}</spine>\n</package>\n"
    );
    z.start_file("OEBPS/content.opf", deflate)?;
    z.write_all(opf.as_bytes())?;
    Ok(z.finish()?.into_inner())
}
