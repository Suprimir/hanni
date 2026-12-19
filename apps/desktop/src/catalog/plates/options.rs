//! Validated conversion options. Unknown keys are ignored; invalid values fail the whole request.
use super::super::{Error, Result};
use serde_json::{Map, Value};

#[derive(Clone, Debug)]
pub struct Options {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub quality: Option<u8>,
    pub grayscale: bool,
    pub rtl: Option<bool>,
    pub split: bool,
    /// Edge-trim tolerance in luma levels.
    pub crop: Option<u8>,
    pub webtoon: bool,
    /// Number of output gray levels.
    pub dither: Option<u32>,
    pub gamma: f32,
    pub contrast: f32,
    pub ocr: bool,
    pub ocr_language: String,
    /// Minimum Tesseract word confidence, 0-100.
    pub ocr_confidence: f32,
    pub title: Option<String>,
    pub author: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            width: None,
            height: None,
            quality: None,
            grayscale: false,
            rtl: None,
            split: false,
            crop: None,
            webtoon: false,
            dither: None,
            gamma: 1.0,
            contrast: 1.0,
            ocr: false,
            ocr_language: "spa+eng".into(),
            ocr_confidence: 40.0,
            title: None,
            author: None,
        }
    }
}

fn number(map: &Map<String, Value>, key: &str, lo: f64, hi: f64) -> Result<Option<f64>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite() && (lo..=hi).contains(n))
            .map(Some)
            .ok_or(Error::Invalid),
    }
}

fn flag(map: &Map<String, Value>, key: &str) -> Result<Option<bool>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(Error::Invalid),
    }
}

fn text(map: &Map<String, Value>, key: &str) -> Result<Option<String>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let s: String = s.chars().filter(|c| !c.is_control()).take(512).collect();
            let s = s.trim().to_string();
            Ok((!s.is_empty()).then_some(s))
        }
        Some(_) => Err(Error::Invalid),
    }
}

fn language(code: &str) -> Option<String> {
    let parts: Vec<String> = code
        .split('+')
        .map(|part| {
            match part.trim().to_ascii_lowercase().as_str() {
                "es" => "spa",
                "en" => "eng",
                "fr" => "fra",
                "de" => "deu",
                "it" => "ita",
                "pt" => "por",
                _ => part.trim(),
            }
            .to_string()
        })
        .collect();
    let valid = (1..=4).contains(&parts.len())
        && parts.iter().all(|p| {
            (2..=16).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_')
        });
    valid.then(|| parts.join("+"))
}

impl Options {
    pub fn parse(value: &Value) -> Result<Self> {
        let empty = Map::new();
        let map = match value {
            Value::Null => &empty,
            Value::Object(m) => m,
            _ => return Err(Error::Invalid),
        };
        let mut o = Self {
            width: number(map, "width", 16.0, 8192.0)?.map(|n| n as u32),
            height: number(map, "height", 16.0, 8192.0)?.map(|n| n as u32),
            ..Default::default()
        };
        if let Some(q) = number(map, "quality", 1.0, 100.0)? {
            o.quality = Some(q as u8);
        }
        o.grayscale = flag(map, "grayscale")?.unwrap_or(false);
        o.rtl = flag(map, "rtl")?;
        o.split = flag(map, "split")?.unwrap_or(false);
        o.webtoon = flag(map, "webtoon")?.unwrap_or(false);
        o.crop = match map.get("crop") {
            None | Some(Value::Null) | Some(Value::Bool(false)) => None,
            Some(Value::Bool(true)) => Some(24),
            Some(_) => number(map, "crop", 1.0, 100.0)?.map(|n| n as u8),
        };
        o.dither = match map.get("dither") {
            None | Some(Value::Null) | Some(Value::Bool(false)) => None,
            Some(Value::Bool(true)) => Some(16),
            Some(_) => number(map, "dither", 2.0, 16.0)?.map(|n| n as u32),
        };
        o.gamma = number(map, "gamma", 0.2, 5.0)?.map_or(1.0, |n| n as f32);
        o.contrast = number(map, "contrast", 0.2, 3.0)?.map_or(1.0, |n| n as f32);
        o.ocr = flag(map, "ocr")?.unwrap_or(false);
        if let Some(Value::String(s)) = map.get("ocr_language") {
            o.ocr_language = language(s).ok_or(Error::Invalid)?;
        } else if !matches!(map.get("ocr_language"), None | Some(Value::Null)) {
            return Err(Error::Invalid);
        }
        if let Some(c) = number(map, "ocr_confidence", 0.0, 100.0)? {
            o.ocr_confidence = c as f32;
        }
        o.title = text(map, "title")?;
        o.author = text(map, "author")?;
        Ok(o)
    }

    /// True when no page needs pixel changes, so original image bytes can be kept.
    pub fn neutral(&self) -> bool {
        self.quality.is_none()
            && self.width.is_none()
            && self.height.is_none()
            && !self.grayscale
            && !self.split
            && self.crop.is_none()
            && !self.webtoon
            && self.dither.is_none()
            && self.gamma == 1.0
            && self.contrast == 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_and_rejects() {
        let o =
            Options::parse(&json!({"width":1264,"dither":true,"crop":true,"ocr_language":"es+en"}))
                .unwrap();
        assert_eq!(
            (o.width, o.dither, o.crop),
            (Some(1264), Some(16), Some(24))
        );
        assert_eq!(o.ocr_language, "spa+eng");
        assert!(Options::default().neutral() && !o.neutral());
        for bad in [
            json!({"quality":0}),
            json!({"quality":101}),
            json!({"width":"x"}),
            json!({"gamma":9}),
            json!({"ocr":1}),
            json!({"ocr_language":"a b"}),
            json!([1]),
        ] {
            assert!(Options::parse(&bad).is_err(), "{bad}");
        }
        assert!(Options::parse(&Value::Null).is_ok());
    }
}
