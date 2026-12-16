//! Printable PDF. The document is laid out by the isolated `hanni-print`
//! helper (Qt6Gui QTextDocument and QPdfWriter). The helper receives generated,
//! escaped rich text and raw images over a pipe; it cannot load files or URLs.
use super::{Block, Book, Error, Options, Result, check, inline, xml};
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(300);

/// The helper beside the executable, or the one built by Cargo.
pub fn helper() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let installed = exe.with_file_name("hanni-print");
    if installed.is_file() {
        return Some(installed);
    }
    let dir = exe.parent()?;
    let root = if dir.ends_with("deps") {
        dir.parent()?
    } else {
        dir
    };
    if root.join("hanni-print").is_file() {
        return Some(root.join("hanni-print"));
    }
    option_env!("HANNI_PRINT_BUILD")
        .map(PathBuf::from)
        .filter(|p| p.starts_with(root.join("build")) && p.is_file())
}

fn page(
    book: &Book,
    o: &Options,
    images: &std::collections::BTreeMap<usize, super::Img<'_>>,
    slots: &mut Vec<usize>,
) -> String {
    // Text area in CSS pixels (96 per inch).
    let (w, h) = o.text_mm();
    let (area_w, area_h) = (w / 25.4 * 96.0, h / 25.4 * 96.0);
    let tags = ("b", "i", "code");
    let mut s = String::from("<html><head><meta charset=\"utf-8\"></head><body>");
    s.push_str(&format!(
        "<h1 align=\"center\" style=\"margin-top:{}px\">{}</h1>",
        (area_h * 0.25) as i64,
        xml(&book.meta.title)
    ));
    if !book.meta.authors.is_empty() {
        s.push_str(&format!(
            "<p align=\"center\"><i>{}</i></p>",
            xml(&book.meta.authors.join(", "))
        ));
    }
    for chapter in &book.chapters {
        let mut first = true;
        for b in chapter {
            let brk = if std::mem::take(&mut first) {
                " style=\"page-break-before:always\""
            } else {
                ""
            };
            match b {
                Block::Heading(level, runs) => s.push_str(&format!(
                    "<h{level}{brk}>{}</h{level}>",
                    inline(runs, tags, "<br>", xml)
                )),
                Block::Para {
                    runs,
                    indent,
                    quote,
                } => {
                    let mut style = String::new();
                    if *indent > 0 {
                        style.push_str(&format!("margin-left:{}px;", u32::from(*indent) * 24));
                    }
                    if first_brk(brk) {
                        style.push_str("page-break-before:always;");
                    }
                    let body = inline(runs, tags, "<br>", xml);
                    let body = if *quote {
                        format!("<i>{body}</i>")
                    } else {
                        body
                    };
                    s.push_str(&format!("<p style=\"{style}\">{body}</p>"));
                }
                Block::Pre(t) => s.push_str(&format!("<pre{brk}>{}</pre>", xml(t))),
                Block::Image { id, .. } => {
                    let Some(img) = images.get(id) else { continue };
                    let scale = (area_w / f64::from(img.w))
                        .min(area_h * 0.7 / f64::from(img.h))
                        .min(1.0);
                    let slot = match slots.iter().position(|x| x == id) {
                        Some(i) => i,
                        None => {
                            slots.push(*id);
                            slots.len() - 1
                        }
                    };
                    s.push_str(&format!(
                        "<p align=\"center\"{brk}><img src=\"hanni:i{slot}\" width=\"{}\" height=\"{}\"></p>",
                        (f64::from(img.w) * scale).max(1.0) as u32,
                        (f64::from(img.h) * scale).max(1.0) as u32
                    ));
                }
                Block::Rule => s.push_str(&format!("<hr{brk}>")),
            }
        }
    }
    s.push_str("</body></html>");
    s
}
fn first_brk(brk: &str) -> bool {
    !brk.is_empty()
}

pub(super) fn write(book: &Book, o: &Options, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let helper = helper().ok_or(Error::PrintEngine)?;
    let images = super::used_images(book, &["image/png", "image/jpeg", "image/gif"]);
    let mut slots = Vec::new();
    let html = page(book, o, &images, &mut slots);
    let header = serde_json::json!({
        "paper": o.paper.name(),
        "margin": o.margin,
        "font": o.font,
        "title": book.meta.title,
        "author": book.meta.authors.join(", "),
        "html": html.len(),
        "images": slots.iter().map(|i| images[i].data.len()).collect::<Vec<_>>(),
    });
    let header = serde_json::to_vec(&header).map_err(|_| Error::Invalid)?;
    let mut request = Vec::with_capacity(8 + header.len() + html.len());
    request.extend_from_slice(&(header.len() as u32).to_be_bytes());
    request.extend_from_slice(&header);
    request.extend_from_slice(html.as_bytes());
    for i in &slots {
        request.extend_from_slice(&images[i].data);
    }
    check(cancel)?;

    let mut child = Command::new(helper)
        .env_clear()
        .env("QT_QPA_PLATFORM", "offscreen")
        .env("LANG", "C.UTF-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = child.stdin.take().ok_or(Error::Invalid)?;
    let stdout = child.stdout.take().ok_or(Error::Invalid)?;
    let feeder = std::thread::spawn(move || {
        let _ = stdin.write_all(&request);
    });
    let collector = std::thread::spawn(move || {
        let mut out = Vec::new();
        stdout
            .take(super::MAX_OUTPUT as u64 + 1)
            .read_to_end(&mut out)
            .map(|_| out)
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Ok(status);
        }
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            break Err(Error::Cancelled);
        }
        if started.elapsed() > TIMEOUT {
            break Err(Error::Invalid);
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    if status.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = feeder.join();
    let out = collector.join().map_err(|_| Error::Invalid)??;
    let status = status?;
    if !status.success() || out.len() > super::MAX_OUTPUT || !out.starts_with(b"%PDF-") {
        return Err(Error::Invalid);
    }
    Ok(out)
}
