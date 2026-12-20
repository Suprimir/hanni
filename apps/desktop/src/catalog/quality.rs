//! Offline validation reports for generated and original books.
//!
//! `inspect` never writes, never touches the network and only reads the bytes
//! it is given. Structural problems become warnings so a conversion can still
//! be reviewed; only input that cannot be opened at all is an error.
mod epub;
mod fixed;
mod markup;
mod office;
mod text;

use super::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use unicode_normalization::UnicodeNormalization;

/// Maximum readable text kept for a before/after preview.
pub const SAMPLE_LIMIT: usize = 64 * 1024;
const MAX_WARNINGS: usize = 60;

/// Summary of one book file. For fixed-layout formats (PDF, CBZ, CBR)
/// `chapters` is the page count and CBZ `images` are its pages.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Report {
    pub size: u64,
    pub words: usize,
    pub chapters: usize,
    pub images: usize,
    pub title: String,
    pub warnings: Vec<String>,
    /// Readable extracted content, at most 64 KiB, for before/after previews.
    #[serde(skip)]
    pub sample: String,
}

impl Report {
    pub(crate) fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }
    /// Count a block of readable text and keep the first 64 KiB of it.
    pub(crate) fn add_text(&mut self, block: &str) {
        let block = block.trim();
        if block.is_empty() {
            return;
        }
        self.words += text::count_words(block);
        if self.sample.len() < SAMPLE_LIMIT {
            let room = SAMPLE_LIMIT - self.sample.len();
            let mut end = block.len().min(room);
            while !block.is_char_boundary(end) {
                end -= 1;
            }
            self.sample.push_str(&block[..end]);
            if self.sample.len() + 2 <= SAMPLE_LIMIT {
                self.sample.push_str("\n\n");
            }
        }
    }
    fn finish(&mut self) {
        self.title = self.title.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut seen = HashSet::new();
        self.warnings.retain(|w| seen.insert(w.clone()));
        if self.warnings.len() > MAX_WARNINGS {
            let more = self.warnings.len() - MAX_WARNINGS;
            self.warnings.truncate(MAX_WARNINGS);
            self.warnings
                .push(format!("{more} more warnings were omitted."));
        }
        let mut end = self.sample.len().min(SAMPLE_LIMIT);
        while !self.sample.is_char_boundary(end) {
            end -= 1;
        }
        self.sample.truncate(end);
    }
}

/// Error shown when this format cannot be opened at all.
fn unreadable(format: &str) -> Error {
    match format {
        "epub" | "kepub" | "kepub.epub" => Error::Reader,
        "mobi" | "azw3" | "azw" => Error::Mobipocket,
        "fb2" | "fb2.zip" => Error::Literature,
        "docx" | "rtf" | "html" | "htm" => Error::Document,
        "txt" => Error::Text,
        "pdf" => Error::Pdf,
        _ => Error::Comic,
    }
}

fn limit(format: &str) -> usize {
    match format {
        "txt" => 8 << 20,
        "html" | "htm" => 16 << 20,
        "cbz" => super::fixed::MAX_CBZ as usize,
        "pdf" | "cbr" => super::fixed::MAX as usize,
        _ => 64 << 20,
    }
}

/// Validate `data` as `format` (lowercase extension, e.g. `"epub"`,
/// `"fb2.zip"`). Unsupported formats and unreadable containers are errors;
/// everything else is reported in `Report::warnings`.
pub fn inspect(data: &[u8], format: &str) -> Result<Report> {
    let format = format.trim().trim_start_matches('.').to_ascii_lowercase();
    let format = format.as_str();
    if !matches!(
        format,
        "epub"
            | "kepub"
            | "kepub.epub"
            | "mobi"
            | "azw3"
            | "azw"
            | "docx"
            | "fb2"
            | "fb2.zip"
            | "rtf"
            | "txt"
            | "html"
            | "htm"
            | "pdf"
            | "cbz"
            | "cbr"
    ) {
        return Err(Error::UnsupportedExport);
    }
    if data.is_empty() || data.len() > limit(format) {
        return Err(unreadable(format));
    }
    let mut report = match format {
        "epub" => epub::inspect(data, epub::Kind::Epub)?,
        "kepub" | "kepub.epub" => epub::inspect(data, epub::Kind::Kepub)?,
        "mobi" | "azw3" | "azw" => epub::kindle(data)?,
        "docx" => office::docx(data)?,
        "fb2" | "fb2.zip" => office::fb2(data, format == "fb2.zip")?,
        "rtf" => office::rtf(data)?,
        "txt" => text::txt(data),
        "html" | "htm" => markup::html(data)?,
        "pdf" => fixed::pdf(data)?,
        "cbz" => fixed::cbz(data)?,
        _ => fixed::cbr(data)?,
    };
    report.size = data.len() as u64;
    report.finish();
    Ok(report)
}

fn words_of(text: &str) -> HashSet<String> {
    text.nfc()
        .collect::<String>()
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4)
        .map(str::to_owned)
        .collect()
}

/// Add warnings to `after` for content that `before` had and it lost.
pub fn compare(before: &Report, after: &mut Report) {
    let mut found = Vec::new();
    if before.words > 0 && after.words == 0 {
        if after.chapters > 0 || after.images > 0 {
            found.push(format!(
                "Text could not be verified in the new file; the original has {} words.",
                before.words
            ));
        } else {
            found.push(format!(
                "No readable text was found in the new file; the original has {} words.",
                before.words
            ));
        }
    } else if before.words >= 50 && after.words < before.words * 9 / 10 {
        let lost = before.words - after.words;
        found.push(format!(
            "About {lost} words ({}%) are missing after conversion: {} before, {} after.",
            lost * 100 / before.words,
            before.words,
            after.words
        ));
    } else if before.words >= 50 && after.words > before.words * 3 / 2 {
        found.push(format!(
            "The new file has much more text than the original: {} words before, {} after. Some content may be duplicated.",
            before.words, after.words
        ));
    }
    if before.chapters > 0 && after.chapters < before.chapters {
        if after.chapters == 0 {
            found.push(format!(
                "No chapters were found in the new file; the original has {}.",
                before.chapters
            ));
        } else {
            found.push(format!(
                "Fewer chapters or sections: {} before, {} after.",
                before.chapters, after.chapters
            ));
        }
    }
    if before.images > after.images {
        if after.images == 0 {
            found.push(format!(
                "All {} images are missing from the new file.",
                before.images
            ));
        } else {
            found.push(format!(
                "{} of {} images are missing from the new file.",
                before.images - after.images,
                before.images
            ));
        }
    }
    let (old, new) = (before.title.trim(), after.title.trim());
    if !old.is_empty() && new.is_empty() {
        found.push(format!("The title \"{old}\" was lost."));
    } else if !old.is_empty() && old.to_lowercase() != new.to_lowercase() {
        found.push(format!("The title changed from \"{old}\" to \"{new}\"."));
    }
    if before.sample.len() >= 200 && after.sample.len() >= 100 && before.sample != after.sample {
        let (a, b) = (words_of(&before.sample), words_of(&after.sample));
        let missing = a.iter().filter(|w| !b.contains(*w)).count();
        if a.len() >= 20 && missing * 5 > a.len() {
            found.push(format!(
                "{}% of the distinct words in the preview are missing or changed. Check the text for lost or re-encoded characters.",
                missing * 100 / a.len()
            ));
        }
    }
    if before.size > 0 && after.size > before.size.saturating_mul(10) && after.size > (8 << 20) {
        found.push(format!(
            "The new file is much larger than the original ({} bytes against {}).",
            after.size, before.size
        ));
    }
    for message in found {
        if !after.warnings.contains(&message) {
            after.warnings.push(message);
        }
    }
}
