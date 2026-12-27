//! End-to-end conversion planning and publication.
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Request {
    pub book: String,
    pub source: Option<String>,
    pub target: String,
    pub options: serde_json::Value,
}
use super::{
    Catalog, Error, Result, azw3, conversion::check, decoder::Decoder, fiction, fixed, literature,
    plates, quality, rebuild, restyle, storage::preflight, writers,
};
use serde_json::{Value, json};
use std::{
    io::{Read, Seek, Write},
    sync::atomic::AtomicBool,
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const MAX: u64 = 64 << 20;

/// Suggested viewport, not a claim about the hardware generation.
/// Explicit settings always take precedence over the profile.
pub const PROFILES: &[(&str, &str, &str, u32, u32, bool)] = &[
    ("original", "Keep original styling", "epub", 0, 0, false),
    ("paperwhite", "Kindle Paperwhite", "azw3", 1236, 1648, true),
    ("kindle", "Kindle Basic", "azw3", 1072, 1448, true),
    ("scribe", "Kindle Scribe", "pdf", 1860, 2480, true),
    ("clara", "Kobo Clara", "kepub", 1072, 1448, true),
    ("libra", "Kobo Libra", "kepub", 1264, 1680, true),
    ("pocketbook", "PocketBook", "epub", 1072, 1448, true),
    ("android", "Android", "epub", 1080, 2400, false),
    ("ios", "iPhone / iPad", "epub", 1640, 2360, false),
    ("desktop", "Computer", "epub", 1920, 2560, false),
    ("print", "Print", "pdf", 2480, 3508, false),
    ("custom", "Custom", "epub", 0, 0, false),
];

/// Whether the conversion renders page images rather than rebuilding text.
pub fn page_output(from: &str, to: &str, fixed_epub: bool) -> bool {
    matches!(from, "cbz" | "cbr")
        || (from == "pdf" && (matches!(to, "cbz" | "pdf") || to == "epub" && fixed_epub))
}

pub fn targets(from: &str) -> Vec<&'static str> {
    let mut formats = match from {
        "cbz" | "cbr" => return vec!["cbz", "pdf", "epub", "azw3"],
        "epub" => vec!["azw3", "epub"],
        "pdf" => vec!["epub", "pdf", "cbz", "azw3"],
        "txt" | "fb2" | "fb2.zip" | "kepub" | "html" | "htm" | "rtf" | "docx" | "mobi" | "azw3" => {
            vec!["epub", "azw3"]
        }
        _ => return Vec::new(),
    };
    formats.extend(["txt", "html", "kepub", "docx", "fb2", "rtf", "mobi"]);
    if from != "pdf" && super::QT_HELPERS {
        formats.push("pdf")
    }
    formats
}

pub fn profile_options(settings: &Value) -> Result<Value> {
    let mut out = if settings.is_null() {
        json!({})
    } else {
        settings.clone()
    };
    let obj = out.as_object_mut().ok_or(Error::Invalid)?;
    if obj.get("profile").is_some_and(|v| !v.is_string()) {
        return Err(Error::Invalid);
    }
    let id = obj
        .get("profile")
        .and_then(Value::as_str)
        .unwrap_or("original");
    let (_, _, _, w, h, gray) = PROFILES.iter().find(|p| p.0 == id).ok_or(Error::Invalid)?;
    if *w > 0 {
        obj.entry("width").or_insert(json!(w));
        obj.entry("height").or_insert(json!(h));
        obj.entry("grayscale").or_insert(json!(gray));
        obj.entry("quality").or_insert(json!(90));
    }
    Ok(out)
}

/// The exact reviewed bytes are published once. Dropping a preview discards it.
pub struct Prepared {
    pub before: quality::Report,
    pub changes: Value,
    pub after: quality::Report,
    pub source_size: u64,
    pub source_format: String,
    request: Request,
    hash: String,
    output: Vec<u8>,
    proof_input: Option<Vec<u8>>,
}

impl Prepared {
    pub fn matches_request(&self, request: &Request) -> bool {
        &self.request == request
    }
    pub fn bytes(&self) -> &[u8] {
        &self.output
    }
    pub fn render(&self, source: bool, index: usize, w: u32, h: u32) -> Option<(Vec<u8>, usize)> {
        self.render_with_progress(
            &mut super::proof::Renderer::default(),
            source,
            index,
            w,
            h,
            &|_| true,
        )
    }
    /// Report the live page before pagination of later chapters completes.
    pub fn render_with_progress(
        &self,
        renderer: &mut super::proof::Renderer,
        source: bool,
        index: usize,
        w: u32,
        h: u32,
        progress: &dyn Fn(Option<&[u8]>) -> bool,
    ) -> Option<(Vec<u8>, usize)> {
        let mut format = if source {
            self.source_format.as_str()
        } else {
            self.request.target.as_str()
        };
        let data = if source {
            if !matches!(format, "pdf" | "cbz" | "cbr") {
                format = "epub"
            }
            self.proof_input.as_deref()?
        } else {
            self.bytes()
        };
        if matches!(format, "epub" | "kepub" | "pdf" | "cbz" | "cbr") {
            return super::proof::page_with_progress(renderer, data, format, index, w, h, progress);
        }
        // Rebuild the intermediate EPUB only when opening a new layout process.
        // Several adapters generate a fresh UUID even for identical input.
        renderer.normalized_page((format, data), index, w, h, progress, || match format {
            "mobi" | "azw3" => Decoder::Kindle.decode(data, "epub", &[], MAX).ok(),
            "txt" => rebuild::text(data, &json!({"keep_lines":true}), &AtomicBool::new(false)).ok(),
            "docx" | "rtf" | "html" => literature::document_epub(
                data,
                &std::path::PathBuf::from(format!("proof.{format}")),
                "2000-01-01T00:00:00Z",
            )
            .ok(),
            "fb2" => fiction::epub(data, &AtomicBool::new(false), "2000-01-01T00:00:00Z").ok(),
            _ => None,
        })
    }
}

fn azw(data: &[u8], hash: &str, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let book = azw3::parse_epub(data)?;
    let mut tmp = tempfile::tempfile()?;
    book.export(boko::Format::Azw3, &mut tmp)
        .map_err(|_| Error::KindleFormat)?;
    check(cancel)?;
    if tmp.metadata()?.len() > MAX {
        return Err(Error::KindleLimit);
    }
    azw3::assign_key(&mut tmp, hash)?;
    tmp.rewind()?;
    let mut bytes = Vec::new();
    tmp.read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl Catalog {
    fn options_for(&self, r: &Request) -> Result<Value> {
        let mut opt = profile_options(&r.options)?;
        let (title,author):(String,String)=self.db.query_row(
            "SELECT title,coalesce((SELECT group_concat(display_name, ', ' ORDER BY position)
            FROM contribution JOIN contributor ON contributor.id=contributor_id WHERE book_id=?1 AND role='author'),'')
            FROM book WHERE id=?1",[&r.book],|row|Ok((row.get(0)?,row.get(1)?)))?;
        for (key, fallback) in [("title", title), ("author", author)] {
            if opt["use_library"] == true && opt["metadata"][key].is_null() {
                if !opt["metadata"].is_null() && !opt["metadata"].is_object() {
                    return Err(Error::Invalid);
                }
                opt["metadata"][key] = json!(fallback);
            }
            opt[key] = opt["metadata"][key]
                .as_str()
                .or_else(|| opt[key].as_str())
                .unwrap_or(&fallback)
                .into();
        }
        if opt["use_library"] == true {
            let details = self.details(&r.book)?;
            for (name, value) in details.values() {
                let field = match name.as_str() {
                    "year" => "date",
                    "description" | "publisher" | "isbn" | "series" | "volume" | "language"
                    | "tags" => &name,
                    _ => continue,
                };
                if !value.is_empty() && opt["metadata"][field].is_null() {
                    opt["metadata"][field] = if field == "tags" {
                        json!(details.tags)
                    } else {
                        json!(value)
                    };
                }
            }
        }
        if let Some(l) = opt["metadata"]["language"].as_str() {
            opt["language"] = json!(l)
        }
        Ok(opt)
    }

    pub fn prepare(&self, r: &Request, cancel: &AtomicBool) -> Result<Prepared> {
        check(cancel)?;
        let src = r.source.as_deref();
        let path = self.file_for(&r.book, src)?;
        let from = if path.to_string_lossy().ends_with(".fb2.zip") {
            "fb2.zip"
        } else {
            path.extension()
                .and_then(|s| s.to_str())
                .ok_or(Error::Invalid)?
        };
        let to = r.target.as_str();
        if !targets(from).contains(&to) {
            return Err(Error::Route);
        }
        let fixed = matches!(from, "pdf" | "cbz" | "cbr");
        let (data, hash) = self.verified_binary(
            &r.book,
            src,
            if fixed { fixed::limit(&path) } else { MAX },
            if matches!(from, "cbz" | "cbr") {
                Error::Comic
            } else {
                Error::KindleLimit
            },
        )?;
        let source_size = data.len() as u64;
        let mut opts = self.options_for(r)?;
        // Existing publication metadata wins unless a replacement was requested.
        if !matches!(from, "txt" | "pdf") && opts["use_library"] != true {
            for key in ["title", "author"] {
                if opts["metadata"][key].is_null() && r.options[key].is_null() {
                    opts.as_object_mut().ok_or(Error::Invalid)?.remove(key);
                }
            }
        }
        if fixed && let Some(percent) = opts["contrast"].as_f64() {
            opts["contrast"] = json!((1. + percent / 100.).clamp(0.2, 3.));
        }
        let pages = page_output(from, to, opts["fixed"] == true);
        let mut before = if fixed || from == "txt" && std::str::from_utf8(&data).is_ok() {
            Some(quality::inspect(&data, from)?)
        } else {
            None
        };
        check(cancel)?;
        let mut proof_input = None;
        let mut changes = Value::Null;
        let output = if matches!(from, "cbz" | "cbr") && to == "azw3" {
            let cbz = plates::convert(&data, from, "cbz", &opts, cancel)?;
            super::volumes::kindle(&cbz, &hash, &opts, cancel)?
        } else if pages {
            plates::convert(&data, from, to, &opts, cancel)?
        } else {
            let mut epub = match from {
                "epub" => data.clone(),
                "kepub" => literature::kepub(&data, cancel)?,
                "fb2" | "fb2.zip" => fiction::epub(
                    &literature::xml(data.clone(), &path)?,
                    cancel,
                    &self.modification_time()?,
                )?,
                "mobi" | "azw3" => Decoder::Kindle.decode(&data, "epub", &[], MAX)?,
                "txt" => {
                    let (book, report) = rebuild::build_text(&data, &opts, cancel)?;
                    changes = report;
                    book
                }
                "pdf" => {
                    let txt = plates::convert(&data, from, "txt", &opts, cancel).map_err(|e| {
                        if matches!(e, Error::Text) {
                            Error::Scan
                        } else {
                            e
                        }
                    })?;
                    // The extracted layer is already UTF-8, including OCR output.
                    opts.as_object_mut()
                        .ok_or(Error::Invalid)?
                        .remove("encoding");
                    if let Ok(layer) = quality::inspect(&txt, "txt")
                        && let Some(source) = before.as_mut()
                    {
                        source.words = layer.words;
                        source.sample = layer.sample;
                    }
                    let (book, report) = rebuild::build_text(&txt, &opts, cancel)?;
                    changes = report;
                    book
                }
                _ => literature::document_epub(&data, &path, &self.modification_time()?)?,
            };
            check(cancel)?;
            if from == "txt" {
                let mut raw = json!({"keep_lines":true});
                for key in ["encoding", "language"] {
                    if !opts[key].is_null() {
                        raw[key] = opts[key].clone();
                    }
                }
                let original = rebuild::text(&data, &raw, cancel)?;
                if before.is_none() {
                    before = Some(quality::inspect(&original, "epub")?);
                }
                proof_input = Some(original);
            }
            if before.is_none() {
                before = Some(quality::inspect(&epub, "epub")?);
            }
            if !fixed && proof_input.is_none() {
                proof_input = Some(epub.clone());
            }
            if !matches!(from, "txt" | "pdf") {
                (epub, changes) = rebuild::edit_epub(&epub, &opts, cancel)?;
            }
            check(cancel)?;
            epub = restyle::apply(&epub, &opts, cancel)?;
            check(cancel)?;
            match to {
                "epub" => epub,
                "azw3" => azw(&epub, &hash, cancel)?,
                _ => {
                    // Print writers use points and millimetres rather than CSS percentages and em.
                    let mut print = opts.clone();
                    if let Some(n) = opts["font_size"].as_f64() {
                        print["font_size"] = json!((n * 0.12).clamp(6., 36.));
                    }
                    if let Some(n) = opts["margins"].as_f64() {
                        print["margins"] = json!((n * 4.233).min(50.));
                    }
                    writers::convert(&epub, to, &print, cancel)?
                }
            }
        };
        check(cancel)?;
        if output.len() as u64
            > if to == "cbz" {
                fixed::MAX_CBZ
            } else if to == "pdf" {
                fixed::MAX
            } else {
                MAX
            }
        {
            return Err(Error::KindleLimit);
        }
        let before = before.ok_or(Error::Invalid)?;
        // For prose imports the before report describes the normalized EPUB.
        // Reuse it only when the writer produced exactly those inspected bytes.
        let mut after = if !fixed
            && from != "txt"
            && to == "epub"
            && proof_input.as_deref() == Some(output.as_slice())
        {
            before.clone()
        } else {
            quality::inspect(&output, to)?
        };
        quality::compare(&before, &mut after);
        if from == "pdf" && pages {
            after.warn(
                "Fixed pages are rendered as images. Text selection and search are not preserved.",
            );
        }
        check(cancel)?;
        Ok(Prepared {
            changes,
            before,
            after,
            source_size,
            source_format: from.to_string(),
            request: r.clone(),
            hash,
            output,
            proof_input: if fixed { Some(data) } else { proof_input },
        })
    }

    pub fn publish(&mut self, prepared: Prepared, cancel: &AtomicBool) -> Result<String> {
        check(cancel)?;
        self.publish_for(prepared, None, cancel)
    }

    pub fn run_job(&mut self, task: &super::queue::Task, cancel: &AtomicBool) -> Result<String> {
        let prepared = self.prepare(&task.request, cancel)?;
        self.publish_for(prepared, Some(&task.id), cancel)
    }

    fn publish_for(
        &mut self,
        prepared: Prepared,
        job: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<String> {
        check(cancel)?;
        let Prepared {
            request: r,
            hash,
            source_format,
            output,
            after,
            ..
        } = prepared;
        let source = r.source.as_deref();
        self.verified_file(&r.book, source)?;
        if self.expected(&r.book, source)?.1 != hash {
            return Err(Error::Damaged);
        }
        let mut options = r.options;
        if let Some(map) = options.as_object_mut() {
            for field in [
                "font_path",
                "cover_path",
                "find",
                "replace",
                "rules",
                "chapters",
            ] {
                map.remove(field);
            }
        }
        let base = self.asset_path(&r.book)?;
        let parts = if r.target == "cbz" && options["volume_pages"].as_u64().unwrap_or_default() > 0
        {
            super::volumes::split(
                &output,
                options["volume_pages"].as_u64().unwrap() as usize,
                cancel,
            )?
        } else {
            vec![output]
        };
        let count = parts.len();
        let mut files = Vec::with_capacity(count);
        for (index, bytes) in parts.into_iter().enumerate() {
            check(cancel)?;
            let asset = Uuid::new_v4().to_string();
            let path = base.with_file_name(format!(
                "copy-{}-{:03}.{}",
                &asset[..12],
                index + 1,
                r.target
            ));
            preflight(&self.books, &path, bytes.len() as u64)?;
            let mut file = NamedTempFile::new_in(&self.books)?;
            file.write_all(&bytes)?;
            let report = if count > 1 {
                quality::inspect(&bytes, "cbz")?
            } else {
                after.clone()
            };
            let info = json!({"source_sha256":hash,"source_format":source_format,"source_asset":source,
                "converter":"hanni","version":env!("CARGO_PKG_VERSION"),"format":r.target,
                "options":options,"report":report,"part":index+1,"parts":count});
            files.push((asset, path, file, info));
        }
        self.publish_group(&r.book, files, job, cancel)
    }

    pub fn conversion_history(&self, id: &str) -> Result<Vec<Value>> {
        let mut stmt=self.db.prepare("SELECT json_set(value,'$.date',datetime(json_extract(value,'$.time'),'unixepoch')) FROM catalog_meta WHERE CASE WHEN key LIKE 'conversion:%' THEN json_extract(value,'$.book') END = ?1 ORDER BY rowid DESC LIMIT 100")?;
        stmt.query_map([id], |row| row.get::<_, String>(0))?
            .map(|v| serde_json::from_str(&v?).map_err(|_| Error::Invalid))
            .collect()
    }

    pub fn save_profile(&self, name: &str, options: &Value) -> Result<()> {
        if name.trim().is_empty() || name.len() > 128 || !options.is_object() {
            return Err(Error::Invalid);
        }
        profile_options(options)?;
        self.db.execute(
            "INSERT OR REPLACE INTO catalog_meta(key,value) VALUES(?1,?2)",
            rusqlite::params![format!("preset:{}", name.trim()), options.to_string()],
        )?;
        Ok(())
    }
    pub fn profiles(&self) -> Result<Vec<(String, Value)>> {
        let mut stmt = self.db.prepare(
            "SELECT substr(key,8),value FROM catalog_meta WHERE key LIKE 'preset:%' ORDER BY key",
        )?;
        stmt.query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?
            .map(|row| {
                let (name, s) = row?;
                Ok((name, serde_json::from_str(&s).map_err(|_| Error::Invalid)?))
            })
            .collect()
    }
}
