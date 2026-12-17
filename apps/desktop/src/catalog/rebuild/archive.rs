//! Bounded, local-only EPUB container access.
use super::{ENTRY_LIMIT, EPUB_LIMIT, Error, Result, UNPACKED_LIMIT};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
};
use zip::ZipArchive;

pub(super) struct Archive<'a> {
    pub zip: ZipArchive<Cursor<&'a [u8]>>,
    pub names: Vec<String>,
    index: HashMap<String, usize>,
}

fn safe(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && !name
            .trim_end_matches('/')
            .split('/')
            .any(|p| p == ".." || p == "." || p.is_empty())
}

impl<'a> Archive<'a> {
    pub(super) fn open(data: &'a [u8]) -> Result<Self> {
        if data.len() > EPUB_LIMIT {
            return Err(Error::KindleLimit);
        }
        let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|_| Error::Reader)?;
        if zip.len() > ENTRY_LIMIT {
            return Err(Error::KindleLimit);
        }
        let (mut names, mut index, mut total) = (Vec::new(), HashMap::new(), 0u64);
        for i in 0..zip.len() {
            let file = zip.by_index_raw(i).map_err(|_| Error::Reader)?;
            let name = file.name().map_err(|_| Error::Reader)?.into_owned();
            if file.encrypted() || !safe(&name) || index.insert(name.clone(), i).is_some() {
                return Err(Error::Reader);
            }
            total = total.saturating_add(file.size());
            names.push(name);
        }
        if total > UNPACKED_LIMIT {
            return Err(Error::KindleLimit);
        }
        let mut archive = Self { zip, names, index };
        if archive
            .read("mimetype", 256)
            .ok()
            .as_deref()
            .map(<[u8]>::trim_ascii)
            != Some(b"application/epub+zip")
        {
            return Err(Error::Reader);
        }
        // Reject DRM: only font obfuscation may appear in encryption.xml.
        if archive.has("META-INF/encryption.xml") {
            let xml = archive.read("META-INF/encryption.xml", 1 << 20)?;
            let text = String::from_utf8_lossy(&xml);
            let doc = roxmltree::Document::parse(&text).map_err(|_| Error::Reader)?;
            let drm = doc
                .descendants()
                .filter(|n| n.has_tag_name("EncryptionMethod"))
                .any(|n| {
                    !matches!(
                        n.attribute("Algorithm"),
                        Some(
                            "http://www.idpf.org/2008/embedding" | "http://ns.adobe.com/pdf/enc#RC"
                        )
                    )
                });
            if drm {
                return Err(Error::Reader);
            }
        }
        Ok(archive)
    }
    pub(super) fn has(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }
    pub(super) fn position(&self, name: &str) -> Option<usize> {
        self.index.get(name).copied()
    }
    /// Read one entry, failing if it inflates past `limit`.
    pub(super) fn read(&mut self, name: &str, limit: usize) -> Result<Vec<u8>> {
        let i = self.position(name).ok_or(Error::Reader)?;
        let file = self.zip.by_index(i).map_err(|_| Error::Reader)?;
        let mut out = Vec::new();
        file.take(limit as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|_| Error::Reader)?;
        if out.len() > limit {
            return Err(Error::KindleLimit);
        }
        Ok(out)
    }
    pub(super) fn text(&mut self, name: &str, limit: usize) -> Result<String> {
        String::from_utf8(self.read(name, limit)?).map_err(|_| Error::Reader)
    }
}
