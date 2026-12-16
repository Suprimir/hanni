//! One-shot offline document importer. Input is the reviewed display name,
//! modification time and document bytes. Only a self-contained EPUB leaves.
mod docx;
mod html;
mod rtf;

use std::io::{self, BufRead, Cursor, Read, Write};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const MAX: usize = 64 << 20;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| {
            matches!(c, '\t' | '\n' | '\r') || *c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}')
        })
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[derive(Default)]
struct Document {
    title: String,
    author: String,
    lang: String,
    body: String,
    images: Vec<Picture>,
    total: usize,
}
struct Picture {
    name: String,
    mime: &'static str,
    bytes: Vec<u8>,
}
impl Document {
    fn picture(&mut self, bytes: Vec<u8>) -> Result<Option<String>> {
        let (ext, mime) = match image::guess_format(&bytes) {
            Ok(image::ImageFormat::Png) => ("png", "image/png"),
            Ok(image::ImageFormat::Jpeg) => ("jpg", "image/jpeg"),
            Ok(image::ImageFormat::WebP) => ("webp", "image/webp"),
            Ok(image::ImageFormat::Gif) => ("gif", "image/gif"),
            _ => return Ok(None),
        };
        self.total += bytes.len();
        if self.images.len() >= 2000 || self.total > MAX || bytes.len() > 16 << 20 {
            return Err("image limit".into());
        }
        let name = format!("image{}.{}", self.images.len(), ext);
        self.images.push(Picture {
            name: name.clone(),
            mime,
            bytes,
        });
        Ok(Some(name))
    }

    fn package(self, fallback: &str, modified: &str) -> Result<Vec<u8>> {
        if self.body.len() > 32 << 20 {
            return Err("document too long".into());
        }
        let mut body = format!(
            r#"<body xmlns="http://www.w3.org/1999/xhtml" id="start">{}</body>"#,
            self.body
        );
        let xml = roxmltree::Document::parse_with_options(
            &body,
            roxmltree::ParsingOptions {
                nodes_limit: 480_000,
                ..Default::default()
            },
        )?;
        let mut titles = Vec::new();
        let mut inserts = Vec::new();
        let mut readable = false;
        let mut intro = false;
        let mut first = None;
        for n in xml.descendants() {
            if (n.is_text() && n.text().is_some_and(|v| !v.trim().is_empty()))
                || n.has_tag_name("img")
            {
                readable = true;
            }
            let tag = n.tag_name().name();
            // Search and accessibility use body text offsets. Separate adjacent
            // blocks in the XHTML itself so table cells do not run together.
            if readable
                && matches!(
                    tag,
                    "p" | "li"
                        | "td"
                        | "th"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "blockquote"
                        | "div"
                        | "br"
                )
            {
                inserts.push((n.range().start, " ".to_owned()));
            }
            if !matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                continue;
            }
            let text = n
                .descendants()
                .filter(|v| v.is_text())
                .filter_map(|v| v.text())
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if text.is_empty() {
                continue;
            }
            if first.is_none() {
                intro = readable;
                first = Some(text.clone())
            }
            if titles.len() >= 9999 {
                return Err("heading limit".into());
            }
            let id = if let Some(id) = n.attribute("id") {
                escape(id)
            } else {
                let id = format!("heading{}", titles.len());
                inserts.push((n.range().start + tag.len() + 1, format!(" id=\"{id}\"")));
                id
            };
            titles.push((id, escape(&text.chars().take(200).collect::<String>())));
        }
        if !readable {
            return Err("empty document".into());
        }
        drop(xml);
        if !inserts.is_empty() {
            let mut output = String::with_capacity(body.len() + inserts.len() * 20);
            let mut start = 0;
            for (at, id) in inserts {
                output.push_str(&body[start..at]);
                output.push_str(&id);
                start = at
            }
            output.push_str(&body[start..]);
            body = output;
        }
        let title = if self.title.trim().is_empty() {
            first.as_deref().unwrap_or(fallback)
        } else {
            self.title.trim()
        };
        let title = escape(&title.chars().take(512).collect::<String>());
        if intro || titles.is_empty() {
            titles.insert(0, ("start".into(), title.clone()))
        }
        let toc = titles
            .into_iter()
            .map(|(id, label)| format!("<li><a href=\"text.xhtml#{id}\">{label}</a></li>"))
            .collect::<String>();
        let author = if self.author.trim().is_empty() {
            String::new()
        } else {
            format!(
                "<dc:creator>{}</dc:creator>",
                escape(&self.author.trim().chars().take(512).collect::<String>())
            )
        };
        let lang = if self.lang.is_empty()
            || self.lang.len() > 35
            || !self
                .lang
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            "und"
        } else {
            &self.lang
        };
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let compressed = stored.compression_method(CompressionMethod::Deflated);
        zip.start_file("mimetype", stored)?;
        zip.write_all(b"application/epub+zip")?;
        zip.start_file("META-INF/container.xml", compressed)?;
        zip.write_all(br#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#)?;
        let mut items = String::new();
        for (i, img) in self.images.into_iter().enumerate() {
            items.push_str(&format!(
                "<item id=\"img{i}\" href=\"{}\" media-type=\"{}\"/>",
                img.name, img.mime
            ));
            zip.start_file(img.name, stored)?;
            zip.write_all(&img.bytes)?;
        }
        zip.start_file("book.opf", compressed)?;
        let uid = uuid::Uuid::new_v4();
        let date = escape(modified);
        write!(
            zip,
            r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">urn:uuid:{uid}</dc:identifier>
<dc:title>{title}</dc:title>{author}<dc:language>{lang}</dc:language>
<meta property="dcterms:modified">{date}</meta></metadata><manifest>
<item id="nav" properties="nav" href="nav.xhtml" media-type="application/xhtml+xml"/>
<item id="body" href="text.xhtml" media-type="application/xhtml+xml"/>{items}</manifest>
<spine><itemref idref="body"/></spine></package>"#
        )?;
        let head = format!(
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" lang="{lang}"><head><title>{title}</title>"#
        );
        zip.start_file("nav.xhtml", compressed)?;
        write!(
            zip,
            r#"{head}</head><body><nav epub:type="toc"><ol>{toc}</ol></nav></body></html>"#
        )?;
        zip.start_file("text.xhtml", compressed)?;
        write!(
            zip,
            r#"{head}<style>body{{overflow-wrap:anywhere}}img{{max-width:100%;height:auto}}table{{border-collapse:collapse;max-width:100%}}th,td{{padding:.35em;border:1px solid #999;vertical-align:top}}pre{{white-space:pre-wrap}}h1,h2,h3{{break-after:avoid}}</style></head>{body}</html>"#
        )?;
        Ok(zip.finish()?.into_inner())
    }
}

fn run() -> Result<()> {
    let mut input = io::stdin().lock();
    let mut header = String::new();
    input.by_ref().take(8192).read_line(&mut header)?;
    let (name, date): (String, String) = serde_json::from_str(&header)?;
    let mut bytes = Vec::new();
    input.take((MAX + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > MAX {
        return Err("input limit".into());
    }
    let doc = match std::env::args().nth(1).as_deref() {
        Some("html" | "htm") => html::parse(&bytes)?,
        Some("docx") => docx::parse(&bytes)?,
        Some("rtf") => rtf::parse(&bytes)?,
        _ => return Err("unknown format".into()),
    };
    let epub = doc.package(&name, &date)?;
    if epub.len() > MAX {
        return Err("output limit".into());
    }
    io::stdout().lock().write_all(&epub)?;
    Ok(())
}
fn main() {
    #[cfg(target_os = "linux")]
    {
        let limit = libc::rlimit {
            rlim_cur: 1536 << 20,
            rlim_max: 1536 << 20,
        };
        // SAFETY: limit is initialized and lives through the call. Both
        // controls apply only to this short-lived decoder process.
        unsafe {
            if libc::setrlimit(libc::RLIMIT_AS, &limit) != 0 {
                std::process::exit(1)
            }
            libc::alarm(45);
        }
    }
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(2)
    }
}
