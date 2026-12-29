//! Offline service that lays out the text of a book and writes it as a PDF. It reads one request
//! from the pipe: a length in four bytes, the book as JSON, and then its images.
#[path = "../../catalog/writers/block.rs"]
mod block;
#[path = "../hanni-pdf/limits.rs"]
mod limits;
mod pages;
mod text;

use serde::Deserialize;
use std::{
    io::{Read, Write},
    process::exit,
};

const MEMORY: usize = 3 << 30;
const MAX_BOOK: u64 = 512 << 20;
const MAX_IMAGE: u64 = 64 << 20;

/// Sizes in millimetres, except the font, in points.
#[derive(Deserialize)]
pub struct Request {
    width: f32,
    height: f32,
    margin: f32,
    font: f32,
    title: String,
    authors: Vec<String>,
    language: String,
    chapters: Vec<Vec<block::Block>>,
    /// Level, title, chapter and block.
    outline: Vec<(u8, String, usize, usize)>,
    /// Chapter and block of each internal link, if found.
    #[serde(default)]
    targets: Vec<Option<(usize, usize)>>,
    /// Number, width, height and length in bytes.
    images: Vec<(usize, u32, u32, u64)>,
}

// Exit codes: 1 for the environment, 2 for the request and 3 for the PDF.
fn read(input: &mut impl Read, size: u64, most: u64) -> Result<Vec<u8>, i32> {
    if size > most {
        return Err(2);
    }
    let mut data = vec![0; size as usize];
    input.read_exact(&mut data).map_err(|_| 2)?;
    Ok(data)
}

fn run() -> Result<(), i32> {
    limits::deadline(290);
    let mut input = std::io::stdin().lock();
    let mut size = [0; 4];
    input.read_exact(&mut size).map_err(|_| 1)?;
    let book = read(&mut input, u32::from_be_bytes(size).into(), MAX_BOOK)?;
    let book: Request = serde_json::from_slice(&book).map_err(|_| 2)?;
    if !((140.0..=1000.0).contains(&book.width)
        && (140.0..=1000.0).contains(&book.height)
        && (0.0..=50.0).contains(&book.margin)
        && (6.0..=36.0).contains(&book.font))
    {
        return Err(2);
    }
    let mut images = Vec::new();
    for &(id, w, h, size) in &book.images {
        images.push((id, w, h, read(&mut input, size, MAX_IMAGE)?));
    }
    let pdf = pages::write(&book, images).ok_or(3)?;
    let mut out = std::io::stdout().lock();
    out.write_all(&pdf)
        .and_then(|()| out.flush())
        .map_err(|_| 1)
}

fn main() {
    if limits::start(MEMORY).is_none() {
        exit(1);
    }
    if let Err(code) = run() {
        exit(code);
    }
}
