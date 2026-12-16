//! Read-only planning for a new managed book. This module never reserves paths.
use caseless::Caseless;
use hanni_core::Preview;
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

pub enum BookFormat {
    Txt,
    Epub,
    Pdf,
    Cbz,
    Cbr,
    Mobi,
    Azw3,
    FictionBook,
    FictionZip,
    Kepub,
    Html,
    Htm,
    Rtf,
    Docx,
}

impl BookFormat {
    pub(crate) fn extension(&self) -> &'static str {
        match self {
            Self::Txt => "txt",
            Self::Epub => "epub",
            Self::Pdf => "pdf",
            Self::Cbz => "cbz",
            Self::Cbr => "cbr",
            Self::Mobi => "mobi",
            Self::Azw3 => "azw3",
            Self::FictionBook => "fb2",
            Self::FictionZip => "fb2.zip",
            Self::Kepub => "kepub",
            Self::Html => "html",
            Self::Htm => "htm",
            Self::Rtf => "rtf",
            Self::Docx => "docx",
        }
    }
}

struct Asset {
    id: Uuid,
    filename: String,
    format: BookFormat,
}

/// Names are assigned once; editing catalog fields must not relocate assets.
pub struct ManagedLayout {
    id: Uuid,
    book: Preview,
    folder: String,
    files: Vec<Asset>,
}

impl ManagedLayout {
    /// Plan a new record in an empty destination. IDs belong to this plan only.
    pub fn new(book: Preview) -> Self {
        let id = Uuid::new_v4();
        let folder = folder_name(&book, id, 12);
        Self {
            id,
            book,
            folder,
            files: Vec::new(),
        }
    }

    pub(crate) fn id(&self) -> Uuid {
        self.id
    }

    pub(crate) fn first_asset_id(&self) -> Option<Uuid> {
        self.files.first().map(|asset| asset.id)
    }

    pub(crate) fn preview(&self) -> &Preview {
        &self.book
    }

    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// Extend a conflicting folder prefix. A full match requires manual review.
    /// The importer must still reserve the chosen directory exclusively.
    pub fn avoid_folder_conflicts(&mut self, occupied: &[&str]) -> bool {
        for length in [12, 16, 32] {
            let candidate = folder_name(&self.book, self.id, length);
            if !occupied.iter().any(|name| equivalent(&candidate, name)) {
                self.folder = candidate;
                return true;
            }
        }
        false
    }

    /// Plan a distinct asset after duplicate detection. Use a label only when
    /// known (e.g. "Illustrated"), never infer an edition from a collision.
    pub fn add_file(&mut self, format: BookFormat, label: Option<&str>) -> &str {
        let ext = format.extension();
        let title = &self.book.title;
        // A missing embedded title falls back to the original filename.
        let stem = title
            .rsplit_once('.')
            .filter(|(_, suffix)| suffix.eq_ignore_ascii_case(ext))
            .map_or(title.as_str(), |(base, _)| base);
        let mut base = portable(stem, 64);
        if let Some(label) = label.filter(|s| !s.trim().is_empty()) {
            base.push_str(&format!(" ({})", portable(label, 24)));
        }
        let mut filename = format!("{base}.{ext}");
        let mut n = 2;
        while self
            .files
            .iter()
            .any(|file| equivalent(&filename, &file.filename))
        {
            filename = format!("{base} ({n}).{ext}");
            n += 1;
        }
        self.files.push(Asset {
            id: Uuid::new_v4(),
            filename,
            format,
        });
        &self.files.last().unwrap().filename
    }

    /// Draft recovery data for metadata.json, with filenames relative to this folder.
    pub fn metadata_json(&self) -> Value {
        let files: Vec<_> = self
            .files
            .iter()
            .map(|file| {
                json!({
                    "asset_id": file.id.to_string(),
                    "filename": file.filename,
                    "format": file.format.extension(),
                })
            })
            .collect();
        json!({
            "schema_version": 1,
            "book_id": self.id.to_string(),
            "title": self.book.title,
            "author": self.book.author,
            "files": files,
        })
    }
}

fn folder_name(book: &Preview, id: Uuid, length: usize) -> String {
    let mut title = book.title.clone();
    if let Some(author) = &book.author {
        title.push_str(" - ");
        title.push_str(author);
    }
    let hex = id.simple().to_string();
    format!("{} [{}]", portable(&title, 96), &hex[..length])
}

/// Version 1 comparison key shared by the planner and the catalog.
pub fn key(value: &str) -> String {
    value.nfd().default_case_fold().nfd().collect()
}

fn equivalent(a: &str, b: &str) -> bool {
    key(a) == key(b)
}

pub(crate) fn portable(value: &str, budget: usize) -> String {
    let mut name = String::new();
    for c in value.nfc() {
        match c {
            ':' | '/' | '\\' | '|' => name.push_str(" - "),
            '<' | '>' | '"' | '?' | '*' => {}
            c if c.is_control() => name.push(' '),
            _ => name.push(c),
        }
    }
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_matches([' ', '.']);
    let name = name[..name.floor_char_boundary(budget)].trim_end_matches([' ', '.']);
    if name.is_empty() {
        return "Untitled".into();
    }
    // Windows reserves device names even when followed by an extension.
    let first = name
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    let numbered = first
        .strip_prefix("COM")
        .or_else(|| first.strip_prefix("LPT"));
    if matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || numbered.is_some_and(|n| n.chars().count() == 1 && "123456789¹²³".contains(n))
    {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(title: &str) -> ManagedLayout {
        ManagedLayout::new(Preview {
            title: title.into(),
            author: None,
        })
    }

    #[test]
    fn only_the_folder_exposes_a_short_id() {
        let mut layout = plan("Foundation");
        assert_eq!(layout.add_file(BookFormat::Epub, None), "Foundation.epub");
        assert_eq!(layout.add_file(BookFormat::Pdf, None), "Foundation.pdf");
        assert_eq!(
            layout.add_file(BookFormat::Epub, None),
            "Foundation (2).epub"
        );
        let data = layout.metadata_json();
        let book = Uuid::parse_str(data["book_id"].as_str().unwrap()).unwrap();
        assert_eq!(
            layout.folder(),
            format!("Foundation [{}]", &book.simple().to_string()[..12])
        );
        assert_ne!(data["files"][0]["asset_id"], data["files"][2]["asset_id"]);
        assert_eq!(data["files"][2]["filename"], "Foundation (2).epub");
    }

    #[test]
    fn portable_names_preserve_metadata_and_avoid_equivalent_labels() {
        let title = "Cafe\u{301}: 東京?";
        let mut layout = plan(title);
        assert_eq!(
            layout.add_file(BookFormat::Epub, Some("Proof")),
            "Café - 東京 (Proof).epub"
        );
        assert_eq!(
            layout.add_file(BookFormat::Epub, Some("proof")),
            "Café - 東京 (proof) (2).epub"
        );
        assert_eq!(layout.metadata_json()["title"], title);
        assert_eq!(
            plan("NUL.txt").add_file(BookFormat::Pdf, None),
            "_NUL.txt.pdf"
        );
        assert_eq!(
            plan("Book.EPUB").add_file(BookFormat::Epub, None),
            "Book.epub"
        );
        assert_eq!(plan("...").add_file(BookFormat::Pdf, None), "Untitled.pdf");
        assert!(!plan("../A\\B").folder().contains(['/', '\\']));
        assert!(
            plan(&"東".repeat(100))
                .add_file(BookFormat::Epub, None)
                .len()
                <= 69
        );
    }

    #[test]
    fn occupied_folders_extend_the_prefix_or_stop_without_reassigning_ids() {
        let mut layout = plan("Dune");
        let id = layout.id;
        let short = layout.folder().to_lowercase();
        assert!(layout.avoid_folder_conflicts(&[&short]));
        let medium = layout.folder().to_owned();
        assert_eq!(medium.len(), short.len() + 4);
        assert!(layout.avoid_folder_conflicts(&[&short, &medium]));
        let full = layout.folder().to_owned();
        assert!(!layout.avoid_folder_conflicts(&[&short, &medium, &full]));
        assert_eq!(id, layout.id);
    }
}
