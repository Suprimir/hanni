//! Printable PDF. The document is laid out by the isolated `hanni-print` helper, which receives
//! the text and the images over a pipe. It cannot load the files or URLs of a book.
use super::{Block, Book, Error, Options, Result, check, line, plain};
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::Stdio,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(300);

/// The helper beside the executable.
fn helper() -> Option<PathBuf> {
    crate::catalog::helpers::executable("hanni-print", None)
}

/// Level, title, chapter and block of each entry. Books without a real table of contents use
/// their headings.
fn outline(book: &Book) -> Vec<(u8, String, usize, usize)> {
    if book.contents.len() > 1 {
        let entries = book.contents.iter();
        return entries
            .map(|e| (e.level, e.title.clone(), e.chapter, e.block))
            .collect();
    }
    let mut out = Vec::new();
    for (chapter, blocks) in book.chapters.iter().enumerate() {
        for (i, block) in blocks.iter().enumerate() {
            if let Block::Heading(level, runs) = block {
                out.push((*level, line(&plain(runs)), chapter, i));
            }
        }
    }
    out.retain(|(_, title, ..)| !title.is_empty());
    out
}

pub(super) fn write(book: &Book, o: &Options, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let helper = helper().ok_or(Error::PrintEngine)?;
    let images = super::used_images(
        book,
        &["image/png", "image/jpeg", "image/gif", "image/webp"],
    );
    let (width, height) = o.paper.mm();
    let request = serde_json::to_vec(&serde_json::json!({
        "width": width,
        "height": height,
        "margin": o.margin,
        "font": o.font,
        "title": book.meta.title,
        "authors": book.meta.authors,
        "language": book.meta.language,
        "chapters": book.chapters,
        "outline": outline(book),
        "targets": book.targets,
        "images": images.iter().map(|(id, i)| (id, i.w, i.h, i.data.len())).collect::<Vec<_>>(),
    }))
    .map_err(|_| Error::Invalid)?;
    let mut request = [&(request.len() as u32).to_be_bytes()[..], &request].concat();
    for image in images.values() {
        request.extend_from_slice(&image.data);
    }
    check(cancel)?;

    let mut child = crate::helper_command(helper)
        .env_clear()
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
