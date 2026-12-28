//! Offline service that shows CBZ and CBR comics with Minji. Only the verified bytes and viewport
//! commands cross the pipes. Nothing is extracted to disk.
mod book;
#[path = "../hanni-pdf/limits.rs"]
mod limits;
mod view;

use book::Book;
use limits::deadline;
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Cursor, Read, Seek, Write},
    process::exit,
};

/// A comic of 1 GiB with pages of 40 megapixels uses 1.5 GB, and Linux also counts what it reserves
/// for each thread.
const MEMORY: usize = 2 << 30;
const MAX_FILE: u32 = 1 << 30;
const MAX_COMMAND: u64 = 4 << 20;

// Exit codes: 1 for the environment, 2 for the comic, 3 for a page and 4 for a viewport.
type Res<T> = Result<T, i32>;

/// A length in four bytes, a JSON report and the bytes that it describes.
fn send(info: &Value, bytes: &[u8]) -> Res<()> {
    let data = info.to_string();
    let mut out = io::stdout().lock();
    out.write_all(&(data.len() as u32).to_be_bytes())
        .and_then(|()| out.write_all(data.as_bytes()))
        .and_then(|()| out.write_all(bytes))
        .and_then(|()| out.flush())
        .map_err(|_| 3)
}

fn send_image(image: &minji::Image) -> Res<()> {
    send(
        &json!({"w": image.width(), "h": image.height()}),
        image.rgba(),
    )
}

fn thumbs<R: Read + Seek>(book: &mut Book<R>, start: usize) -> Res<()> {
    if start >= book.len() {
        return Err(3);
    }
    for i in start..(start + 6).min(book.len()) {
        send_image(&book.fitted(i, 144, 182)?)?;
    }
    Ok(())
}

/// The files of all the pages in reading order, for conversions.
fn raw<R: Read + Seek>(book: &mut Book<R>) -> Res<()> {
    deadline(0);
    send(&book.info(), &[])?;
    for i in 0..book.len() {
        let (file, format) = book.file(i)?;
        let (w, h) = book.size(i)?;
        let info =
            json!({"name": book.name(i), "format": format, "w": w, "h": h, "len": file.len()});
        send(&info, &file)?;
    }
    Ok(())
}

/// Answers viewports until the desktop has no more.
fn show<R: Read + Seek>(book: Book<R>, input: &mut impl BufRead) -> Res<()> {
    let mut view = view::View::new(book);
    let mut line = String::new();
    loop {
        deadline(0);
        line.clear();
        let read = input.by_ref().take(MAX_COMMAND + 1).read_line(&mut line);
        // The desktop closes the pipe to finish.
        if read.unwrap_or(0) == 0 || line.len() as u64 > MAX_COMMAND {
            return Ok(());
        }
        deadline(20);
        view.answer(&serde_json::from_str(&line).map_err(|_| 4)?)?;
    }
}

/// The file itself, which the desktop has already opened, and only to read.
fn inherited() -> io::Result<File> {
    #[cfg(unix)]
    use std::os::fd::AsFd;
    #[cfg(windows)]
    use std::os::windows::io::AsHandle;
    let input = io::stdin();
    #[cfg(unix)]
    let file = input.as_fd().try_clone_to_owned()?;
    #[cfg(windows)]
    let file = input.as_handle().try_clone_to_owned()?;
    Ok(file.into())
}

fn run() -> Res<()> {
    deadline(40);
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    if mode == "import" {
        let mut book = Book::open(BufReader::new(inherited().map_err(|_| 1)?))?;
        book.check()?;
        // The information only goes out if the cover can be drawn.
        let image = book.fitted(0, 380, 570)?;
        send(&book.info(), &[])?;
        return send_image(&image);
    }
    let mut input = io::stdin().lock();
    let mut size = [0; 4];
    input.read_exact(&mut size).map_err(|_| 1)?;
    let size = u32::from_be_bytes(size);
    if size > MAX_FILE {
        return Err(1);
    }
    let mut data = vec![0; size as usize];
    input.read_exact(&mut data).map_err(|_| 2)?;
    // The desktop checks the hash of what it sends. Never look at the comic before.
    let mut approved = [0];
    if mode == "reader" && (input.read_exact(&mut approved).is_err() || approved != [1]) {
        return Err(2);
    }
    let mut book = Book::open(Cursor::new(data))?;
    match mode.as_str() {
        "reader" => {
            send(&book.info(), &[])?;
            return show(book, &mut input);
        }
        // For one page of a preview.
        "" => return show(book, &mut input),
        _ => book.check()?,
    }
    match mode.as_str() {
        "info" => {
            book.page(0)?;
            send(&book.info(), &[])
        }
        "cover" => send_image(&book.fitted(0, 380, 570)?),
        "thumb" => {
            let start = args.next().and_then(|v| v.parse().ok());
            thumbs(&mut book, start.unwrap_or_default())
        }
        "raw" => raw(&mut book),
        _ => Err(1),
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
