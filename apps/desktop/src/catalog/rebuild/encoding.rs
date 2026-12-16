//! Text decoding. A BOM or an explicit label wins; otherwise strict UTF-8,
//! then UTF-16 without BOM, then the legacy candidate that reads best.
use super::{Error, Result};
use encoding_rs::{Encoding, UTF_8};

pub(super) struct Decoded {
    pub text: String,
    pub label: &'static str,
}

pub(super) fn decode(
    data: &[u8],
    requested: Option<&'static Encoding>,
    language: Option<&str>,
) -> Result<Decoded> {
    if let Some((bom, skip)) = Encoding::for_bom(data)
        && requested.is_none_or(|r| r == bom)
    {
        return strict(bom, &data[skip..]);
    }
    if let Some(encoding) = requested {
        return strict(encoding, data);
    }
    if let Ok(text) = std::str::from_utf8(data) {
        return Ok(Decoded {
            text: text.to_owned(),
            label: UTF_8.name(),
        });
    }
    if let Some(wide) = guess_utf16(data) {
        return strict(wide, data);
    }
    Ok(legacy(data, language))
}

fn strict(encoding: &'static Encoding, data: &[u8]) -> Result<Decoded> {
    encoding
        .decode_without_bom_handling_and_without_replacement(data)
        .map(|text| Decoded {
            text: text.into_owned(),
            label: encoding.name(),
        })
        .ok_or(Error::Text)
}

fn guess_utf16(data: &[u8]) -> Option<&'static Encoding> {
    if data.len() < 4 || !data.len().is_multiple_of(2) {
        return None;
    }
    let pairs = data.len() / 2;
    let even = data.iter().step_by(2).filter(|b| **b == 0).count();
    let odd = data.iter().skip(1).step_by(2).filter(|b| **b == 0).count();
    if odd * 10 > pairs * 3 && even * 20 < pairs {
        Some(encoding_rs::UTF_16LE)
    } else if even * 10 > pairs * 3 && odd * 20 < pairs {
        Some(encoding_rs::UTF_16BE)
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Script {
    Latin,
    Cyrillic,
    Greek,
    Hebrew,
    Arabic,
    Han,
    Kana,
    Hangul,
    Other,
}
fn script(c: char) -> Script {
    match c as u32 {
        0x41..=0x24f | 0x1e00..=0x1eff => Script::Latin,
        0x370..=0x3ff | 0x1f00..=0x1fff => Script::Greek,
        0x400..=0x52f => Script::Cyrillic,
        0x590..=0x5ff => Script::Hebrew,
        0x600..=0x6ff | 0x750..=0x77f => Script::Arabic,
        0x3040..=0x30ff => Script::Kana,
        0x3400..=0x9fff | 0xf900..=0xfaff => Script::Han,
        0xac00..=0xd7af | 0x1100..=0x11ff => Script::Hangul,
        _ => Script::Other,
    }
}

/// Higher is better. Rewards letters in one script, penalises mid-word
/// capitals, control characters and unusual symbols.
fn score(text: &str) -> f64 {
    let mut letters = [0usize; 9];
    let mut latin_high = 0usize;
    let mut total = 0usize;
    let mut penalty = 0f64;
    let mut prev_lower = false;
    let mut mixed = 0usize;
    for c in text.chars() {
        total += 1;
        if c.is_alphabetic() {
            let s = script(c);
            letters[s as usize] += 1;
            if s == Script::Latin && !c.is_ascii() {
                latin_high += 1;
            }
            // Rare Han, half-width kana: what a wrong guess tends to produce.
            if matches!(c as u32, 0x3400..=0x4dbf | 0xf900..=0xfaff | 0xff66..=0xff9f) {
                penalty += 2.0;
            }
            // Particles and function words that real text is full of.
            if "のはをにがでとしるたなてい이의는에을다은가한하고的了是在不和有人这中大".contains(c)
            {
                penalty -= 2.0;
            }
            if prev_lower && c.is_uppercase() {
                penalty += 4.0;
            }
            prev_lower = c.is_lowercase();
        } else {
            prev_lower = false;
            if matches!(c as u32, 0x7f..=0x9f | 0xfffd | 0xe000..=0xf8ff) {
                penalty += 10.0;
            } else if !c.is_ascii()
                && !c.is_whitespace()
                && !"¿¡«»“”‘’‚„–—…€°·´ªº‹›×÷¼½¾§¶©®™•".contains(c)
                && !matches!(script(c), Script::Other if c.is_alphanumeric())
                && !matches!(c as u32, 0x3000..=0x303f | 0xff00..=0xffef)
            {
                penalty += 3.0;
            }
        }
    }
    penalty -= letters[Script::Kana as usize] as f64;
    let ascii: usize = letters[Script::Latin as usize] - latin_high;
    let foreign: usize = letters
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != Script::Latin as usize)
        .map(|(_, n)| *n)
        .sum();
    // Latin text with many accents is almost surely another encoding.
    let latin_weight = if latin_high * 4 <= ascii + latin_high {
        1.0
    } else {
        0.2
    };
    mixed += (foreign > 0 && ascii > 0) as usize * foreign.min(ascii);
    let _ = total;
    ascii as f64 + latin_high as f64 * latin_weight + foreign as f64 - penalty - mixed as f64 * 2.0
}

fn legacy(data: &[u8], language: Option<&str>) -> Decoded {
    let hint = language.map(|l| l.split('-').next().unwrap_or(l).to_ascii_lowercase());
    let hint = hint.as_deref().unwrap_or("");
    let bonus = |name: &str| -> bool {
        matches!(
            (hint, name),
            (
                "ru" | "uk" | "bg" | "sr" | "be" | "mk",
                "windows-1251" | "KOI8-R"
            ) | (
                "pl" | "cs" | "hu" | "sk" | "hr" | "sl" | "ro",
                "windows-1250"
            ) | ("el", "windows-1253")
                | ("tr", "windows-1254")
                | ("he", "windows-1255")
                | ("ar" | "fa", "windows-1256")
                | ("lt" | "lv" | "et", "windows-1257")
                | ("ja", "Shift_JIS" | "EUC-JP")
                | ("zh", "GBK" | "Big5")
                | ("ko", "EUC-KR")
                | (
                    "en" | "es" | "fr" | "de" | "it" | "pt" | "nl" | "sv" | "da" | "no",
                    "windows-1252"
                )
        )
    };
    let candidates = [
        encoding_rs::WINDOWS_1252,
        encoding_rs::WINDOWS_1250,
        encoding_rs::WINDOWS_1251,
        encoding_rs::KOI8_R,
        encoding_rs::WINDOWS_1253,
        encoding_rs::WINDOWS_1254,
        encoding_rs::WINDOWS_1255,
        encoding_rs::WINDOWS_1256,
        encoding_rs::WINDOWS_1257,
        encoding_rs::SHIFT_JIS,
        encoding_rs::EUC_JP,
        encoding_rs::GBK,
        encoding_rs::BIG5,
        encoding_rs::EUC_KR,
    ];
    let mut best: Option<(f64, &'static Encoding, String)> = None;
    for encoding in candidates {
        let Some(text) = encoding.decode_without_bom_handling_and_without_replacement(data) else {
            continue;
        };
        let mut s = score(&text);
        if bonus(encoding.name()) {
            s += (text.chars().count() as f64 / 50.0).max(3.0);
        }
        if best.as_ref().is_none_or(|(b, _, _)| s > *b) {
            best = Some((s, encoding, text.into_owned()));
        }
    }
    match best {
        Some((_, encoding, text)) => Decoded {
            text,
            label: encoding.name(),
        },
        None => Decoded {
            text: encoding_rs::WINDOWS_1252
                .decode_without_bom_handling(data)
                .0
                .into_owned(),
            label: encoding_rs::WINDOWS_1252.name(),
        },
    }
}
