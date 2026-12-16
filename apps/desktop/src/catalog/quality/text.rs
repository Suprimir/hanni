//! Shared text checks and plain-text inspection.
use super::Report;
use encoding_rs::{Encoding, UTF_8};

pub(super) fn cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7AF)
}

/// Whitespace-separated words, with each CJK character counting as one.
pub(super) fn count_words(text: &str) -> usize {
    let (mut words, mut inside) = (0, false);
    for c in text.chars() {
        if cjk(c) {
            words += 1;
            inside = false;
        } else if c.is_alphanumeric() {
            if !inside {
                words += 1;
            }
            inside = true;
        } else if c.is_whitespace() {
            inside = false;
        }
    }
    words
}

/// Flags replacement characters, stray control characters and the typical
/// "UTF-8 read as Latin-1" damage. `label` names the part being checked.
pub(super) fn check_text(report: &mut Report, label: &str, text: &str) {
    if text.contains('\u{FFFD}') {
        report.warn(format!(
            "{label} contains replacement characters (�): the text encoding was damaged."
        ));
    }
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r' | '\u{0C}'))
    {
        report.warn(format!("{label} contains control characters."));
    }
    let mut chars = text.chars().peekable();
    let mut suspicious = 0;
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        if (c == 'Ã' && next.is_some_and(|n| ('\u{80}'..='\u{BF}').contains(&n)))
            || (c == 'â' && next == Some('€'))
        {
            suspicious += 1;
        }
    }
    if suspicious >= 3 {
        report.warn(format!(
            "{label} looks double-encoded (for example \"Ã©\" instead of \"é\")."
        ));
    }
}

/// Decode bytes using a BOM, then strict UTF-8, then a lossy fallback.
pub(super) fn decode(bytes: &[u8], label: &str, report: &mut Report) -> String {
    decode_as(bytes, label, report, UTF_8)
}

pub(super) fn decode_as(
    bytes: &[u8],
    label: &str,
    report: &mut Report,
    declared: &'static Encoding,
) -> String {
    if let Some((encoding, skip)) = Encoding::for_bom(bytes) {
        if encoding != UTF_8 {
            report.warn(format!(
                "{label} uses {}; UTF-8 is expected.",
                encoding.name()
            ));
        }
        let (text, _, bad) = encoding.decode(&bytes[skip..]);
        if bad {
            report.warn(format!(
                "{label} contains invalid {} text.",
                encoding.name()
            ));
        }
        return text.into_owned();
    }
    let (text, _, bad) = declared.decode(bytes);
    if bad {
        report.warn(format!(
            "{label} is not valid {}; some characters were replaced.",
            declared.name()
        ));
    }
    text.into_owned()
}

fn heading(line: &str) -> bool {
    let line = line.trim();
    if line.is_empty() || line.chars().count() > 80 {
        return false;
    }
    let lower = line.to_lowercase();
    [
        "chapter ",
        "capítulo ",
        "capitulo ",
        "chapitre ",
        "part ",
        "parte ",
        "book ",
        "libro ",
        "kapitel ",
    ]
    .iter()
    .any(|p| {
        lower
            .strip_prefix(p)
            .is_some_and(|rest| rest.chars().next().is_some_and(|c| c.is_alphanumeric()))
    }) || [
        "prologue", "prólogo", "epilogue", "epílogo", "prefacio", "preface",
    ]
    .iter()
    .any(|p| lower == *p)
}

pub(super) fn txt(data: &[u8]) -> Report {
    let mut report = Report::default();
    if data.iter().filter(|b| **b == 0).count() > 0
        && !data.starts_with(&[0xFF, 0xFE])
        && !data.starts_with(&[0xFE, 0xFF])
    {
        report.warn("The file contains NUL bytes and may be binary, not text.");
    }
    let text = decode(data, "The text", &mut report);
    check_text(&mut report, "The text", &text);
    let (crlf, lf) = (
        text.matches("\r\n").count(),
        text.matches('\n').count() - text.matches("\r\n").count(),
    );
    if crlf > 0 && lf > 0 {
        report.warn("Line endings are mixed (CRLF and LF).");
    }
    report.chapters = text.lines().filter(|l| heading(l)).count();
    report.title = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .filter(|l| l.chars().count() <= 120)
        .unwrap_or_default()
        .to_owned();
    report.add_text(&text);
    if report.words == 0 {
        report.warn("The file has no readable text.");
    } else if report.chapters == 0 {
        report.chapters = 1;
    }
    report
}

/// `true` when the bytes look like a valid image. Unknown but plausible
/// formats (SVG, BMP, ...) are accepted; truncated PNG, JPEG and WebP fail.
pub(super) fn valid_image(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return bytes.len() > 10;
    }
    match image::guess_format(bytes) {
        Ok(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP) => {
            image::ImageReader::new(std::io::Cursor::new(bytes))
                .with_guessed_format()
                .ok()
                .and_then(|r| r.into_dimensions().ok())
                .is_some_and(|(w, h)| w > 0 && h > 0)
        }
        Ok(_) => true,
        Err(_) => {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_lowercase();
            head.contains("<svg")
        }
    }
}
