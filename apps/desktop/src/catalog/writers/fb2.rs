//! FictionBook 2.1. One section per source chapter; lower headings become
//! subtitles; raster images become base64 binaries.
use super::{Block, Book, Error, Result, Run, language, xml};
use base64::prelude::*;
use uuid::Uuid;

fn person(name: &str) -> String {
    let mut words: Vec<&str> = name.split_whitespace().collect();
    match words.len() {
        0 => "<author><nickname>Unknown</nickname></author>".to_owned(),
        1 => format!("<author><nickname>{}</nickname></author>", xml(words[0])),
        _ => {
            let last = words.pop().unwrap_or_default();
            let first = words.remove(0);
            let middle = if words.is_empty() {
                String::new()
            } else {
                format!("<middle-name>{}</middle-name>", xml(&words.join(" ")))
            };
            format!(
                "<author><first-name>{}</first-name>{middle}<last-name>{}</last-name></author>",
                xml(first),
                xml(last)
            )
        }
    }
}

/// Split runs at newlines: FB2 has no line break element.
fn lines(runs: &[Run]) -> Vec<Vec<Run>> {
    let mut out = vec![Vec::new()];
    for run in runs {
        for (i, part) in run.text.split('\n').enumerate() {
            if i > 0 {
                out.push(Vec::new());
            }
            if !part.is_empty() {
                out.last_mut().unwrap().push(Run {
                    text: part.to_owned(),
                    ..run.clone()
                });
            }
        }
    }
    out.retain(|l| !l.is_empty());
    out
}

fn inline(runs: &[Run]) -> String {
    super::inline(runs, ("strong", "emphasis", "code"), "", xml)
}

pub(super) fn write(book: &Book) -> Result<Vec<u8>> {
    let images = super::used_images(book, &["image/png", "image/jpeg", "image/gif"]);
    let mut o = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\" xmlns:l=\"http://www.w3.org/1999/xlink\">\n<description>\n<title-info>\n<genre>prose</genre>\n",
    );
    if book.meta.authors.is_empty() {
        o.push_str(&person(""));
    }
    for a in &book.meta.authors {
        o.push_str(&person(a));
        o.push('\n');
    }
    o.push_str(&format!(
        "<book-title>{}</book-title>\n",
        xml(&book.meta.title)
    ));
    if !book.meta.description.is_empty() {
        o.push_str(&format!(
            "<annotation><p>{}</p></annotation>\n",
            xml(&book.meta.description)
        ));
    }
    if let Some(c) = book.cover.filter(|c| images.contains_key(c)) {
        o.push_str(&format!(
            "<coverpage><image l:href=\"#img{c}\"/></coverpage>\n"
        ));
    }
    o.push_str(&format!(
        "<lang>{}</lang>\n</title-info>\n<document-info>\n<author><nickname>Hanni</nickname></author>\n<program-used>Hanni</program-used>\n<date value=\"{}\">{}</date>\n<id>{}</id>\n<version>1.0</version>\n</document-info>\n",
        xml(&language(&book.meta.language).unwrap_or_else(|| "und".into())),
        &super::iso_now()[..10],
        &super::iso_now()[..10],
        Uuid::new_v4()
    ));
    if !book.meta.publisher.is_empty() {
        o.push_str(&format!(
            "<publish-info><publisher>{}</publisher></publish-info>\n",
            xml(&book.meta.publisher)
        ));
    }
    o.push_str("</description>\n<body>\n");
    let mut wrote = false;
    for chapter in &book.chapters {
        o.push_str("<section>\n");
        let first = chapter
            .iter()
            .position(|b| !matches!(b, Block::Image { .. }));
        let mut skip = None;
        if let Some(i) = first
            && let Block::Heading(_, runs) = &chapter[i]
        {
            let t = super::line(&super::plain(runs));
            if !t.is_empty() {
                o.push_str(&format!("<title><p>{}</p></title>\n", xml(&t)));
                skip = Some(i);
            }
        }
        for (index, b) in chapter.iter().enumerate() {
            if skip == Some(index) {
                continue;
            }
            match b {
                Block::Heading(_, runs) => {
                    for l in lines(runs) {
                        o.push_str(&format!("<subtitle>{}</subtitle>\n", inline(&l)));
                    }
                }
                Block::Para { runs, quote, .. } => {
                    let body: String = lines(runs)
                        .iter()
                        .map(|l| format!("<p>{}</p>\n", inline(l)))
                        .collect();
                    if *quote {
                        o.push_str(&format!("<cite>\n{body}</cite>\n"));
                    } else {
                        o.push_str(&body);
                    }
                    wrote |= !body.is_empty();
                }
                Block::Pre(t) => {
                    for l in t.split('\n') {
                        if l.trim().is_empty() {
                            o.push_str("<empty-line/>\n");
                        } else {
                            o.push_str(&format!("<p><code>{}</code></p>\n", xml(l)));
                        }
                    }
                    wrote = true;
                }
                Block::Image { id, alt } => {
                    if images.contains_key(id) {
                        o.push_str(&format!(
                            "<image l:href=\"#img{id}\" alt=\"{}\"/>\n",
                            xml(alt)
                        ));
                    }
                }
                Block::Rule => o.push_str("<empty-line/>\n"),
            }
        }
        if chapter
            .iter()
            .enumerate()
            .all(|(i, b)| skip == Some(i) || matches!(b, Block::Heading(..)))
        {
            o.push_str("<empty-line/>\n");
        }
        o.push_str("</section>\n");
    }
    o.push_str("</body>\n");
    if !wrote && images.is_empty() {
        return Err(Error::Reader);
    }
    for (i, img) in &images {
        o.push_str(&format!(
            "<binary id=\"img{i}\" content-type=\"{}\">{}</binary>\n",
            img.mime,
            BASE64_STANDARD.encode(&img.data)
        ));
    }
    o.push_str("</FictionBook>\n");
    Ok(o.into_bytes())
}
