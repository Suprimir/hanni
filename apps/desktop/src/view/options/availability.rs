//! One set of rules for display, validation, presets and individual job requests.
use super::*;
use hanni_desktop::catalog::advanced::page_output;

pub(in crate::view) struct Scope<'a> {
    sources: HashMap<&'a str, usize>,
    target: &'a str,
    options: &'a Value,
}

impl<'a> Scope<'a> {
    pub(in crate::view) fn new(s: &'a State) -> Self {
        let c = &s.studio;
        let mut sources = HashMap::new();
        if c.multiple {
            // Before the first selection, show what the eligible books support.
            for b in s.compatible_books(&c.target) {
                if c.batch.is_empty() || c.batch.contains(&b.id) {
                    *sources.entry(b.format.as_str()).or_default() += 1;
                }
            }
        } else {
            sources.insert(s.studio_from(), 1);
        }
        Self {
            sources,
            target: &c.target,
            options: &c.options,
        }
    }

    pub(in crate::view) fn has_pdf(&self) -> bool {
        self.sources.contains_key("pdf")
    }

    pub(in crate::view) fn count(&self, key: &str) -> usize {
        self.sources
            .iter()
            .filter(|(from, _)| supports(from, self.target, self.options, key))
            .map(|(_, n)| n)
            .sum()
    }

    pub(in crate::view) fn total(&self) -> usize {
        self.sources.values().sum()
    }

    pub(in crate::view) fn filter(&self, settings: Value) -> Value {
        prune(settings, |key| self.count(key) > 0)
    }
}

pub(in crate::view) fn for_book(from: &str, to: &str, settings: &Value) -> Value {
    prune(settings.clone(), |key| supports(from, to, settings, key))
}

fn prune(mut settings: Value, visible: impl Fn(&str) -> bool) -> Value {
    // Only prune controls owned by the studio. Preserve extension keys in saved profiles.
    for key in all().map(key_of).chain(["fixed", "chapters"]) {
        if get(&settings, key).is_some() && !visible(key) {
            put(&mut settings, key, None);
        }
    }
    // Chapter edits can survive source changes and mixed batches. EPUB
    // editors cannot split or join paragraphs from the original document.
    if !visible("split_level")
        && let Some(edits) = settings.get_mut("chapters").and_then(Value::as_array_mut)
    {
        edits.retain(|e| !matches!(e["op"].as_str(), Some("split" | "join" | "delete")));
        if edits.is_empty() {
            settings.as_object_mut().unwrap().remove("chapters");
        }
    }
    if settings["metadata"].as_object().is_some_and(Map::is_empty) {
        settings.as_object_mut().unwrap().remove("metadata");
    }
    settings
}

fn supports(from: &str, to: &str, opts: &Value, key: &str) -> bool {
    let pages = page_output(from, to, opts["fixed"] == true);
    let raw = matches!(from, "txt" | "pdf") && !pages;
    let styled = !pages && matches!(to, "epub" | "azw3");
    let print = !pages && matches!(to, "pdf" | "docx" | "rtf");
    let cover = styled || matches!(to, "kepub" | "mobi" | "fb2");
    // Text and extracted PDF layers have no illustrations, but can acquire a cover.
    let images = to != "txt" && (!raw || cover);
    let custom = styled && opts["style"] == "custom";
    match key {
        "fixed" => from == "pdf" && to == "epub",
        "volume_pages" => to == "cbz",
        "rtl" | "split" | "crop" | "webtoon" | "gamma" | "dither" => pages,
        "ocr" => from == "pdf" && !pages,
        "ocr_language" | "ocr_confidence" => from == "pdf" && !pages && opts["ocr"] == true,
        "paper" => print,
        "style" => styled,
        "font_size" => custom || print || to == "html",
        "margins" => custom || print,
        "font" | "font_path" | "line_height" | "letter_spacing" | "word_spacing" | "indent"
        | "paragraph_spacing" | "align" | "color" | "background" | "hyphens" | "strip_fonts" => {
            custom
        }
        "encoding" => from == "txt",
        "keep_lines" | "collapse_spaces" => raw,
        "split_level" => raw && to != "txt",
        "hierarchy" | "chapters" => styled,
        "caps_headings" | "flat" | "headings" => styled || (raw && to != "txt"),
        "use_library" | "metadata.title" | "metadata.author" => true,
        "metadata.series" | "metadata.volume" | "metadata.isbn" => !pages && to == "epub",
        "metadata.tags" => styled,
        "metadata.date" => styled || matches!(to, "kepub" | "mobi"),
        "metadata.publisher" => styled || matches!(to, "kepub" | "mobi" | "fb2"),
        "metadata.language" | "metadata.description" => {
            styled || matches!(to, "kepub" | "mobi" | "fb2" | "html" | "docx")
        }
        "generate_cover" | "cover_path" => cover,
        "keep_cover" => cover && !raw,
        "keep_images" | "deduplicate" => images && !raw && !pages,
        "image_format" => images && !pages,
        "width" | "height" | "grayscale" | "contrast" => images,
        "quality" => {
            if pages {
                opts["dither"] != true
            } else {
                images && !matches!(opts["image_format"].as_str(), Some("png" | "webp"))
            }
        }
        _ => !pages,
    }
}
