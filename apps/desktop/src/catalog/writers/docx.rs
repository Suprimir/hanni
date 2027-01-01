//! DOCX (WordprocessingML) with heading styles, inline runs and embedded
//! PNG/JPEG/GIF images. No macros, fields, external relationships or fonts.
use super::{Block, Book, Options, Result, language, line, xml};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn text_runs(text: &str, props: &str) -> String {
    let mut out = String::new();
    for (i, l) in text.split('\n').enumerate() {
        if i > 0 {
            out.push_str(&format!("<w:r>{props}<w:br/></w:r>"));
        }
        for (j, t) in l.split('\t').enumerate() {
            if j > 0 {
                out.push_str(&format!("<w:r>{props}<w:tab/></w:r>"));
            }
            if !t.is_empty() {
                out.push_str(&format!(
                    "<w:r>{props}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
                    xml(t)
                ));
            }
        }
    }
    out
}

fn runs(runs: &[super::Run]) -> String {
    let mut out = String::new();
    for r in runs {
        let mut p = String::new();
        if r.mono {
            p.push_str(
                "<w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\" w:cs=\"Courier New\"/>",
            );
        }
        if r.bold {
            p.push_str("<w:b/>");
        }
        if r.italic {
            p.push_str("<w:i/>");
        }
        let props = if p.is_empty() {
            String::new()
        } else {
            format!("<w:rPr>{p}</w:rPr>")
        };
        out.push_str(&text_runs(&r.text, &props));
    }
    out
}

pub(super) fn write(book: &Book, o: &Options) -> Result<Vec<u8>> {
    let images = super::used_images(book, &["image/png", "image/jpeg", "image/gif"]);
    let (pw, ph) = o.paper.mm();
    let (pw_t, ph_t) = (o.paper.twips(pw), o.paper.twips(ph));
    let margin = o.paper.twips(o.margin);
    // Text area in EMU (1 twip = 635 EMU).
    let area_w = (pw_t - 2 * margin) * 635;
    let area_h = (ph_t - 2 * margin) * 635;
    let lang = language(&book.meta.language).unwrap_or_else(|| "en".into());
    let size = (o.font * 2.0).round() as u32;

    let mut body = String::new();
    let mut byline = (!book.meta.authors.is_empty()).then(|| {
        format!(
            "<w:p><w:pPr><w:pStyle w:val=\"Subtitle\"/></w:pPr>{}</w:p>",
            text_runs(&book.meta.authors.join(", "), "")
        )
    });
    if !super::starts_with_title(book) {
        body.push_str(&format!(
            "<w:p><w:pPr><w:pStyle w:val=\"Title\"/></w:pPr>{}</w:p>",
            text_runs(&book.meta.title, "")
        ));

        if let Some(credit) = byline.take() {
            body.push_str(&credit);
        }
    }
    let mut rel_images = Vec::new();
    let mut drawing = 0u32;
    for (n, chapter) in book.chapters.iter().enumerate() {
        let mut first = true;
        let mut ppr = |style: &str, extra: &str| {
            let brk = if first && n > 0 {
                "<w:pageBreakBefore/>"
            } else {
                ""
            };
            first = false;
            let style = if style.is_empty() {
                String::new()
            } else {
                format!("<w:pStyle w:val=\"{style}\"/>")
            };
            format!("<w:pPr>{style}{brk}{extra}</w:pPr>")
        };
        for b in chapter {
            match b {
                Block::Heading(level, r) => body.push_str(&format!(
                    "<w:p>{}{}</w:p>",
                    ppr(&format!("Heading{}", level.min(&6)), ""),
                    runs(r)
                )),
                Block::Para { runs: r, indent, quote } => {
                    let ind = if *indent > 0 {
                        format!("<w:ind w:left=\"{}\"/>", u32::from(*indent) * 567)
                    } else {
                        String::new()
                    };
                    body.push_str(&format!(
                        "<w:p>{}{}</w:p>",
                        ppr(if *quote { "Quote" } else { "" }, &ind),
                        runs(r)
                    ));
                }
                Block::Pre(t) => {
                    for l in t.split('\n') {
                        body.push_str(&format!("<w:p>{}{}</w:p>", ppr("Code", ""), text_runs(l, "")));
                    }
                }
                Block::Image { id, alt } => {
                    let Some(img) = images.get(id) else { continue };
                    let rid = match rel_images.iter().position(|x| *x == *id) {
                        Some(i) => i,
                        None => {
                            rel_images.push(*id);
                            rel_images.len() - 1
                        }
                    };
                    // 96 dpi pixels to EMU, shrunk to the text area.
                    let (mut cx, mut cy) = (i64::from(img.w) * 9525, i64::from(img.h) * 9525);
                    let scale = (area_w as f64 / cx as f64).min(area_h as f64 / cy as f64).min(1.0);
                    cx = ((cx as f64) * scale).max(9525.0) as i64;
                    cy = ((cy as f64) * scale).max(9525.0) as i64;
                    drawing += 1;
                    let alt = xml(alt);
                    body.push_str(&format!(
                        "<w:p>{}<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{drawing}\" name=\"Image {drawing}\" descr=\"{alt}\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{drawing}\" name=\"image{rid}.{}\" descr=\"{alt}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rIdImg{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>",
                        ppr("", "<w:jc w:val=\"center\"/>"),
                        img.ext()
                    ));
                }
                Block::Rule => body.push_str(&format!(
                    "<w:p>{}</w:p>",
                    ppr("", "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"808080\"/></w:pBdr>")
                )),
            }
            if let Some(credit) = byline.take() {
                body.push_str(&credit);
            }
        }
    }

    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"{W}\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"><w:body>{body}<w:sectPr><w:pgSz w:w=\"{pw_t}\" w:h=\"{ph_t}\"/><w:pgMar w:top=\"{margin}\" w:right=\"{margin}\" w:bottom=\"{margin}\" w:left=\"{margin}\" w:header=\"{margin}\" w:footer=\"{margin}\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let heading = |n: u32, pt: f64| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"Heading{n}\"><w:name w:val=\"heading {n}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before=\"{}\" w:after=\"120\"/><w:outlineLvl w:val=\"{}\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"{}\"/></w:rPr></w:style>",
            if n == 1 { 360 } else { 240 },
            n - 1,
            (pt * 2.0).round() as u32
        )
    };
    let mut styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:styles xmlns:w=\"{W}\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Times New Roman\" w:hAnsi=\"Times New Roman\" w:cs=\"Times New Roman\" w:eastAsia=\"Times New Roman\"/><w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/><w:lang w:val=\"{}\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"120\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>",
        xml(&lang)
    );
    for (n, mult) in [(1, 1.7), (2, 1.45), (3, 1.25), (4, 1.1), (5, 1.0), (6, 1.0)] {
        styles.push_str(&heading(n, o.font * mult));
    }
    styles.push_str(&format!(
        "<w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:spacing w:before=\"1200\" w:after=\"240\"/><w:jc w:val=\"center\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"{}\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Subtitle\"><w:name w:val=\"Subtitle\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:spacing w:after=\"480\"/><w:jc w:val=\"center\"/></w:pPr><w:rPr><w:i/><w:sz w:val=\"{}\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Quote\"><w:name w:val=\"Quote\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/><w:pPr><w:ind w:left=\"567\"/></w:pPr><w:rPr><w:i/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Code\"><w:name w:val=\"Code\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr><w:rPr><w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\" w:cs=\"Courier New\"/><w:sz w:val=\"{}\"/></w:rPr></w:style></w:styles>",
        (o.font * 2.0 * 1.8).round() as u32,
        (o.font * 2.0 * 1.2).round() as u32,
        ((o.font * 0.9).max(6.0) * 2.0).round() as u32
    ));

    let mut rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rIdStyles\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>",
    );
    for (rid, id) in rel_images.iter().enumerate() {
        rels.push_str(&format!(
            "<Relationship Id=\"rIdImg{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/image{rid}.{}\"/>",
            images[id].ext()
        ));
    }
    rels.push_str("</Relationships>");

    let now = super::iso_now();
    let mut core = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:title>{}</dc:title>",
        xml(&line(&book.meta.title))
    );
    if !book.meta.authors.is_empty() {
        core.push_str(&format!(
            "<dc:creator>{}</dc:creator>",
            xml(&book.meta.authors.join(", "))
        ));
    }
    if !book.meta.description.is_empty() {
        core.push_str(&format!(
            "<dc:description>{}</dc:description>",
            xml(&book.meta.description)
        ));
    }
    core.push_str(&format!(
        "<dc:language>{}</dc:language><dcterms:created xsi:type=\"dcterms:W3CDTF\">{now}</dcterms:created></cp:coreProperties>",
        xml(&lang)
    ));

    let mut types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>",
    );
    types.push_str("</Types>");

    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    let deflate = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in [
        ("[Content_Types].xml", types.as_str()),
        (
            "_rels/.rels",
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>",
        ),
        ("docProps/core.xml", core.as_str()),
        ("word/document.xml", document.as_str()),
        ("word/styles.xml", styles.as_str()),
        ("word/_rels/document.xml.rels", rels.as_str()),
    ] {
        z.start_file(name, deflate)?;
        z.write_all(data.as_bytes())?;
    }
    for (rid, id) in rel_images.iter().enumerate() {
        z.start_file(
            format!("word/media/image{rid}.{}", images[id].ext()),
            stored,
        )?;
        z.write_all(&images[id].data)?;
    }
    Ok(z.finish()?.into_inner())
}
