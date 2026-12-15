use hanni_core::{BookInput, Metadata, MetadataReader, PreviewError};
use roxmltree::{Document, ParsingOptions};
use std::io::{ErrorKind, Read};
use zip::{ZipArchive, result::ZipError};

const CONTAINER: &str = "urn:oasis:names:tc:opendocument:xmlns:container";
const OPF: &str = "http://www.idpf.org/2007/opf";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const MIME: &str = "application/epub+zip";
const MAX_XML_BYTES: u64 = 2 * 1024 * 1024;

pub(super) struct EpubReader;

impl MetadataReader for EpubReader {
    fn read(&self, input: &mut dyn BookInput) -> Result<Metadata, PreviewError> {
        let mut signature = [0; 4];
        input
            .read_exact(&mut signature)
            .map_err(|error| match error.kind() {
                ErrorKind::UnexpectedEof => PreviewError::Unsupported,
                _ => PreviewError::Unreadable,
            })?;
        if &signature != b"PK\x03\x04" {
            return Err(PreviewError::Unsupported);
        }
        input.rewind().map_err(|_| PreviewError::Unreadable)?;
        let mut archive = ZipArchive::new(input).map_err(zip_error)?;
        if archive.index_for_name("mimetype").is_none()
            || entry(&mut archive, "mimetype", MIME.len() as u64)? != MIME
        {
            return Err(PreviewError::Unsupported);
        }

        let container = entry(&mut archive, "META-INF/container.xml", MAX_XML_BYTES)?;
        let index = parse(&container)?;
        let root = index.root_element();
        if !root.has_tag_name((CONTAINER, "container")) {
            return Err(PreviewError::Malformed);
        }
        let path = root
            .descendants()
            .find(|node| node.has_tag_name((CONTAINER, "rootfile")))
            .and_then(|node| node.attribute("full-path"))
            .ok_or(PreviewError::Malformed)?;

        // Resolve the package inside the archive only. Never extract to disk.
        let package = entry(&mut archive, path, MAX_XML_BYTES)?;
        let doc = parse(&package)?;
        let root = doc.root_element();
        if !root.has_tag_name((OPF, "package")) {
            return Err(PreviewError::Malformed);
        }
        let fields = root
            .children()
            .find(|node| node.has_tag_name((OPF, "metadata")))
            .ok_or(PreviewError::Malformed)?;
        let field = |name: &str| {
            fields
                .children()
                .find(|node| node.has_tag_name((DC, name)))
                .and_then(|node| node.text())
                .map(str::to_owned)
        };
        Ok(Metadata {
            title: field("title"),
            author: field("creator"),
        })
    }
}

fn parse(xml: &str) -> Result<Document<'_>, PreviewError> {
    Document::parse_with_options(
        xml,
        ParsingOptions {
            nodes_limit: 50_000,
            ..Default::default()
        },
    )
    .map_err(|_| PreviewError::Malformed)
}

fn entry(
    archive: &mut ZipArchive<&mut dyn BookInput>,
    name: &str,
    limit: u64,
) -> Result<String, PreviewError> {
    let file = archive.by_name(name).map_err(zip_error)?;
    if file.size() > limit {
        return Err(PreviewError::Unsupported);
    }
    let mut text = String::new();
    file.take(limit + 1)
        .read_to_string(&mut text)
        .map_err(|err| match err.kind() {
            ErrorKind::InvalidData | ErrorKind::UnexpectedEof => PreviewError::Malformed,
            _ => PreviewError::Unreadable,
        })?;
    if text.len() as u64 > limit {
        return Err(PreviewError::Unsupported);
    }
    Ok(text)
}

fn zip_error(error: ZipError) -> PreviewError {
    match error {
        ZipError::UnsupportedArchive(_)
        | ZipError::InvalidPassword
        | ZipError::CompressionMethodNotSupported(_) => PreviewError::Unsupported,
        ZipError::Io(err) if err.kind() != ErrorKind::UnexpectedEof => PreviewError::Unreadable,
        _ => PreviewError::Malformed,
    }
}
