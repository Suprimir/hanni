//! RTF 1.9 in 7-bit ASCII (Unicode via \u escapes) with PNG/JPEG pictures.
use super::{Block, Book, Options, Run};
use std::fmt::Write;

fn esc(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\n' => out.push_str("\\line "),
            '\t' => out.push_str("\\tab "),
            '\u{a0}' => out.push_str("\\~"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {}
            c if c.is_ascii() => out.push(c),
            c => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{}?", *u as i16);
                }
            }
        }
    }
}

fn runs(rs: &[Run], out: &mut String) {
    for r in rs {
        out.push('{');
        if r.mono {
            out.push_str("\\f1");
        }
        if r.bold {
            out.push_str("\\b");
        }
        if r.italic {
            out.push_str("\\i");
        }
        if r.mono || r.bold || r.italic {
            out.push(' ');
        }
        esc(&r.text, out);
        out.push('}');
    }
}

pub(super) fn write(book: &Book, o: &Options) -> Vec<u8> {
    let images = super::used_images(book, &["image/png", "image/jpeg"]);
    let (pw, ph) = o.paper.mm();
    let (pw_t, ph_t, margin) = (
        o.paper.twips(pw),
        o.paper.twips(ph),
        o.paper.twips(o.margin),
    );
    let area = (pw_t - 2 * margin, ph_t - 2 * margin);
    let fs = (o.font * 2.0).round() as u32;
    let mut out = String::from(
        "{\\rtf1\\ansi\\ansicpg1252\\uc1\\deff0\n{\\fonttbl{\\f0\\froman\\fcharset0 Times New Roman;}{\\f1\\fmodern\\fcharset0 Courier New;}}\n{\\info{\\title ",
    );
    esc(&book.meta.title, &mut out);
    out.push('}');
    if !book.meta.authors.is_empty() {
        out.push_str("{\\author ");
        esc(&book.meta.authors.join(", "), &mut out);
        out.push('}');
    }
    out.push_str("}\n");
    let _ = writeln!(
        out,
        "\\paperw{pw_t}\\paperh{ph_t}\\margl{margin}\\margr{margin}\\margt{margin}\\margb{margin}\\fs{fs}"
    );
    let _ = write!(
        out,
        "\\pard\\qc\\sb1200\\sa240\\b\\fs{}\\outlinelevel0 ",
        (fs as f64 * 1.8) as u32
    );
    esc(&book.meta.title, &mut out);
    out.push_str("\\par\n");
    if !book.meta.authors.is_empty() {
        let _ = write!(out, "\\pard\\qc\\sa480\\i\\fs{} ", (fs as f64 * 1.2) as u32);
        esc(&book.meta.authors.join(", "), &mut out);
        out.push_str("\\par\n");
    }
    for (n, chapter) in book.chapters.iter().enumerate() {
        let mut first = n > 0;
        for b in chapter {
            let brk = if std::mem::take(&mut first) {
                "\\pagebb"
            } else {
                ""
            };
            match b {
                Block::Heading(level, rs) => {
                    let mult =
                        [1.7, 1.45, 1.25, 1.1, 1.0, 1.0][usize::from(level.clamp(&1, &6) - 1)];
                    let _ = write!(
                        out,
                        "\\pard{brk}\\keepn\\sb240\\sa120\\outlinelevel{}\\b\\fs{} ",
                        level - 1,
                        (fs as f64 * mult) as u32
                    );
                    runs(rs, &mut out);
                    out.push_str("\\par\n");
                }
                Block::Para {
                    runs: rs,
                    indent,
                    quote,
                } => {
                    let _ = write!(
                        out,
                        "\\pard{brk}\\sa120\\li{}{}\\fs{fs} ",
                        u32::from(*indent) * 567,
                        if *quote { "\\i" } else { "" }
                    );
                    runs(rs, &mut out);
                    out.push_str("\\par\n");
                }
                Block::Pre(t) => {
                    for (i, l) in t.split('\n').enumerate() {
                        let brk = if i == 0 { brk } else { "" };
                        let _ = write!(
                            out,
                            "\\pard{brk}\\f1\\fs{} ",
                            ((o.font * 0.9).max(6.0) * 2.0) as u32
                        );
                        esc(l, &mut out);
                        out.push_str("\\par\n");
                    }
                }
                Block::Image { id, .. } => {
                    let Some(img) = images.get(id) else { continue };
                    // 96 dpi pixels are 15 twips; shrink to the text area.
                    let (gw, gh) = (f64::from(img.w) * 15.0, f64::from(img.h) * 15.0);
                    let s = (area.0 as f64 / gw).min(area.1 as f64 / gh).min(1.0);
                    let kind = if img.mime == "image/jpeg" {
                        "jpegblip"
                    } else {
                        "pngblip"
                    };
                    let _ = writeln!(
                        out,
                        "\\pard{brk}\\qc{{\\pict\\{kind}\\picw{}\\pich{}\\picwgoal{}\\pichgoal{}",
                        img.w,
                        img.h,
                        (gw * s).max(15.0) as i64,
                        (gh * s).max(15.0) as i64
                    );
                    for (i, byte) in img.data.iter().enumerate() {
                        let _ = write!(out, "{byte:02x}");
                        if i % 48 == 47 {
                            out.push('\n');
                        }
                    }
                    out.push_str("}\\par\n");
                }
                Block::Rule => {
                    let _ = writeln!(out, "\\pard{brk}\\brdrb\\brdrs\\brdrw10\\brsp20\\par");
                }
            }
        }
    }
    out.push_str("}\n");
    out.into_bytes()
}
