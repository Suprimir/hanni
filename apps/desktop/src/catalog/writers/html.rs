//! One passive standalone HTML file: inline CSS, data: images, no scripts,
//! no links, no remote loads (enforced by a restrictive CSP as well).
use super::{Block, Book, Options, contents, inline, language, xml};
use base64::prelude::*;

const CSS: &str = "html{-webkit-text-size-adjust:100%}body{font-family:Georgia,'Times New Roman',serif;line-height:1.55;max-width:42em;margin:0 auto;padding:1.5em 1em;color:#1b1b1b;background:#fff}\
h1,h2,h3,h4,h5,h6{line-height:1.25;margin:1.4em 0 .6em}p{margin:.7em 0}.title{text-align:center;margin-top:2em}.author{text-align:center;font-style:italic}\
img{max-width:100%;height:auto}figure{margin:1em 0;text-align:center}blockquote,.q{border-left:3px solid #bbb;padding-left:1em;color:#333}\
pre{white-space:pre-wrap;overflow-wrap:anywhere;background:#f4f4f4;padding:.8em;border-radius:4px;font-size:.9em}code{font-family:ui-monospace,Consolas,monospace}\
hr{border:0;border-top:1px solid #aaa;margin:1.5em 0}nav ol{padding-left:1.4em}\
.i1{margin-left:1.5em}.i2{margin-left:3em}.i3{margin-left:4.5em}.i4{margin-left:6em}.i5{margin-left:7.5em}.i6{margin-left:9em}.i7{margin-left:10.5em}.i8{margin-left:12em}\
@media print{body{max-width:none}section+section{page-break-before:always}}";

pub(super) fn write(book: &Book, o: &Options) -> Vec<u8> {
    let images = super::used_images(
        book,
        &["image/png", "image/jpeg", "image/gif", "image/webp"],
    );
    let title = xml(&book.meta.title);
    let mut h = String::new();
    h.push_str("<!DOCTYPE html>\n<html");
    if let Some(l) = language(&book.meta.language) {
        h.push_str(&format!(" lang=\"{}\"", xml(&l)));
    }
    h.push_str(">\n<head>\n<meta charset=\"utf-8\">\n");
    h.push_str("<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\">\n");
    h.push_str("<meta name=\"referrer\" content=\"no-referrer\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    h.push_str(&format!("<title>{title}</title>\n"));
    if !book.meta.authors.is_empty() {
        h.push_str(&format!(
            "<meta name=\"author\" content=\"{}\">\n",
            xml(&book.meta.authors.join(", "))
        ));
    }
    if !book.meta.description.is_empty() {
        h.push_str(&format!(
            "<meta name=\"description\" content=\"{}\">\n",
            xml(&book.meta.description)
        ));
    }
    h.push_str(&format!(
        "<style>{CSS}body{{font-size:{}pt}}</style>\n</head>\n<body>\n<header>\n<h1 class=\"title\">{title}</h1>\n",
        o.font
    ));
    if !book.meta.authors.is_empty() {
        h.push_str(&format!(
            "<p class=\"author\">{}</p>\n",
            xml(&book.meta.authors.join(", "))
        ));
    }
    h.push_str("</header>\n");
    if book.chapters.len() > 1 {
        h.push_str("<nav>\n<ol>\n");
        for (i, t) in contents(book) {
            h.push_str(&format!(
                "<li><a href=\"#c{}\">{}</a></li>\n",
                i + 1,
                xml(&t)
            ));
        }
        h.push_str("</ol>\n</nav>\n");
    }
    h.push_str("<main>\n");
    for (i, chapter) in book.chapters.iter().enumerate() {
        h.push_str(&format!("<section id=\"c{}\">\n", i + 1));
        for b in chapter {
            match b {
                Block::Heading(level, runs) => {
                    let body = inline(runs, ("b", "i", "code"), "<br>", xml);
                    h.push_str(&format!("<h{level}>{body}</h{level}>\n"));
                }
                Block::Para {
                    runs,
                    indent,
                    quote,
                } => {
                    let body = inline(runs, ("b", "i", "code"), "<br>", xml);
                    let mut class = Vec::new();
                    if *quote {
                        class.push("q".to_owned());
                    }
                    if *indent > 0 {
                        class.push(format!("i{}", (*indent).min(8)));
                    }
                    if class.is_empty() {
                        h.push_str(&format!("<p>{body}</p>\n"));
                    } else {
                        h.push_str(&format!("<p class=\"{}\">{body}</p>\n", class.join(" ")));
                    }
                }
                Block::Pre(t) => h.push_str(&format!("<pre><code>{}</code></pre>\n", xml(t))),
                Block::Image { id, alt } => {
                    if let Some(img) = images.get(id) {
                        h.push_str(&format!(
                            "<figure><img src=\"data:{};base64,{}\" alt=\"{}\" width=\"{}\" height=\"{}\"></figure>\n",
                            img.mime,
                            BASE64_STANDARD.encode(&img.data),
                            xml(alt),
                            img.w,
                            img.h
                        ));
                    }
                }
                Block::Rule => h.push_str("<hr>\n"),
            }
        }
        h.push_str("</section>\n");
    }
    h.push_str("</main>\n</body>\n</html>\n");
    h.into_bytes()
}
