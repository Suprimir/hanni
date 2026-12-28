//! Offline service that shows EPUB books with Minji. Only the verified files of a book and
//! viewport commands cross the pipes. Scripts never run, and nothing is read from outside of the
//! book.
mod book;
#[path = "../hanni-pdf/limits.rs"]
mod limits;
mod style;
mod view;

use limits::deadline;
use serde_json::Value;
use std::{
    io::{self, BufRead, Read, Write},
    process::exit,
};

/// Real books need up to 1.1 GB with four chapters open, and one full of large photos 2 GB.
const MEMORY: usize = 3 << 30;
const MAX_COMMAND: u64 = 16 << 20;

// Exit codes: 1 for the environment, 2 for the book, 3 for the pipe and 4 for a command.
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

fn run() -> Done {
    deadline(60);
    let mut input = io::stdin().lock();
    let mut renderer = view::Renderer::new(book::read(&mut input).ok_or(2)?);
    let mut line = String::new();
    loop {
        deadline(0);
        line.clear();
        let read = input.by_ref().take(MAX_COMMAND + 1).read_line(&mut line);
        // The desktop closes the pipe to finish.
        if read.unwrap_or(0) == 0 || line.len() as u64 > MAX_COMMAND {
            return Ok(());
        }
        deadline(15);
        renderer.answer(&serde_json::from_str(&line).map_err(|_| 4)?)?;
    }
}

fn main() {
    // A chapter that Minji gives up on is reported by this program, not by a panic message.
    std::panic::set_hook(Box::new(|_| {}));
    // Damaged files can nest deeply, and the main thread of Windows only has 1 MiB of stack.
    let result = limits::start(MEMORY).ok_or(1).and_then(|()| {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(run)
            .map_err(|_| 1)?
            .join()
            .unwrap_or(Err(4))
    });
    if let Err(code) = result {
        exit(code)
    }
}
