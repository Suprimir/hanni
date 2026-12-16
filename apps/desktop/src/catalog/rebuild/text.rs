//! Raw text to a paragraph model with headings.
use super::{
    Error, HEADING_LIMIT, OUTPUT_LIMIT, Result, TEXT_LIMIT,
    chapters::{self, Brk, Heading, Para},
    check,
    clean::{self, Removed},
    encoding,
    options::Options,
    outline,
};
use std::sync::atomic::AtomicBool;

pub(super) struct Model {
    pub paras: Vec<Para>,
    pub encoding: &'static str,
    pub removed: Removed,
    pub dehyphenated: usize,
    pub replaced: usize,
}

pub(super) fn build(data: &[u8], o: &Options, cancel: &AtomicBool) -> Result<Model> {
    if data.len() > TEXT_LIMIT {
        return Err(Error::Text);
    }
    check(cancel)?;
    let decoded = encoding::decode(data, o.encoding, o.language.as_deref())?;
    let text = clean::normalize(&clean::sanitize(&decoded.text), o.normalize);
    if text.trim().is_empty() {
        return Err(Error::Text);
    }
    let mut doc = clean::lines(&text, o);
    let removed = clean::strip_running(&mut doc, o.remove_headers, o.remove_numbers);
    check(cancel)?;
    let built = clean::paragraphs(&doc, o, o.detect_text());
    let mut replaced = 0;
    let mut budget = OUTPUT_LIMIT;
    let lang = o.language.as_deref().unwrap_or("");
    let mut texts = Vec::with_capacity(built.paras.len());
    for mut para in built.paras {
        check(cancel)?;
        para = clean::replace(para, &o.rules, budget, &mut replaced)?;
        let para = para.trim().to_owned();
        if para.is_empty() {
            continue;
        }
        budget = budget.checked_sub(para.len()).ok_or(Error::Text)?;
        texts.push(para);
    }
    let mut paras: Vec<Para> = Vec::with_capacity(texts.len());
    for text in texts {
        let styled = clean::quotes(&text, o.quotes, lang, ' ');
        paras.push(Para {
            text: styled,
            heading: None,
            brk: Brk::Auto,
        });
    }
    if o.detect_text() {
        let mut bare = Vec::new();
        for (i, p) in paras.iter_mut().enumerate() {
            match outline::classify(&p.text, o.caps_headings) {
                Some(level) => {
                    let label = heading_label(&p.text);
                    if p.text.starts_with('#') {
                        p.text = label.clone();
                    }
                    p.heading = Some(Heading { level, label });
                }
                None => bare.push(i),
            }
        }
        let candidates: Vec<(usize, &str)> =
            bare.iter().map(|i| (*i, paras[*i].text.as_str())).collect();
        for i in outline::bare_numerals(&candidates) {
            let label = outline::label(&paras[i].text);
            paras[i].heading = Some(Heading { level: 2, label });
        }
    }
    let paras = chapters::apply(paras, &o.chapters)?;
    if paras.iter().filter(|p| p.heading.is_some()).count() > HEADING_LIMIT {
        return Err(Error::TooManyHeadings);
    }
    Ok(Model {
        paras,
        encoding: decoded.label,
        removed,
        dehyphenated: built.dehyphenated,
        replaced,
    })
}

/// "## Title" shows as "Title" in contents.
fn heading_label(text: &str) -> String {
    outline::label(text.trim_start_matches('#').trim_start())
}
