//! Stylesheet generation, @font-face stripping and stylesheet linking.
use super::options::{Options, Style};

const TEXT: &str = "body,p,li,dd,dt,blockquote,div,span,td,th,a,em,strong,i,b,h1,h2,h3,h4,h5,h6";
const BLOCKS: &str = "body,p,li,dd,dt,blockquote,div";

pub(super) const STEM: &str = "hanni-restyle";

/// Builds the override stylesheet, or `None` when no CSS option is active.
/// `face` is `(family, url relative to the stylesheet)` for an embedded user font.
pub(super) fn build(o: &Options, face: Option<(&str, &str)>) -> Option<String> {
    let optimized = o.style == Style::Optimized;
    let pick = |explicit: &Option<String>, preset: Option<&str>| {
        explicit
            .clone()
            .or_else(|| preset.filter(|_| optimized).map(str::to_string))
    };
    let family = match (face, &o.font) {
        (Some((name, _)), Some(fallback)) => Some(format!("\"{name}\", {fallback}")),
        (Some((name, _)), None) => Some(format!("\"{name}\", serif")),
        (None, font) => font.clone(),
    };
    let line_height = pick(&o.line_height, Some("1.5"));
    let indent = pick(&o.indent, Some("1.2em"));
    let spacing = pick(&o.paragraph_spacing, Some("0"));
    let align = o.align.or(if optimized { Some("justify") } else { None });
    let hyphens = o.hyphens.or(if optimized { Some("auto") } else { None });
    let mut css = String::new();
    if let Some((name, url)) = face {
        css.push_str(&format!(
            "@font-face{{font-family:\"{name}\";src:url(\"{url}\");font-weight:normal;font-style:normal}}\n"
        ));
    }
    let mut rule = |selector: &str, decls: Vec<String>| {
        if !decls.is_empty() {
            let body: Vec<String> = decls
                .into_iter()
                .map(|d| format!("{d}!important"))
                .collect();
            css.push_str(&format!("{selector}{{{}}}\n", body.join(";")));
        }
    };
    if let Some(f) = &family {
        rule(TEXT, vec![format!("font-family:{f}")]);
    }
    if let Some(s) = &o.font_size {
        rule("body", vec![format!("font-size:{s}")]);
        rule("p,li,dd,dt,blockquote", vec!["font-size:1em".into()]);
    }
    if let Some(l) = &line_height {
        rule(BLOCKS, vec![format!("line-height:{l}")]);
    }
    if let Some(s) = &o.letter_spacing {
        rule(TEXT, vec![format!("letter-spacing:{s}")]);
    }
    if let Some(s) = &o.word_spacing {
        rule(TEXT, vec![format!("word-spacing:{s}")]);
    }
    if let Some(i) = &indent {
        rule("p", vec![format!("text-indent:{i}")]);
    }
    if let Some(s) = &spacing {
        rule(
            "p",
            vec!["margin-top:0".into(), format!("margin-bottom:{s}")],
        );
    }
    if let Some(a) = align {
        rule(
            "body,p,li,dd,dt,blockquote",
            vec![format!("text-align:{a}")],
        );
    }
    if let Some(h) = hyphens {
        let v = if h == "manual" { "manual" } else { h };
        rule(
            "body,p,li,dd,dt,blockquote",
            vec![
                format!("hyphens:{v}"),
                format!("-webkit-hyphens:{v}"),
                format!("-epub-hyphens:{v}"),
            ],
        );
    }
    let sides = ["top", "right", "bottom", "left"];
    let margins: Vec<String> = o
        .margins
        .iter()
        .zip(sides)
        .filter_map(|(m, s)| m.as_ref().map(|m| format!("margin-{s}:{m}")))
        .collect();
    if !margins.is_empty() {
        rule("body", margins);
    }
    if let Some(c) = &o.color {
        rule(TEXT, vec![format!("color:{c}")]);
    }
    if let Some(b) = &o.background {
        rule("html,body", vec![format!("background-color:{b}")]);
    }
    if optimized {
        css.push_str(
            "img,svg{max-width:100%!important;height:auto}\npre{white-space:pre-wrap!important}\n",
        );
    }
    (!css.is_empty()).then_some(css)
}

/// Removes every `@font-face` block (including inside `<style>` elements).
pub(super) fn strip_font_faces(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    if !lower.contains("@font-face") {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = lower[at..].find("@font-face") {
        let start = at + found;
        out.push_str(&text[at..start]);
        let Some(open) = text[start..].find('{') else {
            at = start + "@font-face".len();
            out.push_str("@font-face");
            continue;
        };
        let mut depth = 0usize;
        let mut end = bytes.len();
        for (i, b) in bytes.iter().enumerate().skip(start + open) {
            match b {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        at = end;
    }
    out.push_str(&text[at..]);
    Some(out)
}

/// Inserts a stylesheet link before `</head>`; `None` if present already or no head exists.
pub(super) fn link(text: &str, href: &str) -> Option<String> {
    if text.contains(STEM) {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    let at = lower.find("</head")?;
    let tag = format!("<link rel=\"stylesheet\" type=\"text/css\" href=\"{href}\"/>");
    let mut out = String::with_capacity(text.len() + tag.len());
    out.push_str(&text[..at]);
    out.push_str(&tag);
    out.push_str(&text[at..]);
    Some(out)
}
