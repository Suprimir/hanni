//! MOBI and KF8 use the shared EPUB layout after an in-memory decode.
//! Only an explicit conversion publishes a second managed asset.
use super::{
    Catalog, Error, Result,
    conversion::{Preview, check},
    storage::preflight,
};
use serde::Deserialize;
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const MAX: u64 = 64 << 20;

#[derive(Deserialize)]
struct Metadata {
    title: String,
    author: Option<String>,
    pages: usize,
    sample: String,
}

pub fn supported(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mobi") || e.eq_ignore_ascii_case("azw3"))
}

fn decode(bytes: &[u8], action: &str, limit: u64) -> Result<Vec<u8>> {
    let exe = std::env::current_exe()?;
    let binary = format!("hanni-kindle-book{}", std::env::consts::EXE_SUFFIX);
    let mut dir = exe.parent().ok_or(Error::Decoder)?;
    if dir.ends_with("deps") && !dir.join(&binary).is_file() {
        dir = dir.parent().ok_or(Error::Decoder)?;
    }
    let mut child = Command::new(dir.join(&binary))
        .arg(action)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::Decoder)?;
    let mut result = Vec::new();
    let transfer = (|| -> std::io::Result<()> {
        child.stdin.take().unwrap().write_all(bytes)?;
        child
            .stdout
            .take()
            .unwrap()
            .take(limit + 1)
            .read_to_end(&mut result)?;
        Ok(())
    })();
    if transfer.is_err() || result.len() as u64 > limit {
        let _ = child.kill();
    }
    if !child.wait()?.success()
        || transfer.is_err()
        || result.is_empty()
        || result.len() as u64 > limit
    {
        return Err(Error::Mobipocket);
    }
    Ok(result)
}
fn read(input: &mut File) -> Result<Vec<u8>> {
    if input.metadata()?.len() > MAX {
        return Err(Error::Mobipocket);
    }
    let mut data = Vec::new();
    input.take(MAX + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX {
        return Err(Error::Mobipocket);
    }
    Ok(data)
}
fn metadata(data: &[u8]) -> Result<Metadata> {
    serde_json::from_slice(&decode(data, "info", 1 << 20)?).map_err(|_| Error::Mobipocket)
}
pub(super) fn preview(file: &mut File, source: &Path) -> Result<hanni_core::Preview> {
    let info = metadata(&read(file)?)?;
    let mut title = info.title.trim().to_owned();
    if title.is_empty() {
        title = source
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .trim()
            .to_owned();
    }
    Ok(hanni_core::Preview {
        title,
        author: info.author.filter(|a| !a.trim().is_empty()),
    })
}
pub fn cover(path: &Path) -> Result<Vec<u8>> {
    decode(&read(&mut File::open(path)?)?, "cover", 16 << 20)
}
impl Catalog {
    fn kindle_epub(&self, id: &str, asset: Option<&str>) -> Result<(Vec<u8>, String)> {
        let (original, hash) = self.verified_binary(id, asset, MAX, Error::Mobipocket)?;
        Ok((decode(&original, "epub", MAX)?, hash))
    }
    pub(super) fn kindle_reader(
        &self,
        id: &str,
        asset: Option<&str>,
    ) -> Result<(boko::Book, String)> {
        let (epub, hash) = self.kindle_epub(id, asset)?;
        Ok((
            super::azw3::parse_epub(&epub).map_err(|_| Error::Mobipocket)?,
            hash,
        ))
    }
    pub(super) fn preview_kindle_epub(&self, id: &str) -> Result<Preview> {
        let (data, _) = self.verified_binary(id, None, MAX, Error::Mobipocket)?;
        let meta = metadata(&data)?;
        Ok(Preview {
            azw3: false,
            structured_source: true,
            chapters: meta.pages,
            first_heading: None,
            sample: meta.sample,
        })
    }
    pub(super) fn convert_kindle_epub(&mut self, id: &str, cancel: &AtomicBool) -> Result<String> {
        let path = self.conversion_path(id, "epub")?;
        let (data, hash) = self.kindle_epub(id, None)?;
        check(cancel)?;
        let book = super::azw3::parse_epub(&data).map_err(|_| Error::Mobipocket)?;
        for section in book.spine() {
            check(cancel)?;
            book.load_chapter(section.id)
                .map_err(|_| Error::Mobipocket)?;
        }
        preflight(&self.books, &path, data.len() as u64)?;
        let mut tmp = NamedTempFile::new_in(&self.books)?;
        tmp.write_all(&data)?;
        let info = serde_json::json!({"converter":"boko","version":"0.6.0","source_sha256":hash,
            "format":"EPUB","source_format":self.asset_path(id)?.extension().and_then(|s|s.to_str()),
            "sections":book.spine().len(),"cover":book.metadata().cover_image.is_some()});
        self.publish_conversion(id, Uuid::new_v4().to_string(), path, tmp, info, cancel)
    }
}
