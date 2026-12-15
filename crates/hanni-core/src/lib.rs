//! Library operations independent of the desktop, storage, and ebook formats.

use std::io::{Read, Seek};

/// A reader can seek within a book but has no write or path access.
pub trait BookInput: Read + Seek {}
impl<T: Read + Seek> BookInput for T {}

#[derive(Debug, PartialEq, Eq)]
pub enum PreviewError {
    Unsupported,
    Malformed,
    Unreadable,
}

/// Only fields found in the book. Never substitute a filename here.
pub struct Metadata {
    pub title: Option<String>,
    pub author: Option<String>,
}

pub trait MetadataReader {
    /// Read an input initially positioned at the start. Its final position is unspecified.
    fn read(&self, input: &mut dyn BookInput) -> Result<Metadata, PreviewError>;
}

#[derive(Debug, PartialEq, Eq)]
pub struct Preview {
    pub title: String,
    pub author: Option<String>,
}

/// Produce display values without importing a book or changing its embedded metadata.
pub fn preview(
    reader: &dyn MetadataReader,
    input: &mut dyn BookInput,
    display_name: &str,
) -> Result<Preview, PreviewError> {
    let metadata = reader.read(input)?;
    Ok(Preview {
        title: clean(metadata.title).unwrap_or_else(|| display_name.to_owned()),
        author: clean(metadata.author),
    })
}

fn clean(value: Option<String>) -> Option<String> {
    let text = value.as_deref()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct WithoutTitle;

    impl MetadataReader for WithoutTitle {
        fn read(&self, _: &mut dyn BookInput) -> Result<Metadata, PreviewError> {
            Ok(Metadata {
                title: Some("  ".into()),
                author: Some("  Ursula Le Guin  ".into()),
            })
        }
    }

    #[test]
    fn a_blank_title_uses_the_display_name_and_preserves_the_author() {
        let mut input = Cursor::new(&[] as &[u8]);
        let result = preview(&WithoutTitle, &mut input, "A Book.epub").unwrap();
        assert_eq!(result.title, "A Book.epub");
        assert_eq!(result.author.as_deref(), Some("Ursula Le Guin"));
    }
}
