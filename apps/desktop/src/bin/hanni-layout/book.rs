//! Joins the files that the desktop sends in a book that Minji can open. Books that were
//! converted when opening them do not have an EPUB file to send instead.
use minji::Epub;
use serde_json::Value;
use std::{
    collections::HashSet,
    fmt::Write as _,
    io::{Cursor, Read, Write},
};
use zip::{CompressionMethod, ZipWriter, result::ZipResult, write::SimpleFileOptions};

pub type Book = Epub<Cursor<Vec<u8>>>;

const MAX_HEADER: usize = 16 << 20;
const MAX_FILES: u64 = 10_000;
const MAX_NAME: usize = 65_535;
const MAX_FILE: usize = 64 << 20;
const MAX_FILES_SIZE: usize = 256 << 20;

/// Bytes with their length in four bytes before them.
fn frame(input: &mut impl Read, limit: usize) -> Option<Vec<u8>> {
    let mut size = [0; 4];
    input.read_exact(&mut size).ok()?;
    let size = u32::from_be_bytes(size) as usize;
    if size > limit {
        return None;
    }
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

struct Archive(ZipWriter<Cursor<Vec<u8>>>);

impl Archive {
    fn new() -> Self {
        Self(ZipWriter::new(Cursor::new(vec![])))
    }

    fn put(&mut self, name: &str, bytes: &[u8]) -> ZipResult<()> {
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        self.0.start_file(name, options)?;
        Ok(self.0.write_all(bytes)?)
    }

    fn open(self) -> Option<Book> {
        Epub::new(self.0.finish().ok()?).ok()
    }
}

/// Reads a header and the files of the book.
pub fn read(input: &mut impl Read) -> Option<Book> {
    let header: Value = serde_json::from_slice(&frame(input, MAX_HEADER)?).ok()?;
    let count = header["count"].as_u64()?;
    if !(1..=MAX_FILES).contains(&count) {
        return None;
    }
    let mut chapters: Vec<&str> = header["sections"]
        .as_array()?
        .iter()
        .filter_map(|section| section[0].as_str())
        .collect();
    chapters.dedup();

    let (mut book, mut outline) = (Archive::new(), Archive::new());
    let mut about = vec![];
    let mut names = HashSet::new();
    let mut left = MAX_FILES_SIZE;
    for _ in 0..count {
        let name = String::from_utf8(frame(input, MAX_NAME)?).ok()?;
        let bytes = frame(input, MAX_FILE.min(left))?;
        left -= bytes.len();
        if !names.insert(name.clone()) {
            continue;
        }
        let lower = name.to_lowercase();
        if lower.starts_with("meta-inf/") {
            // The desktop has already removed the protection of the fonts.
            if lower != "meta-inf/encryption.xml" {
                outline.put(&name, &bytes).ok()?;
                about.push((name, bytes));
            }
            continue;
        }
        let known: &[u8] = if lower.ends_with(".opf") { &bytes } else { &[] };
        outline.put(&name, known).ok()?;
        book.put(&name, &bytes).ok()?;
    }

    // The description of the book says which chapters have a fixed design, but it can be
    // missing, or name the chapters in another way. The outline is enough to know it.
    let complete = outline.open().is_some_and(|outline| {
        let known: HashSet<_> = (0..outline.chapter_count())
            .filter_map(|chapter| outline.chapter_name(chapter))
            .collect();
        chapters.iter().all(|chapter| known.contains(chapter))
    });
    if complete {
        for (name, bytes) in about {
            book.put(&name, &bytes).ok()?;
        }
    } else {
        let language = header["language"].as_str().unwrap_or_default();
        // A file with this name would be another description.
        let name = (0..)
            .map(|n| format!("hanni-{n}.opf"))
            .find(|name| !names.contains(name))?;
        book.put(&name, package(&chapters, language).as_bytes())
            .ok()?;
        let container = format!(
            "<container xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\" \
             version=\"1.0\"><rootfiles><rootfile full-path=\"{name}\" \
             media-type=\"application/oebps-package+xml\"/></rootfiles></container>"
        );
        book.put("META-INF/container.xml", container.as_bytes())
            .ok()?;
    }
    book.open()
}

/// The least that a book has to say about itself.
fn package(chapters: &[&str], language: &str) -> String {
    let (mut items, mut spine) = (String::new(), String::new());
    for (i, path) in chapters.iter().enumerate() {
        let mut address = String::new();
        for byte in path.bytes() {
            if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
                address.push(byte.into());
            } else {
                let _ = write!(address, "%{byte:02X}");
            }
        }
        let _ = write!(
            items,
            "<item id=\"i{i}\" href=\"{address}\" media-type=\"application/xhtml+xml\"/>"
        );
        let _ = write!(spine, "<itemref idref=\"i{i}\"/>");
    }
    let language: String = language
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    format!(
        "<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\">\
         <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
         <dc:language>{language}</dc:language></metadata>\
         <manifest>{items}</manifest><spine>{spine}</spine></package>"
    )
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A book as the desktop sends it.
    pub fn data(sections: &[&str], files: &[(&str, &str)]) -> Vec<u8> {
        let sections: Vec<_> = sections.iter().map(|path| (path, "", "")).collect();
        let header = serde_json::json!({
            "count": files.len(), "sections": sections, "language": "pt-BR",
        });
        let mut data = vec![];
        let mut put = |bytes: &[u8]| {
            data.extend((bytes.len() as u32).to_be_bytes());
            data.extend(bytes);
        };
        put(header.to_string().as_bytes());
        for (name, text) in files {
            put(name.as_bytes());
            put(text.as_bytes());
        }
        data
    }

    fn sent(sections: &[&str], files: &[(&str, &str)]) -> Option<Book> {
        read(&mut data(sections, files).as_slice())
    }

    const CONTAINER: (&str, &str) = (
        "META-INF/container.xml",
        "<container><rootfiles><rootfile full-path=\"a/book.opf\"/></rootfiles></container>",
    );
    const PACKAGE: (&str, &str) = (
        "a/book.opf",
        "<package><metadata><language>ja</language>\
         <meta property=\"rendition:layout\">pre-paginated</meta></metadata>\
         <manifest><item id=\"x\" href=\"x.xhtml\"/></manifest>\
         <spine><itemref idref=\"x\"/></spine></package>",
    );

    #[test]
    fn keeps_what_the_book_says_about_itself() {
        let files = [("a/x.xhtml", "<p>x</p>"), PACKAGE, CONTAINER];
        let book = sent(&["a/x.xhtml", "a/x.xhtml"], &files).unwrap();
        assert!(book.info().fixed_layout);
        assert_eq!(book.info().language.as_deref(), Some("ja"));
        // The rest would be read with a key that no longer matches.
        let hidden = "<encryption><EncryptedData><EncryptionMethod Algorithm=\"other\"/>\
            <CipherData><CipherReference URI=\"a/x.xhtml\"/></CipherData>\
            </EncryptedData></encryption>";
        let files = [
            files[0],
            PACKAGE,
            CONTAINER,
            ("META-INF/encryption.xml", hidden),
        ];
        assert!(sent(&["a/x.xhtml"], &files).is_some());
    }

    #[test]
    fn describes_the_chapters_that_the_book_does_not() {
        let odd = "a/100% ñ #1 & \"2\".xhtml";
        for extra in [None, Some(PACKAGE), Some(("hanni-0.opf", "<package/>"))] {
            let mut files = vec![(odd, "<p>one</p>"), ("a/x.xhtml", "<p>x</p>"), CONTAINER];
            files.extend(extra);
            let book = sent(&[odd, "a/x.xhtml"], &files).unwrap();
            let names: Vec<_> = (0..book.chapter_count())
                .filter_map(|chapter| book.chapter_name(chapter))
                .collect();
            assert_eq!(names, [odd, "a/x.xhtml"]);
            assert_eq!(book.info().language.as_deref(), Some("pt-BR"));
        }
        assert!(sent(&["missing.xhtml"], &[("a/x.xhtml", "<p>x</p>")]).is_none());
    }
}
