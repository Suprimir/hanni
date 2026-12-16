//! Local prose conversion. The only publication point is a no-clobber rename.
use super::{Catalog, Error, Result, import::fingerprint, storage::preflight};
use crate::layout::key;
use rusqlite::params;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, Write},
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::NamedTempFile;
use uuid::Uuid;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

type Output = (String, std::path::PathBuf, NamedTempFile, serde_json::Value);
const LIMIT: u64 = 8 * 1024 * 1024;
pub const LANGUAGES: [(&str, &str); 6] = [
    ("en", "English"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
];

#[derive(Clone, Copy, Default)]
pub struct Settings {
    pub language: usize,
    pub keep_lines: bool,
    pub flat: bool,
}

fn legal(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\t') || (!c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'))
}

pub(super) fn read_text(file: &mut File) -> Result<String> {
    file.rewind()?;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(Error::Text);
    }
    let text = String::from_utf8(bytes).map_err(|_| Error::Text)?;
    if text.trim_start_matches('\u{feff}').trim().is_empty() || !text.chars().all(legal) {
        return Err(Error::Text);
    }
    Ok(text)
}

fn heading(line: &str) -> bool {
    let line = line.trim();
    if line.len() > 180 {
        return false;
    }
    let mut words = line.split_whitespace();
    let first = words.next().unwrap_or_default().to_lowercase();
    words.next().is_some()
        && matches!(
            first.as_str(),
            "chapter" | "capítulo" | "capitulo" | "chapitre" | "kapitel" | "capitolo" | "#" | "##"
        )
}

pub(super) fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(super) fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

pub struct Preview {
    pub azw3: bool,
    pub structured_source: bool,
    pub chapters: usize,
    pub sample: String,
    pub first_heading: Option<String>,
}

impl Preview {
    pub fn opening(&self, settings: Settings) -> String {
        let mut out = String::new();
        let mut paragraph = false;
        for line in self.sample.lines() {
            if line.trim().is_empty() {
                paragraph = false;
                continue;
            }
            let chapter = !settings.flat && heading(line);
            if !out.is_empty() {
                out.push_str(if !paragraph || chapter {
                    "\n\n"
                } else if settings.keep_lines {
                    "\n"
                } else {
                    " "
                });
            }
            out.push_str(line);
            paragraph = !chapter;
        }
        out
    }
}

impl Catalog {
    /// Return the exact verified UTF-8 bytes, including BOM and line endings.
    pub fn verified_text(&self, id: &str) -> Result<(String, String)> {
        let path = self.asset_path(id)?;
        if path.extension().is_none_or(|ext| ext != "txt") {
            return Err(Error::Invalid);
        }
        let text = read_text(&mut File::open(path)?)?;
        let hash = Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if self.expected(id, None)? != (text.len() as u64, hash.clone()) {
            return Err(Error::Damaged);
        }
        Ok((text, hash))
    }
    fn prose(&self, id: &str) -> Result<(String, String)> {
        let (text, hash) = self.verified_text(id)?;
        Ok((
            text.trim_start_matches('\u{feff}')
                .replace("\r\n", "\n")
                .replace('\r', "\n"),
            hash,
        ))
    }

    pub fn preview_conversion(&self, id: &str) -> Result<Preview> {
        if super::mobipocket::supported(&self.asset_path(id)?) {
            return self.preview_kindle_epub(id);
        } else if super::literature::format(&self.asset_path(id)?).is_some() {
            return self.preview_literature(id);
        }
        if self
            .asset_path(id)?
            .extension()
            .is_some_and(|e| e == "epub")
        {
            return self.preview_azw3(id);
        }
        let (text, _) = self.prose(id)?;
        let mut heads = text.lines().filter(|s| heading(s));
        let first_heading = heads.next().map(|s| s.trim().to_owned());
        Ok(Preview {
            azw3: false,
            structured_source: false,
            chapters: usize::from(first_heading.is_some()) + heads.count(),
            first_heading,
            sample: text.trim().chars().take(300).collect(),
        })
    }

    pub fn convert(&mut self, id: &str, settings: Settings, cancel: &AtomicBool) -> Result<String> {
        check(cancel)?;
        if super::mobipocket::supported(&self.asset_path(id)?) {
            return self.convert_kindle_epub(id, cancel);
        } else if super::literature::format(&self.asset_path(id)?).is_some() {
            return self.convert_literature(id, cancel);
        }
        if self
            .asset_path(id)?
            .extension()
            .is_some_and(|e| e == "epub")
        {
            return self.convert_azw3(id, cancel);
        }
        let (lang, _) = LANGUAGES.get(settings.language).ok_or(Error::Invalid)?;
        let (text, hash) = self.prose(id)?;
        let path = self.conversion_path(id, "epub")?;
        let (title, author, date): (String, Option<String>, String) = self.db.query_row(
            "SELECT title,(SELECT group_concat(display_name, ', ' ORDER BY position)
            FROM contribution JOIN contributor ON contributor.id=contributor_id WHERE book_id=?1 AND role='author'),
            strftime('%Y-%m-%dT%H:%M:%SZ','now') FROM book WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if !title
            .chars()
            .chain(author.as_deref().unwrap_or_default().chars())
            .all(legal)
        {
            return Err(Error::Invalid);
        }
        let asset = Uuid::new_v4().to_string();
        let info = serde_json::json!({
            "source_sha256":hash, "converter":"hanni-txt", "version":env!("CARGO_PKG_VERSION"),
            "language":lang, "keep_lines":settings.keep_lines, "detect_chapters":!settings.flat
        });
        let book = Publication {
            title: escape(&title),
            author: author.map(|v| escape(&v)),
            lang,
            date,
            id: &asset,
        };
        preflight(&self.books, &path, 0)?;
        let mut tmp = NamedTempFile::new_in(&self.books)?;
        book.write(tmp.as_file_mut(), &text, settings, cancel)?;
        verify(&tmp, cancel)?;
        self.publish_conversion(id, asset, path, tmp, info, cancel)
    }
    pub(super) fn conversion_path(&self, id: &str, ext: &str) -> Result<std::path::PathBuf> {
        let mut source = self.asset_path(id)?;
        if source.extension().is_some_and(|e| e == "zip") {
            source.set_extension("");
        }
        let path = source.with_extension(ext);
        if path.try_exists()?
            || self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM asset WHERE book_id=?1 AND conversion IS NOT NULL AND format=?2)",
                params![id, ext],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(Error::Conflict);
        }
        Ok(path)
    }
    pub(super) fn publish_conversion(
        &mut self,
        id: &str,
        asset: String,
        path: std::path::PathBuf,
        tmp: NamedTempFile,
        info: serde_json::Value,
        cancel: &AtomicBool,
    ) -> Result<String> {
        self.publish_group(id, vec![(asset, path, tmp, info)], None, cancel)
    }

    /// Volumes belong to one operation: publish all or roll back every file.
    pub(super) fn publish_group(
        &mut self,
        id: &str,
        files: Vec<Output>,
        job: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<String> {
        let first = files.first().ok_or(Error::Invalid)?.0.clone();
        let tx = self.db.transaction()?;
        let mut written = Vec::new();
        let result = (|| -> Result<()> {
            for (asset, path, mut tmp, info) in files {
                check(cancel)?;
                let name = path
                    .file_name()
                    .and_then(|v| v.to_str())
                    .ok_or(Error::Invalid)?;
                let format = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .ok_or(Error::Invalid)?;
                tmp.as_file().sync_all()?;
                let (size, digest) = fingerprint(tmp.as_file_mut())?;
                preflight(&self.books, &path, 0)?;
                tx.execute("INSERT INTO asset(id,book_id,filename,filename_key,format,size_bytes,sha256,conversion)
                    VALUES(?1,?2,?3,?4,?8,?5,?6,?7)",params![asset,id,name,key(name),size,digest,info.to_string(),format])?;
                tx.execute("INSERT INTO catalog_meta(key,value) VALUES(?1,json_object('book',?2,'format',?3,'time',unixepoch(),'hash',?4,'source',?5))",
                    params![format!("conversion:{asset}"),id,format,digest,info["source_sha256"].as_str()])?;
                tmp.persist_noclobber(&path).map_err(|e| e.error)?;
                written.push(path);
            }
            tx.execute(
                "UPDATE book SET sidecar_stale=1,updated_at=unixepoch() WHERE id=?1",
                [id],
            )?;
            // A restart must never create a second copy of a committed job.
            if let Some(job)=job && tx.execute("UPDATE queue_job SET state='done',message=?1 WHERE id=?2 AND book=?3 AND state='running'",params![first,job,id])?!=1{
                return Err(Error::Cancelled)
            }
            check(cancel)?;
            tx.commit()?;
            Ok(())
        })();
        if let Err(error) = result {
            for path in written {
                std::fs::remove_file(path)?;
            }
            return Err(error);
        }
        self.refresh(id)?;
        Ok(first)
    }
}

// Reopen the finished archive using the independent import reader, then
// decompress both XHTML entries to EOF so that ZIP checks their CRCs.
fn verify(tmp: &NamedTempFile, cancel: &AtomicBool) -> Result<()> {
    check(cancel)?;
    let mut file = tmp.reopen()?;
    use hanni_core::MetadataReader;
    crate::metadata_reader()
        .read(&mut file)
        .map_err(Error::Preview)?;
    file.rewind()?;
    let mut archive = zip::ZipArchive::new(file)?;
    for name in ["nav.xhtml", "text.xhtml"] {
        let mut entry = archive.by_name(name)?;
        let mut buf = [0; 65536];
        while entry.read(&mut buf)? != 0 {
            check(cancel)?
        }
    }
    Ok(())
}

struct Publication<'a> {
    title: String,
    author: Option<String>,
    lang: &'a str,
    date: String,
    id: &'a str,
}

impl Publication<'_> {
    fn write(
        &self,
        file: &mut File,
        text: &str,
        settings: Settings,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let Self {
            title,
            author,
            lang,
            date,
            id,
        } = self;
        let mut zip = ZipWriter::new(std::io::BufWriter::new(file));
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file("mimetype", opts)?;
        zip.write_all(b"application/epub+zip")?;
        let opts = opts.compression_method(CompressionMethod::Deflated);
        zip.start_file("META-INF/container.xml", opts)?;
        zip.write_all(br#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#)?;
        zip.start_file("book.opf", opts)?;
        let creator = author
            .as_ref()
            .map(|v| format!("<dc:creator>{v}</dc:creator>"))
            .unwrap_or_default();
        write!(
            zip,
            r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" xml:lang="{lang}" unique-identifier="uid">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
<dc:identifier id="uid">urn:uuid:{id}</dc:identifier><dc:title>{title}</dc:title>{creator}
<dc:language>{lang}</dc:language><meta property="dcterms:modified">{date}</meta>
<meta property="schema:accessMode">textual</meta><meta property="schema:accessModeSufficient">textual</meta>
<meta property="schema:accessibilityFeature">tableOfContents</meta>
<meta property="schema:accessibilityFeature">structuralNavigation</meta>
<meta property="schema:accessibilityHazard">none</meta>
<meta property="schema:accessibilitySummary">Reflowable plain text with a linked table of contents.</meta>
</metadata><manifest>
<item id="nav" properties="nav" href="nav.xhtml" media-type="application/xhtml+xml"/>
<item id="body" href="text.xhtml" media-type="application/xhtml+xml"/>
</manifest><spine><itemref idref="body"/></spine></package>"#
        )?;
        let html = format!(
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" lang="{lang}" xml:lang="{lang}">"#
        );
        zip.start_file("text.xhtml", opts)?;
        write!(
            zip,
            r#"{html}<head><title>{title}</title><style>body {{overflow-wrap:anywhere}} p {{white-space:pre-wrap}}</style></head><body><main><h1 id="start">{title}</h1>"#
        )?;
        let mut links = format!(r#"<li><a href="text.xhtml#start">{title}</a></li>"#);
        let mut paragraph = false;
        let mut count = 0;
        for line in text.lines() {
            check(cancel)?;
            let chapter = !settings.flat && heading(line);
            if chapter || line.trim().is_empty() {
                if paragraph {
                    zip.write_all(b"</p>")?;
                    paragraph = false
                }
                if chapter {
                    count += 1;
                    if count > 10000 {
                        return Err(Error::TooManyHeadings);
                    }
                    let label = escape(line.trim());
                    write!(zip, r#"<h2 id="c{count}">{label}</h2>"#)?;
                    links.push_str(&format!(
                        r#"<li><a href="text.xhtml#c{count}">{label}</a></li>"#
                    ));
                }
            } else {
                if !paragraph {
                    zip.write_all(b"<p>")?;
                    paragraph = true
                } else if settings.keep_lines {
                    zip.write_all(b"<br/>")?
                } else {
                    zip.write_all(b" ")?
                }
                zip.write_all(escape(line).as_bytes())?;
            }
        }
        if paragraph {
            zip.write_all(b"</p>")?
        }
        zip.write_all(b"</main></body></html>")?;
        zip.start_file("nav.xhtml", opts)?;
        let contents = [
            "Contents", "Índice", "Sommaire", "Inhalt", "Indice", "Sumário",
        ][settings.language];
        write!(
            zip,
            r#"{html}<head><title>{contents}</title></head><body><nav epub:type="toc" role="doc-toc"><h1>{contents}</h1><ol>{links}</ol></nav></body></html>"#
        )?;
        zip.finish()?.flush()?;
        Ok(())
    }
}
