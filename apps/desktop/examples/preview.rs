//! Development harness for the desktop's blocking preview operation.
use hanni_core::PreviewError;
use hanni_desktop::layout::{BookFormat, ManagedLayout};
use std::{env, path::Path, process::ExitCode};

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1).peekable();
    let layout = args.next_if(|arg| arg == "--layout").is_some();
    let Some(path) = args.next().filter(|_| args.next().is_none()) else {
        eprintln!("Usage: preview [--layout] <book.epub>");
        return ExitCode::FAILURE;
    };
    match hanni_desktop::preview_file(Path::new(&path)) {
        Ok(book) if layout => {
            let mut plan = ManagedLayout::new(book);
            let folder = plan.folder().to_owned();
            let filename = plan.add_file(BookFormat::Epub, None);
            println!("books/{folder}/{filename}");
            println!("books/{}/metadata.json", plan.folder());
            println!("{:#}", plan.metadata_json());
            ExitCode::SUCCESS
        }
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
