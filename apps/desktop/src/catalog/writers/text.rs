//! Plain UTF-8 text with LF line endings.
use super::{Block, Book, plain};

fn prefixed(text: &str, prefix: &str) -> String {
    text.split('\n')
        .map(|l| format!("{prefix}{l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn write(book: &Book) -> Vec<u8> {
    let mut out = String::new();
    out.push_str(&book.meta.title);
    out.push('\n');
    if !book.meta.authors.is_empty() {
        out.push_str(&book.meta.authors.join(", "));
        out.push('\n');
    }
    for (i, chapter) in book.chapters.iter().enumerate() {
        out.push_str(if i == 0 { "\n\n" } else { "\n\n\n" });
        let parts: Vec<String> = chapter
            .iter()
            .map(|b| match b {
                Block::Heading(level, runs) => {
                    let t = plain(runs).replace('\n', " ");
                    let width = t.chars().count().min(80);
                    match level {
                        1 => format!("{t}\n{}", "=".repeat(width)),
                        2 => format!("{t}\n{}", "-".repeat(width)),
                        _ => t,
                    }
                }
                Block::Para {
                    runs,
                    indent,
                    quote,
                } => {
                    let t = plain(runs);
                    if *quote {
                        prefixed(&t, &"> ".repeat((*indent).max(1) as usize))
                    } else {
                        prefixed(&t, &"  ".repeat(*indent as usize))
                    }
                }
                Block::Pre(t) => prefixed(t, "    "),
                Block::Image { alt, .. } if alt.is_empty() => "[Image]".to_owned(),
                Block::Image { alt, .. } => format!("[Image: {alt}]"),
                Block::Rule => "* * *".to_owned(),
            })
            .collect();
        out.push_str(&parts.join("\n\n"));
    }
    let mut out = out.trim_end().to_owned();
    out.push('\n');
    out.into_bytes()
}
