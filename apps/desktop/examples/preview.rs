//! Development harness for the desktop's blocking preview operation.
use hanni_core::PreviewError;
use std::{env, path::Path, process::ExitCode};

fn main() -> ExitCode {
    let Some(path) = env::args_os().nth(1) else {
        eprintln!("Usage: preview <book.epub>");
        return ExitCode::FAILURE;
    };
    match hanni_desktop::preview_file(Path::new(&path)) {
        Ok(book) => {
            println!("{}", book.title);
            if let Some(author) = book.author {
                println!("{author}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!(
                "{}",
                match error {
                    PreviewError::Unsupported => "Select a supported EPUB file.",
                    PreviewError::Malformed => "The EPUB metadata is damaged. Try another copy.",
                    PreviewError::Unreadable => "Could not read the book. Check access and retry.",
                }
            );
            ExitCode::FAILURE
        }
    }
}
