use hanni_desktop::catalog::{Error, writers::convert};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{Cursor, Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

fn png() -> Vec<u8> {
    let img = image::RgbImage::from_fn(64, 32, |x, y| {
        image::Rgb([(x * 4) as u8, (y * 8) as u8, 90])
    });
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}
fn jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_fn(32, 24, |x, y| {
        image::Rgb([200, (x * 8) as u8, (y * 8) as u8])
    });
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}
fn webp() -> Vec<u8> {
    let img = image::RgbaImage::from_fn(16, 16, |x, y| {
        image::Rgba([(x * 16) as u8, (y * 16) as u8, 0, 255])
    });
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::WebP).unwrap();
    out.into_inner()
}

fn archive(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        let method = if *name == "mimetype" {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        zip.start_file(
            *name,
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

const CONTAINER: &str = r#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;

fn opf(title: &str, extra_items: &str, spine: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:uuid:1234</dc:identifier><dc:title>{title}</dc:title>
<dc:creator>Ana María Ríos</dc:creator><dc:language>es</dc:language><dc:publisher>Faro</dc:publisher><dc:date>2024-05-01</dc:date>
<dc:description>Un viaje.</dc:description><meta name="cover" content="cover"/></metadata>
<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
<item id="cover" href="cover.png" media-type="image/png" properties="cover-image"/>{extra_items}</manifest><spine>{spine}</spine></package>"#
    )
}

const CH1: &str = r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>x</title><style>p{display:none}</style><script>alert('head')</script></head>
<body><h1>El puerto</h1><p>Una <em>brújula</em> y un <strong>mapa</strong> — ñandú 日本語 😀.</p>
<h2>Dentro</h2><ul><li>Uno</li><li>Dos<ol><li>Anidado</li></ol></li></ul>
<blockquote><p>Cita famosa.</p></blockquote>
<pre>fn main() {
    println!("hola");
}</pre>
<p>Línea<br/>dos <a href="http://evil.example/track">enlace</a> <a href="javascript:alert(1)">js</a></p>
<p onclick="alert(2)" style="font-weight:bold">Negrita CSS</p>
<script>alert('body')</script>
<p><img src="pic.jpg" alt="Una &quot;foto&quot;"/></p>
<img src="http://evil.example/remote.png" alt="remote"/><img src="../../../etc/passwd" alt="passwd"/>
<hr/><table><tr><th>A</th><td>B</td></tr></table></body></html>"#;

const CH2: &str = r##"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:xlink="http://www.w3.org/1999/xlink"><body>
<h1>La isla</h1><p>El faro iluminó el mar. Luego llegó la noche! ¿Quién?</p>
<p>&lt;script&gt;alert(3)&lt;/script&gt; &amp; "comillas" 'simples'</p>
<svg xmlns="http://www.w3.org/2000/svg"><image xlink:href="pic.webp" width="16" height="16"/></svg></body></html>"##;

fn epub() -> Vec<u8> {
    with_opening(CH1)
}

fn with_opening(opening: &str) -> Vec<u8> {
    archive(&[
        ("mimetype", b"application/epub+zip".to_vec()),
        ("META-INF/container.xml", CONTAINER.as_bytes().to_vec()),
        (
            "OEBPS/content.opf",
            opf(
                "Mar &amp; cielo &lt;1&gt;",
                r#"<item id="c1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>"#,
                r#"<itemref idref="c1"/><itemref idref="c2"/>"#,
            )
            .into_bytes(),
        ),
        ("OEBPS/nav.xhtml", b"<html><body><nav><ol><li>x</li></ol></nav></body></html>".to_vec()),
        ("OEBPS/cover.png", png()),
        ("OEBPS/text/ch1.xhtml", opening.as_bytes().to_vec()),
        ("OEBPS/text/ch2.xhtml", CH2.as_bytes().to_vec()),
        ("OEBPS/text/pic.jpg", jpeg()),
        ("OEBPS/text/pic.webp", webp()),
    ])
}

fn run(to: &str, options: Value) -> Vec<u8> {
    convert(&epub(), to, &options, &AtomicBool::new(false)).unwrap_or_else(|e| panic!("{to}: {e}"))
}

fn parts(data: &[u8]) -> HashMap<String, Vec<u8>> {
    let mut zip = ZipArchive::new(Cursor::new(data)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).unwrap();
            let mut v = Vec::new();
            f.read_to_end(&mut v).unwrap();
            (f.name().unwrap().into_owned(), v)
        })
        .collect()
}
fn xml(map: &HashMap<String, Vec<u8>>, name: &str) -> String {
    let text = String::from_utf8(map[name].clone()).unwrap();
    roxmltree::Document::parse_with_options(
        &text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .unwrap_or_else(|e| panic!("{name}: {e}"));
    text
}

#[test]
fn text_keeps_headings_lists_quotes_code_and_alt() {
    let text = String::from_utf8(run("txt", Value::Null)).unwrap();
    assert!(text.starts_with("Mar & cielo <1>\nAna María Ríos\n"));
    assert!(text.contains("El puerto\n=========\n"));
    assert!(text.contains("Dentro\n------\n"));
    assert!(text.contains("Una brújula y un mapa — ñandú 日本語 😀."));
    assert!(text.contains("  • Uno\n\n  • Dos\n\n    1. Anidado") || text.contains("• Uno"));
    assert!(text.contains("> Cita famosa."));
    assert!(text.contains("    fn main() {\n        println!(\"hola\");\n    }"));
    assert!(text.contains("Línea\ndos enlace js"));
    assert!(text.contains("[Image: Una \"foto\"]"));
    assert!(text.contains("A | B"));
    assert!(text.contains("La isla\n=======\n"));
    assert!(text.contains("<script>alert(3)</script> & \"comillas\""));
    assert!(
        !text.contains("alert('") && !text.contains("display:none") && !text.contains("passwd")
    );
    assert!(!text.contains('\r') && text.ends_with("\n") && !text.ends_with("\n\n"));
    let a = text.find("El puerto").unwrap();
    assert!(a < text.find("La isla").unwrap());
}

#[test]
fn html_is_standalone_passive_and_escaped() {
    let out = String::from_utf8(run(
        "html",
        json!({"title": "A \"quoted\" <b>x</b>", "author": "O'Neil & Co", "font_size": 14}),
    ))
    .unwrap();
    for banned in [
        "<script",
        "onclick",
        "javascript:",
        "http://evil",
        "https://",
        "<link",
        "<iframe",
        "src=\"pic",
        "etc/passwd",
        "@import",
        "url(",
    ] {
        assert!(!out.contains(banned), "found {banned}");
    }
    assert!(out.contains("Content-Security-Policy"));
    assert!(out.contains("default-src 'none'"));
    assert!(out.contains("<title>A &quot;quoted&quot; &lt;b&gt;x&lt;/b&gt;</title>"));
    assert!(out.contains("O&#39;Neil &amp; Co"));
    assert!(out.contains("body{font-size:14pt}"));
    assert!(out.contains("&lt;script&gt;alert(3)&lt;/script&gt; &amp; &quot;comillas&quot;"));
    assert!(out.contains("<h1>El puerto</h1>") && out.contains("<h2>Dentro</h2>"));
    assert!(!out.contains("<em>") && out.contains("<i>brújula</i>") && out.contains("<b>mapa</b>"));
    assert!(
        out.contains("<pre><code>fn main() {\n    println!(&quot;hola&quot;);\n}</code></pre>")
    );
    assert!(out.contains("<br>dos enlace js"));
    assert!(out.contains("alt=\"Una &quot;foto&quot;\""));
    // JPEG and WebP (via SVG image) embedded as data URIs; remote images dropped.
    assert!(out.contains("data:image/jpeg;base64,") && out.contains("data:image/webp;base64,"));
    assert_eq!(out.matches("<img ").count(), 2);
    assert!(out.contains("lang=\"es\""));
    assert!(out.contains("<nav>") && out.contains("href=\"#c2\""));
    assert!(!out.contains("alert('"));
    // htm is an alias.
    assert!(run("htm", Value::Null).len() > 100);
}

#[test]
fn docx_is_a_valid_package_with_styles_images_and_page_setup() {
    let out = run(
        "docx",
        json!({"paper": "Letter", "margins": 10, "font_size": 11, "title": "Título", "author": "Eva"}),
    );
    let p = parts(&out);
    for name in [
        "[Content_Types].xml",
        "_rels/.rels",
        "docProps/core.xml",
        "word/document.xml",
        "word/styles.xml",
        "word/_rels/document.xml.rels",
    ] {
        xml(&p, name);
    }
    let doc = xml(&p, "word/document.xml");
    assert!(doc.contains("<w:pgSz w:w=\"12240\" w:h=\"15840\"/>"));
    assert!(doc.contains("w:top=\"567\""));
    assert!(doc.contains("w:val=\"Heading1\"") && doc.contains("w:val=\"Heading2\""));
    assert!(doc.contains("El puerto") && doc.contains("brújula") && doc.contains("日本語 😀"));
    assert!(
        doc.contains("<w:b/>")
            && doc.contains("<w:i/>")
            && doc.contains("w:val=\"Code\"")
            && doc.contains("w:val=\"Quote\"")
    );
    assert!(doc.contains("<w:pageBreakBefore/>"));
    assert!(doc.contains("&lt;script&gt;alert(3)") && !doc.contains("<script"));
    assert!(doc.contains("<w:br/>"));
    // Two images (JPEG and WebP transcoded to PNG), referenced by relationships.
    let rels = xml(&p, "word/_rels/document.xml.rels");
    assert_eq!(rels.matches("relationships/image").count(), 2);
    assert!(!rels.contains("TargetMode") && !rels.contains("http://evil"));
    let media: Vec<_> = p.keys().filter(|k| k.starts_with("word/media/")).collect();
    assert_eq!(media.len(), 2);
    for k in media {
        assert!(image::load_from_memory(&p[k]).is_ok(), "{k}");
        assert!(rels.contains(&k["word/".len()..]));
    }
    assert!(doc.matches("<w:drawing>").count() == 2 && doc.contains("r:embed=\"rIdImg0\""));
    let core = xml(&p, "docProps/core.xml");
    assert!(
        core.contains("<dc:title>Título</dc:title>")
            && core.contains("<dc:creator>Eva</dc:creator>")
    );
    assert!(xml(&p, "word/styles.xml").contains("<w:sz w:val=\"22\"/>"));
    let a5 = parts(&run("docx", json!({"paper": "a5"})));
    assert!(xml(&a5, "word/document.xml").contains("w:w=\"8391\" w:h=\"11906\""));
}

#[test]
fn rtf_is_ascii_balanced_and_has_pictures() {
    let out = run(
        "rtf",
        json!({"paper": "a4", "title": "Título {x}", "author": "Ana"}),
    );
    assert!(out.is_ascii(), "RTF must be 7-bit");
    let s = String::from_utf8(out).unwrap();
    assert!(s.starts_with("{\\rtf1\\ansi"));
    let (mut depth, mut max, mut bs) = (0i32, 0, false);
    for c in s.chars() {
        if bs {
            bs = false;
            continue;
        }
        match c {
            '\\' => bs = true,
            '{' => {
                depth += 1;
                max = max.max(depth)
            }
            '}' => depth -= 1,
            _ => {}
        }
        assert!(depth >= 0);
    }
    assert_eq!(depth, 0);
    assert!(max > 1);
    assert!(s.contains("\\paperw11906\\paperh16838"));
    assert!(s.contains("{\\title T\\u237?tulo \\{x\\}}") && s.contains("{\\author Ana}"));
    assert!(
        s.contains("br\\u250?jula") && s.contains("\\u26085?") && s.contains("\\u-10179?\\u-8704?")
    );
    assert!(s.contains("\\outlinelevel0") && s.contains("\\outlinelevel1"));
    assert_eq!(
        s.matches("{\\pict").count(),
        2,
        "jpeg and transcoded webp; the cover is not repeated"
    );
    assert!(s.contains("\\jpegblip") && s.contains("\\pngblip"));
    assert!(s.contains("println!(\"hola\");") && s.contains("\\{"));
    assert!(s.contains("\\pagebb"));
}

#[test]
fn fb2_is_wellformed_with_metadata_sections_and_binaries() {
    let out = run("fb2", Value::Null);
    let s = String::from_utf8(out).unwrap();
    let doc = roxmltree::Document::parse(&s).unwrap();
    let ns = "http://www.gribuser.ru/xml/fictionbook/2.0";
    let all = |n: &str| {
        doc.descendants()
            .filter(|e| e.has_tag_name((ns, n)))
            .collect::<Vec<_>>()
    };
    assert_eq!(doc.root_element().tag_name().name(), "FictionBook");
    assert_eq!(all("book-title")[0].text().unwrap(), "Mar & cielo <1>");
    let a = &all("author")[0];
    let t = |n: &str| {
        a.children()
            .find(|c| c.has_tag_name((ns, n)))
            .and_then(|c| c.text())
            .unwrap()
            .to_owned()
    };
    assert_eq!(
        (t("first-name"), t("last-name")),
        ("Ana".into(), "Ríos".into())
    );
    assert_eq!(
        a.children()
            .find(|c| c.has_tag_name((ns, "middle-name")))
            .unwrap()
            .text(),
        Some("María")
    );
    assert_eq!(all("lang")[0].text(), Some("es"));
    assert_eq!(
        all("body")[0]
            .children()
            .filter(|c| c.has_tag_name((ns, "section")))
            .count(),
        2
    );
    let sections: Vec<_> = all("body")[0]
        .children()
        .filter(|c| c.has_tag_name((ns, "section")))
        .collect();
    let titles: Vec<_> = sections
        .iter()
        .map(|s| {
            s.children()
                .find(|c| c.has_tag_name((ns, "title")))
                .unwrap()
                .descendants()
                .find(|p| p.has_tag_name((ns, "p")))
                .unwrap()
                .text()
                .unwrap()
        })
        .collect();
    assert_eq!(titles, ["El puerto", "La isla"]);
    assert_eq!(all("subtitle")[0].text(), Some("Dentro"));
    assert!(s.contains("<strong>mapa</strong>") && s.contains("<emphasis>brújula</emphasis>"));
    assert!(!all("cite").is_empty() && !all("p").iter().all(|p| p.text() != Some("Cita famosa.")));
    // Binaries: cover + JPEG + transcoded WebP, all decodable.
    use base64::prelude::*;
    let bins = all("binary");
    assert_eq!(bins.len(), 3);
    for b in &bins {
        let data = BASE64_STANDARD.decode(b.text().unwrap()).unwrap();
        assert!(image::load_from_memory(&data).is_ok());
        assert!(matches!(
            b.attribute("content-type"),
            Some("image/png" | "image/jpeg")
        ));
    }
    let cover = &all("coverpage")[0];
    let href = cover
        .first_element_child()
        .unwrap()
        .attribute(("http://www.w3.org/1999/xlink", "href"))
        .unwrap();
    assert!(bins.iter().any(|b| b.attribute("id") == Some(&href[1..])));
    assert!(!s.contains("<script"));
}

#[test]
fn kepub_is_an_epub_with_kobo_spans() {
    let out = run("kepub", Value::Null);
    let mut zip = ZipArchive::new(Cursor::new(&out)).unwrap();
    {
        let first = zip.by_index(0).unwrap();
        assert_eq!(first.name().unwrap(), "mimetype");
        assert_eq!(first.compression(), zip::CompressionMethod::Stored);
    }
    let p = parts(&out);
    let opf = xml(&p, "OEBPS/content.opf");
    assert!(
        opf.contains("<dc:title>Mar &amp; cielo &lt;1&gt;</dc:title>")
            && opf.contains("cover-image")
            && opf.contains("<dc:creator>Ana María Ríos</dc:creator>")
    );
    xml(&p, "OEBPS/nav.xhtml");
    xml(&p, "OEBPS/toc.ncx");
    let ch = xml(&p, "OEBPS/text/ch0001.xhtml");
    assert!(ch.contains("id=\"book-columns\"") && ch.contains("id=\"book-inner\""));
    let doc = roxmltree::Document::parse_with_options(
        &ch,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .unwrap();
    let ids: Vec<_> = doc
        .descendants()
        .filter(|n| n.attribute("class") == Some("koboSpan"))
        .map(|n| n.attribute("id").unwrap())
        .collect();
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert!(ids.len() > 8 && ids.len() == unique.len());
    assert!(ids.iter().all(|i| i.starts_with("kobo.")));
    let second = xml(&p, "OEBPS/text/ch0002.xhtml");
    assert!(
        second.contains(">El faro iluminó el mar. </span>")
            && second.contains(">Luego llegó la noche! </span>")
    );
    assert!(!ch.contains("<script") && !ch.contains("evil"));
    // The result is a valid EPUB for the same reader stack.
    let book = boko::Book::from_bytes(&out, boko::Format::Epub).unwrap();
    assert_eq!(book.spine().len(), 2);
    assert_eq!(book.metadata().title, "Mar & cielo <1>");
    // Round trip: a KEPUB converts again.
    let again = convert(&out, "txt", &Value::Null, &AtomicBool::new(false)).unwrap();
    assert!(
        String::from_utf8(again)
            .unwrap()
            .contains("El faro iluminó el mar.")
    );
}

#[test]
fn conversions_keep_one_opening_title_and_the_first_chapter_together() {
    for tag in ["p", "h1"] {
        let source =
            with_opening(&CH1.replace("<h1>El puerto</h1>", &format!("<{tag}>El puerto</{tag}>")));
        let write = |target| {
            convert(
                &source,
                target,
                &json!({"title":"El puerto"}),
                &AtomicBool::new(false),
            )
            .unwrap()
        };
        let doc = xml(&parts(&write("docx")), "word/document.xml");
        let mobi = write("mobi");
        let raw = String::from_utf8_lossy(&mobi);
        let body = raw
            .split_once("<body>")
            .unwrap()
            .1
            .split_once("</body>")
            .unwrap()
            .0;
        for text in [&doc[..], body] {
            assert_eq!(text.matches("El puerto").count(), 1, "{tag}");
            let author = text.find("Ana María Ríos").unwrap();
            assert!(
                text.find("El puerto").unwrap() < author && author < text.find("brújula").unwrap()
            );
        }
        let (first, second) = body.split_once("<mbp:pagebreak/>").unwrap();
        assert!(first.contains("brújula") && second.contains("La isla"));
        assert!(!second.contains("<mbp:pagebreak/>"));
    }
}

#[test]
fn mobi_is_a_readable_palmdb_with_exth_and_images() {
    let out = run("mobi", Value::Null);
    assert_eq!(&out[60..68], b"BOOKMOBI");
    let records = u16::from_be_bytes([out[76], out[77]]) as usize;
    let offset =
        |i: usize| u32::from_be_bytes(out[78 + i * 8..82 + i * 8].try_into().unwrap()) as usize;
    assert!(
        (0..records).all(|i| offset(i) < out.len())
            && (1..records).all(|i| offset(i) > offset(i - 1))
    );
    let r0 = &out[offset(0)..offset(1)];
    assert_eq!(&r0[16..20], b"MOBI");
    assert_eq!(
        u32::from_be_bytes(r0[0x1c..0x20].try_into().unwrap()),
        65001
    );
    assert_eq!(u32::from_be_bytes(r0[0x24..0x28].try_into().unwrap()), 6);
    assert!(r0.windows(4).any(|w| w == b"EXTH"));
    assert!(
        out.windows("Ana María Ríos".len())
            .any(|w| w == "Ana María Ríos".as_bytes())
    );
    // Records beyond the text hold three raster images.
    let images = (1..records)
        .filter(|&i| {
            out[offset(i)..].starts_with(b"\x89PNG") || out[offset(i)..].starts_with(&[0xff, 0xd8])
        })
        .count();
    assert_eq!(images, 3);
    let book = boko::Book::from_bytes(&out, boko::Format::Mobi).unwrap();
    assert_eq!(book.metadata().title, "Mar & cielo <1>");
    assert_eq!(book.metadata().authors, ["Ana María Ríos"]);
    let mut html = String::new();
    for entry in book.spine() {
        html.push_str(&String::from_utf8_lossy(&book.load_raw(entry.id).unwrap()));
    }
    for needle in [
        "El puerto",
        "brújula",
        "Cita famosa.",
        "El faro iluminó el mar.",
        "日本語",
    ] {
        assert!(html.contains(needle), "{needle}");
    }
    assert!(!html.contains("<script"));
}

fn pdf(data: &[u8], options: Value) -> minji::Pdf {
    let pdf = convert(data, "pdf", &options, &AtomicBool::new(false)).unwrap();
    minji::Pdf::new(pdf).unwrap()
}

fn pdf_text(pdf: &minji::Pdf) -> String {
    let pages = (0..pdf.page_count()).map(|i| pdf.text(i).unwrap());
    pages.map(|t| t.text().to_owned() + "\n").collect()
}

/// Level, title and page.
fn pdf_contents(pdf: &minji::Pdf) -> Vec<(usize, String, usize)> {
    let entries = pdf.contents().unwrap().into_iter();
    entries
        .map(|h| (h.level, h.title, h.place.unwrap().page))
        .collect()
}

/// A book with these files in `OEBPS`, and one chapter for each `c*.xhtml`.
fn small(files: &[(&str, &[u8])], spine: &str) -> Vec<u8> {
    let mut entries = vec![
        ("mimetype", b"application/epub+zip".to_vec()),
        ("META-INF/container.xml", CONTAINER.into()),
    ];
    let (mut items, mut refs) = (String::new(), String::new());
    for (i, (name, _)) in files.iter().enumerate() {
        let (properties, media) = match name.rsplit_once('.').unwrap() {
            (n, _) if n.ends_with(".nav") => ("nav", "application/xhtml+xml"),
            (_, "xhtml") => ("", "application/xhtml+xml"),
            (_, "ncx") => ("", "application/x-dtbncx+xml"),
            _ => ("", "image/png"),
        };
        items += &format!(
            r#"<item id="i{i}" href="{name}" media-type="{media}" properties="{properties}"/>"#
        );
        if name.starts_with('c') {
            refs += &format!(r#"<itemref idref="i{i}"/>"#);
        }
    }
    let opf = opf("Libro", &items, &refs)
        .replace(r#"<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#, "")
        .replace("<spine>", &format!("<spine {spine}>"));
    let names: Vec<_> = files.iter().map(|(n, _)| format!("OEBPS/{n}")).collect();
    entries.push(("OEBPS/content.opf", opf.into()));
    for (name, (_, data)) in names.iter().zip(files) {
        entries.push((name, data.to_vec()));
    }
    archive(&entries)
}

#[test]
fn pdf_is_laid_out_by_the_isolated_helper() {
    let pdf = pdf(
        &epub(),
        json!({"paper": "a5", "margins": 15, "font_size": 11, "title": "Título", "author": "Eva"}),
    );
    assert_eq!(pdf.info().title.as_deref(), Some("Título"));
    assert_eq!(pdf.info().author.as_deref(), Some("Eva"));
    let (w, h) = pdf.page_size(0).unwrap();
    assert!((w - 419.5).abs() < 0.1 && (h - 595.3).abs() < 0.1);
    let text = pdf_text(&pdf);
    for needle in [
        "El puerto",
        "Una brújula y un mapa — ñandú",
        "Cita famosa.",
        "La isla",
        "Título",
        "Eva",
    ] {
        assert!(text.contains(needle), "{needle} missing from {text}");
    }
    assert!(!text.contains("evil") && !text.contains("passwd"));
    // The title has its own page, and so does each chapter. Without a table of contents, the
    // outline has the headings.
    let contents = pdf_contents(&pdf);
    let titles: Vec<_> = contents.iter().map(|(l, t, _)| (*l, t.as_str())).collect();
    assert_eq!(titles, [(0, "El puerto"), (1, "Dentro"), (0, "La isla")]);
    assert_eq!(contents[0].2, 1);
    assert!(contents[2].2 > 1);
}

#[test]
fn pdf_respects_the_margins_and_keeps_headings_with_their_text() {
    let mut body = format!(
        "<pre>{}</pre><p>{}</p><p><img src=\"wide.png\"/></p>",
        "código muy largo ".repeat(20),
        "sinespacios".repeat(40)
    );
    for i in 0..60 {
        let text = "Unas palabras que ocupan espacio. ".repeat(1 + i % 9);
        body += &format!("<h2>Apartado {i}</h2><p>{text}</p>");
    }
    let image = image::RgbImage::from_pixel(3000, 300, image::Rgb([200, 0, 0]));
    let mut wide = Cursor::new(Vec::new());
    image.write_to(&mut wide, image::ImageFormat::Png).unwrap();
    let book = small(
        &[
            (
                "c1.xhtml",
                format!("<html><body>{body}</body></html>").as_bytes(),
            ),
            ("wide.png", wide.get_ref()),
        ],
        "",
    );
    let pdf = pdf(&book, json!({"margins": 25}));
    let margin = 25.0 / 25.4 * 72.0;
    let mut red = false;
    for i in 1..pdf.page_count() {
        let page = pdf.page(i, 1.0).unwrap();
        let width = page.width() as usize;
        for (at, pixel) in page.rgba().as_chunks::<4>().0.iter().enumerate() {
            let x = (at % width) as f32;
            let inside = x > margin - 2.0 && x < width as f32 - margin + 2.0;
            assert!(
                inside || *pixel == [255; 4],
                "page {i} has something at {x}"
            );
            red |= pixel[0] > 150 && pixel[1] < 50;
        }
        let text = pdf.text(i).unwrap();
        let first = text.words().first().unwrap().bounds;
        // Pages that start with the image have their first words below.
        assert!(first.top > margin - 2.0);
        // The last line is the number of the page.
        let lines: Vec<_> = text.text().lines().collect();
        assert_eq!(lines.last().unwrap().trim(), (i + 1).to_string());
        assert!(!lines[lines.len() - 2].starts_with("Apartado"), "page {i}");
    }
    assert!(red, "the image is missing");
}

#[test]
fn pdf_aligns_text_from_right_to_left() {
    let book = "<html><body><p>שלום לכולם</p><p>مرحبا بالعالم</p><p>Hola</p></body></html>";
    let pdf = pdf(&small(&[("c1.xhtml", book.as_bytes())], ""), Value::Null);
    let text = pdf.text(1).unwrap();
    let right = pdf.page_size(1).unwrap().0 - 20.0 / 25.4 * 72.0;
    for word in ["שלום", "مرحبا"] {
        let found = text
            .words()
            .iter()
            .find(|w| &text.text()[w.range.clone()] == word);
        let bounds = found
            .unwrap_or_else(|| panic!("{word} in {}", text.text()))
            .bounds;
        assert!((bounds.right - right).abs() < 3.0, "{bounds:?}");
    }
}

#[test]
fn pdf_uses_the_table_of_contents_of_the_book() {
    let long = "<p>Texto.</p>".repeat(60);
    let first = format!(
        "<html><body><h1 id=\"a\">Otro título</h1>{long}<p>Antes</p><p id=\"b\">Parte</p></body></html>"
    );
    let second = "<html><body><img src=\"title.png\"/><p>Fin</p></body></html>";
    let nav = r##"<html xmlns:epub="http://www.idpf.org/2007/ops"><body>
<nav epub:type="landmarks"><ol><li><a href="c1.xhtml">No</a></li></ol></nav>
<nav epub:type="toc"><h1>Índice</h1><ol><li><span>Primera <b>parte</b></span><ol>
<li><a href="c1.xhtml#a">Uno</a></li><li><a href="./c1.xhtml#b">Dos</a></li><li><a href="gone.xhtml">Perdido</a></li></ol></li>
<li><a href="c2.xhtml#missing">Tres</a></li></ol></nav></body></html>"##;
    let ncx = r##"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/"><navMap>
<navPoint id="p"><navLabel><text>Primera parte</text></navLabel>
<navPoint id="u"><navLabel><text>Uno</text></navLabel><content src="c1.xhtml#a"/></navPoint>
<navPoint id="d"><navLabel><text>Dos</text></navLabel><content src="c1.xhtml#b"/></navPoint></navPoint>
<navPoint id="t"><navLabel><text>Tres</text></navLabel><content src="c2.xhtml"/></navPoint></navMap></ncx>"##;
    let image = png();
    for (name, file) in [("the.nav.xhtml", nav), ("toc.ncx", ncx)] {
        let files: &[(&str, &[u8])] = &[
            ("c1.xhtml", first.as_bytes()),
            ("c2.xhtml", second.as_bytes()),
            ("title.png", &image),
            (name, file.as_bytes()),
        ];
        let pdf = pdf(&small(files, r#"toc="i3""#), Value::Null);
        let last = pdf.page_count() - 1;
        let expected = [
            (0, "Primera parte", 1),
            (1, "Uno", 1),
            (1, "Dos", last - 1),
            (0, "Tres", last),
        ];
        assert!(last > 2);
        assert_eq!(
            pdf_contents(&pdf),
            expected.map(|(l, t, p)| (l, t.to_owned(), p)),
            "{name}"
        );
    }
}

#[test]
fn pdf_keeps_bookmarks_and_internal_links_after_an_empty_pre() {
    let first = format!(
        r##"<html><body><h1 id="title">Title</h1><pre/>{}
        <h2 id="toc">Contents</h2>
        <table data-summary="Contents"><tr><td>Tea party</td><td><a href="c2.xhtml#Page_82">82</a></td></tr></table>
        <p><a href="#title">Back</a> <a href="c2.xhtml#end">End</a> <a href="#missing">Missing</a>
        <a href="https://example.org">External</a></p>
        <p><a href="c2.xhtml#leaf">Leaf</a> <a href="c2.xhtml#folio">Folio</a></p></body></html>"##,
        "<p>Paragraph.</p>".repeat(60)
    );
    let files: &[(&str, &[u8])] = &[
        ("c1.xhtml", first.as_bytes()),
        (
            "c2.xhtml",
            br#"<html xmlns:epub="http://www.idpf.org/2007/ops"><body>
            <p>End</p><a id="end"/><a id="Page_82"/>
            <span id="leaf" epub:type="pagebreak"/><span id="folio" role="doc-pagebreak"/>
            </body></html>"#,
        ),
        ("c3.xhtml", b"<html><body><p>Chapter VII</p></body></html>"),
        (
            "book.nav.xhtml",
            br#"<html><body><nav><ol>
        <li><a href="c1.xhtml#title">Title</a></li>
        <li><a href="c1.xhtml#toc">Contents</a></li></ol></nav></body></html>"#,
        ),
    ];
    let pdf = pdf(&small(files, ""), Value::Null);
    let contents = pdf_contents(&pdf);
    let index = contents[1].2;
    assert!(index > contents[0].2);
    let text = pdf.text(index).unwrap();
    assert!(text.text().contains("Contents"));
    let links = pdf.links(index).unwrap();
    assert_eq!(links.len(), 5);
    for (label, page) in [
        ("Tea", pdf.page_count() - 1),
        ("82", pdf.page_count() - 1),
        ("Leaf", pdf.page_count() - 1),
        ("Folio", pdf.page_count() - 1),
        ("End", pdf.page_count() - 2),
        ("Back", contents[0].2),
    ] {
        let word = text
            .words()
            .iter()
            .find(|w| &text.text()[w.range.clone()] == label)
            .unwrap();
        let bounds = word.bounds;
        let x = (bounds.left + bounds.right) / 2.0;
        let y = (bounds.top + bounds.bottom) / 2.0;
        assert!(
            links.iter().any(|link| {
                matches!(link.target, minji::Target::Place(p) if p.page == page)
                    && link
                        .areas
                        .iter()
                        .any(|r| r.left <= x && x <= r.right && r.top <= y && y <= r.bottom)
            }),
            "{label}"
        );
    }
}

#[test]
fn pdf_links_follow_the_blocks_emitted_for_images_and_headings() {
    let source = br##"<html><body>
        <p><a href="#before">Before</a></p><p><a href="#figure">Figure</a></p>
        <p><a href="#heading">Heading</a></p><p><a href="#after">After</a></p>
        <p id="before">Caption<img id="figure" src="figure.png"/></p>
        <br/><h2 id="heading">Section</h2><p id="after">Text</p>
        </body></html>"##;
    let files: &[(&str, &[u8])] = &[("c1.xhtml", source), ("figure.png", &png())];
    let pdf = pdf(&small(files, ""), Value::Null);
    let mut links = pdf.links(1).unwrap();
    links.sort_by(|a, b| a.areas[0].top.total_cmp(&b.areas[0].top));
    let tops: Vec<_> = links
        .iter()
        .map(|link| match link.target {
            minji::Target::Place(p) => p.y,
            _ => panic!("expected a local destination"),
        })
        .collect();
    assert_eq!(tops.len(), 4);
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{tops:?}");
}

#[test]
fn pdf_leaves_out_damaged_images() {
    let good = png();
    let bad = &good[..good.len() / 2];
    let html = b"<html><body><p>Antes</p><img src=\"bad.png\"/><p>Entre</p><img src=\"good.png\"/></body></html>";
    let files: &[(&str, &[u8])] = &[("c1.xhtml", html), ("bad.png", bad), ("good.png", &good)];
    let pdf = pdf(&small(files, ""), Value::Null);
    let text = pdf_text(&pdf);
    assert!(text.contains("Antes") && text.contains("Entre"));
    let page = pdf.page(1, 1.0).unwrap();
    assert!(
        page.rgba().as_chunks::<4>().0.iter().any(|p| p[2] == 90),
        "no image"
    );
}

#[test]
fn cancel_limits_and_invalid_input_fail_cleanly() {
    let flag = AtomicBool::new(false);
    flag.store(true, Ordering::Relaxed);
    assert!(matches!(
        convert(&epub(), "txt", &Value::Null, &flag),
        Err(Error::Cancelled)
    ));
    let ok = AtomicBool::new(false);
    assert!(matches!(
        convert(&epub(), "exe", &Value::Null, &ok),
        Err(Error::Invalid)
    ));
    for bad in [
        json!({"paper": "B7"}),
        json!({"margins": 500}),
        json!({"margins": -1}),
        json!({"font_size": 0}),
        json!({"font_size": "big"}),
        json!({"title": 5}),
        json!([1]),
    ] {
        assert!(
            matches!(convert(&epub(), "txt", &bad, &ok), Err(Error::Invalid)),
            "{bad}"
        );
    }
    assert!(matches!(
        convert(b"not a zip", "txt", &Value::Null, &ok),
        Err(Error::Reader)
    ));
    assert!(matches!(
        convert(
            &archive(&[("a.txt", b"x".to_vec())]),
            "txt",
            &Value::Null,
            &ok
        ),
        Err(Error::Reader)
    ));
    // Declares a spine item that does not exist.
    let empty = archive(&[
        ("META-INF/container.xml", CONTAINER.as_bytes().to_vec()),
        (
            "OEBPS/content.opf",
            opf("T", "", r#"<itemref idref="missing"/>"#).into_bytes(),
        ),
    ]);
    assert!(matches!(
        convert(&empty, "txt", &Value::Null, &ok),
        Err(Error::Reader)
    ));
    // One enormous chapter exceeds the entry limit without being expanded.
    let huge = archive(&[
        ("META-INF/container.xml", CONTAINER.as_bytes().to_vec()),
        (
            "OEBPS/content.opf",
            opf(
                "T",
                r#"<item id="c" href="c.xhtml" media-type="application/xhtml+xml"/>"#,
                r#"<itemref idref="c"/>"#,
            )
            .into_bytes(),
        ),
        (
            "OEBPS/c.xhtml",
            format!("<html><body><p>{}</p></body></html>", "a".repeat(17 << 20)).into_bytes(),
        ),
    ]);
    assert!(matches!(
        convert(&huge, "txt", &Value::Null, &ok),
        Err(Error::KindleLimit)
    ));
    // Pathologically nested markup and hostile hrefs do not overflow or escape.
    let nested = format!(
        "<html><body>{}text<img src=\"%2e%2e/%2e%2e/secret.png\"/>{}</body></html>",
        "<div><span>".repeat(5000),
        "</span></div>".repeat(5000)
    );
    let deep = archive(&[
        ("META-INF/container.xml", CONTAINER.as_bytes().to_vec()),
        (
            "OEBPS/content.opf",
            opf(
                "T",
                r#"<item id="c" href="c.xhtml" media-type="application/xhtml+xml"/>"#,
                r#"<itemref idref="c"/>"#,
            )
            .into_bytes(),
        ),
        ("OEBPS/c.xhtml", nested.into_bytes()),
        ("secret.png", png()),
    ]);
    for to in ["txt", "html", "fb2", "kepub", "mobi", "docx", "rtf"] {
        let out = convert(&deep, to, &Value::Null, &ok);
        if let Ok(out) = out {
            assert!(out.len() < 20000, "{to}: secret image leaked");
        }
    }
}

#[test]
fn every_format_is_deterministic_enough_and_bounded() {
    for to in ["txt", "html", "docx", "rtf", "fb2", "kepub", "mobi"] {
        let a = run(to, Value::Null);
        assert!(!a.is_empty() && a.len() < 200_000, "{to}");
    }
    // Same options, same bytes for formats without timestamps.
    for to in ["txt", "html", "rtf"] {
        assert_eq!(run(to, Value::Null), run(to, Value::Null), "{to}");
    }
}
