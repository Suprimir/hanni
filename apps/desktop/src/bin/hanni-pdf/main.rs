//! Offline PDF service over Minji. Only the verified bytes and viewport commands cross the pipes.
//! Never runs document actions, follows links or opens files.
mod limits;
mod page;
mod view;

use limits::deadline;
use minji::Pdf;
use page::Words;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Read, Write},
    process::exit,
};

const MEMORY: usize = 1536 << 20;
const MAX_FILE: u32 = 256 << 20;
const MAX_PAGES: usize = 10_000;

// Exit codes: 1 for the environment, 2 for the document, 3 for a page and 4 for a viewport.
type Done = Result<(), i32>;

/// A length in four bytes, a JSON report and the pixels that it describes.
fn send(info: &Value, pixels: &[u8]) -> Done {
    let data = info.to_string();
    let mut out = io::stdout().lock();
    out.write_all(&(data.len() as u32).to_be_bytes())
        .and_then(|()| out.write_all(data.as_bytes()))
        .and_then(|()| out.write_all(pixels))
        .and_then(|()| out.flush())
        .map_err(|_| 3)
}

fn send_image(image: &minji::Image) -> Done {
    send(
        &json!({"w": image.width(), "h": image.height()}),
        image.rgba(),
    )
}

/// The next request, or None when the desktop closes the pipe.
fn command(input: &mut impl BufRead, max: u64) -> Option<String> {
    let mut line = String::new();
    input.take(max + 1).read_line(&mut line).ok()?;
    (!line.is_empty() && line.len() as u64 <= max).then_some(line)
}

fn text(pdf: &Pdf) -> Done {
    for i in 0..pdf.page_count() {
        // One damaged page does not hide the text of the others.
        let text = Words::read(pdf, i).map(|words| words.text(0..usize::MAX));
        send(&json!({"text": text}), &[])?;
    }
    Ok(())
}

fn thumbs(pdf: &Pdf, start: usize) -> Done {
    for i in start..(start + 6).min(pdf.page_count()) {
        match page::fitted(pdf, i, 144., 182.) {
            Some(image) => send_image(&image)?,
            None => send(&json!({"w": 1, "h": 1}), &[255; 4])?,
        }
    }
    Ok(())
}

/// Request and response service for conversions and the notebook:
/// - "words N" gives the words of a page with their place in points, or null if it is damaged.
/// - "area N START END" gives the place of a range of that text as fractions of the page.
/// - "render N W H SPLIT" gives the page fitted in a box. Landscape pages get a box twice as wide
///   when SPLIT is 1, so that halves stay sharp.
fn batch(pdf: &Pdf, info: &Value, input: &mut impl BufRead) -> Done {
    send(info, &[])?;
    let mut last: Option<(usize, Words)> = None;
    loop {
        deadline(0);
        let Some(line) = command(input, 128) else {
            return Ok(());
        };
        deadline(40);
        let fields: Vec<&str> = line.split_whitespace().collect();
        let number = |i: usize| {
            fields
                .get(i)
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0)
        };
        let i = number(1);
        if i >= pdf.page_count() {
            return Err(3);
        }
        let size = page::size(pdf, i).ok_or(3)?;
        let name = fields.first().copied().unwrap_or_default();
        if matches!(name, "words" | "area") && last.as_ref().is_none_or(|(page, _)| *page != i) {
            last = Words::read(pdf, i).map(|words| (i, words));
        }
        let words = last.as_ref().map(|(_, words)| words);
        match name {
            "words" => {
                let words = words.map(|words| {
                    let list = words.iter().take(40_000).map(|(_, word, text)| {
                        let r = word.bounds;
                        json!([r.left, r.top, r.right - r.left, r.bottom - r.top, text])
                    });
                    list.collect::<Vec<_>>()
                });
                send(&json!({"w": size.0, "h": size.1, "words": words}), &[])?
            }
            "area" => {
                let area = words.map(|words| words.area(number(2)..number(3), size));
                send(&json!({"area": area.unwrap_or_default()}), &[])?
            }
            "render" => {
                let [mut w, h] = [2, 3].map(|i| number(i) as f64);
                if ![w, h].iter().all(|v| (16. ..=4096.).contains(v)) {
                    return Err(3);
                }
                if number(4) == 1 && size.0 > size.1 * 1.2 {
                    w *= 2.
                }
                // A conversion must not lose a page in silence, so this one is an error.
                send_image(&page::fitted(pdf, i, w, h).ok_or(3)?)?
            }
            _ => return Err(3),
        }
    }
}

fn run() -> Done {
    deadline(25);
    let mut input = io::stdin().lock();
    let mut size = [0; 4];
    input.read_exact(&mut size).map_err(|_| 1)?;
    let size = u32::from_be_bytes(size);
    if size > MAX_FILE {
        return Err(1);
    }
    let mut data = vec![0; size as usize];
    input.read_exact(&mut data).map_err(|_| 2)?;
    if !data.starts_with(b"%PDF-") {
        return Err(2);
    }
    let pdf = Pdf::new(data).map_err(|_| 2)?;
    if pdf.page_count() > MAX_PAGES {
        return Err(2);
    }
    let clean = |text: &Option<String>, max| {
        let words: Vec<_> = text
            .as_deref()
            .unwrap_or_default()
            .split_whitespace()
            .collect();
        words.join(" ").chars().take(max).collect::<String>()
    };
    let info = json!({
        "pages": pdf.page_count(),
        "title": clean(&pdf.info().title, 512),
        "author": clean(&pdf.info().author, 256),
    });
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    match mode.as_str() {
        "info" => {
            page::size(&pdf, 0).ok_or(2)?;
            send(&info, &[])
        }
        "text" => text(&pdf),
        "cover" => send_image(&page::fitted(&pdf, 0, 380., 570.).ok_or(3)?),
        "thumb" => thumbs(
            &pdf,
            args.next().and_then(|v| v.parse().ok()).unwrap_or_default(),
        ),
        "batch" => batch(&pdf, &info, &mut input),
        _ => {
            let mut view = view::View::new(&pdf);
            loop {
                deadline(0);
                let Some(line) = command(&mut input, 4 << 20) else {
                    return Ok(());
                };
                deadline(20);
                view.answer(&serde_json::from_str(&line).map_err(|_| 4)?)?
            }
        }
    }
}

fn main() {
    // A page that Minji gives up on is reported by this program, not by a panic message.
    std::panic::set_hook(Box::new(|_| {}));
    // Damaged files can nest deeply, and the main thread of Windows only has 1 MiB of stack.
    let result = limits::start(MEMORY).ok_or(1).and_then(|()| {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(run)
            .map_err(|_| 1)?
            .join()
            .unwrap_or(Err(3))
    });
    if let Err(code) = result {
        exit(code)
    }
}
