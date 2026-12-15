use super::*;
use hanni_core::{BookInput, Metadata};
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

struct FixtureReader;

impl MetadataReader for FixtureReader {
    fn read(&self, _: &mut dyn BookInput) -> Result<Metadata, PreviewError> {
        Ok(Metadata {
            title: Some("Sea & Sky".into()),
            author: Some("Lucía".into()),
        })
    }
}

// Minimal ZIP fixture for the metadata path, not a complete publication.
fn book(fields: &str) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("mimetype", stored).unwrap();
    zip.write_all(b"application/epub+zip").unwrap();
    let compressed = stored.compression_method(CompressionMethod::Deflated);
    zip.start_file("META-INF/container.xml", compressed)
        .unwrap();
    zip.write_all(
        br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
        <rootfiles><rootfile full-path="Books/content.opf"/></rootfiles></container>"#,
    )
    .unwrap();
    zip.start_file("Books/content.opf", compressed).unwrap();
    write!(
        zip,
        r#"<package xmlns="http://www.idpf.org/2007/opf">
        <metadata xmlns:d="http://purl.org/dc/elements/1.1/">{fields}</metadata></package>"#
    )
    .unwrap();
    zip.finish().unwrap().into_inner()
}

#[test]
fn switching_readers_preserves_the_preview() {
    let bytes = book("<d:title> Sea &amp; Sky </d:title><d:creator>Lucía</d:creator>");
    let expected = Preview {
        title: "Sea & Sky".into(),
        author: Some("Lucía".into()),
    };
    let real = metadata_reader();
    let readers: [&dyn MetadataReader; 2] = [&FixtureReader, &real];
    for reader in readers {
        let mut input = Cursor::new(bytes.as_slice());
        assert_eq!(
            preview(reader, &mut input, "download.epub").unwrap(),
            expected
        );
    }
}

#[test]
fn missing_fields_fall_back_to_the_display_name_without_an_invented_author() {
    for fields in ["", "<d:title>   </d:title>"] {
        let mut input = Cursor::new(book(fields));
        assert_eq!(
            preview(&metadata_reader(), &mut input, "Café.epub"),
            Ok(Preview {
                title: "Café.epub".into(),
                author: None
            })
        );
    }
}

#[test]
fn damaged_metadata_and_unsupported_inputs_are_distinct() {
    let reader = metadata_reader();
    let mut malformed = Cursor::new(book("<d:title>"));
    assert_eq!(
        preview(&reader, &mut malformed, "a.epub"),
        Err(PreviewError::Malformed)
    );
    let mut other = Cursor::new(b"%PDF-1.7");
    assert_eq!(
        preview(&reader, &mut other, "a.epub"),
        Err(PreviewError::Unsupported)
    );
}
