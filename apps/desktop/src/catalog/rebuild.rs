//! Rebuild books: raw text to EPUB 3, or EPUB to EPUB with optional cleanup
//! and a rebuilt table of contents. Everything is local, bounded and
//! cancellable; no entry point reads or writes a path.
//!
//! # Options
//!
//! Both functions take a JSON object. Unknown keys are ignored, wrong types
//! fail with [`Error::Invalid`]. Defaults preserve the input.
//!
//! * `title`, `author`, `language` (BCP 47 such as `es` or `pt-BR`),
//!   `identifier`, `modified` (UTC `YYYY-MM-DDThh:mm:ssZ`): package metadata.
//! * `encoding`: text only. `auto` (default) or any WHATWG label.
//! * `cleanup` (bool, default false): turns on the toggles below, each of
//!   which can also be set on its own: `normalize` (`nfc`, `nfkc`, `none`),
//!   `dehyphenate`, `remove_headers`, `remove_numbers`, `reflow`, `collapse_spaces`
//!   (the last two apply to text only).
//! * `quotes`: `keep` (default), `smart` or `straight`.
//! * `find`, `replace`, `regex`, `ignore_case` and `rules` (array of the same
//!   objects, at most 64): applied per paragraph or text node, never across
//!   them. Patterns that match the empty string are rejected.
//! * `keep_lines`: keep line breaks inside a paragraph (text only).
//! * `headings` (text: detect headings, default true; EPUB: rebuild the
//!   contents, default false unless `chapters` is given), `flat` (title-only
//!   contents), `hierarchy` (nest by level, default true), `detect` (also
//!   promote heading-like paragraphs, default true), `caps_headings`
//!   (short all-capitals lines are headings, default false).
//! * `split_level` (1-6, default 2) and `max_file_bytes` (16 KiB-8 MiB, default
//!   384 KiB): how raw text is cut into XHTML files.
//! * `chapters`: manual edits, an array of `{op, at|text, title?, level?}`.
//!   `op` is `add`, `remove`, `rename`, `level`, `split`, `join` or `delete`
//!   (the last three only for text). `at` is the 0-based paragraph index (text) or
//!   chapter index (EPUB) shown by the report; `text` matches whole
//!   paragraph text. All indexes refer to the list before any edit applies.
//!
//! # Limits
//!
//! Text 8 MiB; EPUB 64 MiB, 256 MiB unpacked, 10,000 entries, 32 MiB per
//! XHTML file, 10,000 headings; output 72 MiB.

mod archive;
mod chapters;
mod clean;
mod encoding;
mod epub;
mod opf;
mod options;
mod outline;
mod package;
mod paths;
mod text;
mod xhtml;

use super::{Error, Result};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

const TEXT_LIMIT: usize = 8 << 20;
const EPUB_LIMIT: usize = 64 << 20;
const UNPACKED_LIMIT: u64 = 256 << 20;
const ENTRY_LIMIT: usize = 10_000;
const HEADING_LIMIT: usize = 10_000;
const OUTPUT_LIMIT: usize = 72 << 20;

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Raw text of any common encoding to a new EPUB 3.
pub fn text(data: &[u8], options: &Value, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let o = options::Options::parse(options)?;
    package::write(&text::build(data, &o, cancel)?, &o, cancel)
}

/// An EPUB to an EPUB. Only what the options ask for changes; unchanged
/// archive entries are copied byte for byte.
pub fn apply(data: &[u8], options: &Value, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let o = options::Options::parse(options)?;
    Ok(epub::run(data, &o, cancel, true)?.bytes)
}

/// What [`text`] would do, without building the EPUB: detected chapters with
/// the paragraph index to use in `chapters`, files and removals.
pub fn text_report(data: &[u8], options: &Value, cancel: &AtomicBool) -> Result<Value> {
    let o = options::Options::parse(options)?;
    let model = text::build(data, &o, cancel)?;
    Ok(describe(&model, &o))
}

pub(super) fn build_text(
    data: &[u8],
    options: &Value,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, Value)> {
    let o = options::Options::parse(options)?;
    let model = text::build(data, &o, cancel)?;
    Ok((package::write(&model, &o, cancel)?, describe(&model, &o)))
}

pub(super) fn edit_epub(
    data: &[u8],
    options: &Value,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, Value)> {
    let o = options::Options::parse(options)?;
    let result = epub::run(data, &o, cancel, true)?;
    Ok((result.bytes, result.report))
}

fn describe(model: &text::Model, o: &options::Options) -> Value {
    let files = package::layout(model, o);
    json!({
        "encoding": model.encoding,
        "paragraphs": model.paras.len(),
        "files": files.len(),
        "removed": { "headers": model.removed.headers, "numbers": model.removed.numbers },
        "dehyphenated": model.dehyphenated,
        "replaced": model.replaced,
        "chapters": package::entries(model, &files).iter().map(|e| json!({
            "at": e.at, "level": e.level, "title": e.label, "file": e.file,
        })).collect::<Vec<_>>(),
    })
}

/// What [`apply`] would do: chapters (with the index to use in `chapters`),
/// changed entries and removals.
pub fn apply_report(data: &[u8], options: &Value, cancel: &AtomicBool) -> Result<Value> {
    let o = options::Options::parse(options)?;
    Ok(epub::run(data, &o, cancel, false)?.report)
}
