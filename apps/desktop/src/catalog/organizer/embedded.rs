//! Read only bounded, local metadata. Malformed optional fields never block an import.
use super::{Catalog, Details, Patch, Plan, Result, Snapshot, problem};
use crate::catalog::{fiction, literature};
use std::{
    io::{Cursor, Read},
    path::Path,
};
use zip::ZipArchive;

fn entry(zip: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<String> {
    let part = zip.by_name(name).ok()?;
    if part.size() > 2 << 20 || part.is_symlink() || part.enclosed_name().is_none() {
        return None;
    }
    let mut xml = String::new();
    part.take((2 << 20) + 1).read_to_string(&mut xml).ok()?;
    (xml.len() <= 2 << 20).then_some(xml)
}
fn tree(xml: &str) -> Option<roxmltree::Document<'_>> {
    roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 80000,
            ..Default::default()
        },
    )
    .ok()
}
fn xml(data: Vec<u8>, path: &Path) -> Option<String> {
    if literature::fiction(path) {
        let bytes = literature::xml(data, path).ok()?;
        return Some(fiction::decode(&bytes).ok()?.into_owned());
    }
    let mut zip = ZipArchive::new(Cursor::new(data.as_slice())).ok()?;
    if zip.len() > 10000 {
        return None;
    }
    match path.extension()?.to_str()? {
        "docx" => entry(&mut zip, "docProps/core.xml"),
        "cbz" => entry(&mut zip, "ComicInfo.xml"),
        "epub" | "kepub" => {
            let container = entry(&mut zip, "META-INF/container.xml")?;
            let parsed = tree(&container)?;
            let path = parsed
                .descendants()
                .find(|n| n.has_tag_name("rootfile"))?
                .attribute("full-path")?;
            entry(&mut zip, path)
        }
        _ => None,
    }
}
fn extract(data: Vec<u8>, path: &Path) -> Option<Details> {
    let source = xml(data, path)?;
    let doc = tree(&source)?;
    let root = match doc.root_element().tag_name().name() {
        "package" => doc
            .root_element()
            .children()
            .find(|n| n.has_tag_name("metadata"))?,
        "FictionBook" => doc
            .root_element()
            .children()
            .find(|n| n.has_tag_name("description"))?,
        "ComicInfo" | "coreProperties" => doc.root_element(),
        _ => return None,
    };
    let mut details = Details::default();
    for node in root
        .descendants()
        .filter(|n| n.is_element() && *n != root)
        .take(3000)
    {
        let text = node.text().unwrap_or_default().trim();
        let (field, value) = match node.tag_name().name() {
            "language" | "lang" | "LanguageISO" => ("language", text),
            "publisher" | "Publisher" => ("publisher", text),
            "Series" => ("series", text),
            "Number" => ("volume", text),
            "sequence" => {
                if let Some(v) = node.attribute("number") {
                    let _ = details.set("volume", v);
                }
                ("series", node.attribute("name").unwrap_or_default())
            }
            "identifier" | "isbn" | "GTIN" if details.isbn.is_empty() => ("isbn", text),
            "description" | "Summary" | "annotation" => {
                let body = node
                    .descendants()
                    .filter(|n| n.is_text())
                    .filter_map(|n| n.text())
                    .take(200)
                    .collect::<Vec<_>>()
                    .join(" ");
                if body.len() <= 20000 && !body.trim().is_empty() {
                    details.description = body.split_whitespace().collect::<Vec<_>>().join(" ");
                }
                continue;
            }
            "date" | "year" | "Year" | "created" if details.year.is_empty() => (
                "year",
                node.attribute("value")
                    .unwrap_or(text)
                    .get(..4)
                    .unwrap_or_default(),
            ),
            "subject" | "genre" | "Genre" | "Tags" | "keywords" if details.tags.len() < 100 => {
                ("add_tags", text)
            }
            "meta" => match node
                .attribute("name")
                .or_else(|| node.attribute("property"))
            {
                Some("calibre:series" | "belongs-to-collection") => {
                    ("series", node.attribute("content").unwrap_or(text))
                }
                Some("calibre:series_index" | "group-position") => {
                    ("volume", node.attribute("content").unwrap_or(text))
                }
                _ => continue,
            },
            _ => continue,
        };
        let v = value.trim();
        if !v.is_empty() && v.len() <= 300 && !v.chars().any(char::is_control) {
            let mut next = details.clone();
            if next.set(field, v).is_ok() {
                details = next
            }
        }
    }
    if details.series.is_empty() {
        details.volume.clear()
    }
    Some(details)
}
impl crate::catalog::LibraryBook {
    /// Whether its original file may carry details that Hanni can read.
    pub fn carries_details(&self) -> bool {
        let path = format!("book.{}", self.format);
        supported(Path::new(&path)) && self.source_size <= 64 << 20
    }
}
fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|v| v.to_str())
        .is_some_and(|s| matches!(s, "epub" | "kepub" | "docx" | "cbz" | "fb2" | "zip"))
}
pub(in crate::catalog) fn initial(path: &Path) -> Option<Details> {
    let meta = path.symlink_metadata().ok()?;
    if !supported(path) || !meta.is_file() || meta.len() > 64 << 20 {
        return None;
    }
    let mut data = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take((64 << 20) + 1)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() > 64 << 20 {
        return None;
    }
    extract(data, path)
}
impl Catalog {
    /// Offer missing fields only. Explicit edits and existing local values always win.
    pub fn plan_enrichment(&self, ids: &[String]) -> Result<Plan> {
        self.scan_metadata(ids, |_| true)
    }

    /// Report completed files between reads. Cancelling drops every suggestion.
    pub fn scan_metadata(
        &self,
        ids: &[String],
        mut progress: impl FnMut(usize) -> bool,
    ) -> Result<Plan> {
        let mut items = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            if !progress(i) {
                return Err(super::Error::Cancelled);
            }
            let path = self.asset_path(id)?;
            if !supported(&path) || self.expected(id, None)?.0 > 64 << 20 {
                continue;
            }
            let (data, _) = self.verified_binary(id, None, 64 << 20, super::Error::Invalid)?;
            if let Some(extra) = extract(data, &path) {
                let old = Snapshot::load(&self.db, id)?.values();
                let patch: Patch = extra
                    .values()
                    .into_iter()
                    .filter(|(k, v)| {
                        !v.is_empty()
                            && old[k].is_empty()
                            && (k != "volume"
                                || old["series"].is_empty()
                                || extra.series == old["series"])
                    })
                    .collect();
                if !patch.is_empty() {
                    items.push((id.clone(), patch))
                }
            }
        }
        if !progress(ids.len()) {
            return Err(super::Error::Cancelled);
        }
        if items.is_empty() {
            return Err(problem(
                "Nothing new inside your files. You can fill in the rest by hand.",
            ));
        }
        self.plan_edits(&items)
    }
}
