//! Desktop composition. The UI consumes Hanni values, not parser objects.

pub mod catalog;
mod epub;
pub mod layout;

use hanni_core::{MetadataReader, Preview, PreviewError, preview};
use std::{fs::File, path::Path};

/// Blocking operation for a desktop worker. Opens the source read-only.
pub fn preview_file(path: &Path) -> Result<Preview, PreviewError> {
    let mut file = File::open(path).map_err(|_| PreviewError::Unreadable)?;
    let name = path.file_name().ok_or(PreviewError::Unreadable)?;
    preview(&metadata_reader(), &mut file, &name.to_string_lossy())
}

fn metadata_reader() -> impl MetadataReader {
    epub::EpubReader
}

#[cfg(test)]
mod tests;
