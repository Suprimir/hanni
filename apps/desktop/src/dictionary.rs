//! The optional WordNet archive is read only on explicit lookup.
use std::{fs::File, io::Read};
fn lookup(term: &str) -> Option<String> {
    let word = term
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
        .replace(' ', "_");
    if word.is_empty() {
        return Some("Enter a word.".into());
    }
    let path = std::env::current_exe().ok()?.with_file_name("wordnet.zip");
    let mut zip = zip::ZipArchive::new(File::open(path).ok()?).ok()?;
    let mut entry = |name: &str| -> Option<String> {
        let mut file = zip.by_name(&format!("wordnet/{name}")).ok()?;
        if file.size() > 20 * 1024 * 1024 {
            return None;
        }
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        Some(text)
    };
    let mut definitions = Vec::new();
    for (part, label) in [
        ("noun", "Noun"),
        ("verb", "Verb"),
        ("adj", "Adjective"),
        ("adv", "Adverb"),
    ] {
        let index = entry(&format!("index.{part}"))?;
        let exceptions = entry(&format!("{part}.exc"))?;
        let mut forms = vec![word.clone()];
        if let Some(line) = exceptions
            .lines()
            .find(|line| line.split_whitespace().next() == Some(&word))
        {
            forms.extend(line.split_whitespace().skip(1).map(String::from));
        }
        for (suffix, ending) in [
            ("ies", "y"),
            ("es", ""),
            ("s", ""),
            ("ing", ""),
            ("ing", "e"),
            ("ed", ""),
            ("ed", "e"),
        ] {
            if let Some(stem) = word.strip_suffix(suffix) {
                forms.push(format!("{stem}{ending}"))
            }
        }
        let Some(line) = forms.iter().find_map(|form| {
            let prefix = format!("{form} ");
            index.lines().find(|s| s.starts_with(&prefix))
        }) else {
            continue;
        };
        let fields: Vec<_> = line.split_whitespace().collect();
        let count = fields.get(2)?.parse::<usize>().ok()?;
        let data = entry(&format!("data.{part}"))?;
        for at in fields
            .get(fields.len().checked_sub(count)?..)?
            .iter()
            .take(5)
        {
            let pos = at.parse::<usize>().ok()?;
            let meaning = data.get(pos..)?.lines().next()?.split_once('|')?.1.trim();
            definitions.push(format!(
                "{label} · {} — {meaning}",
                fields[0].replace('_', " ")
            ));
        }
    }
    Some(if definitions.is_empty() {
        "No entry in the English dictionary.".into()
    } else {
        definitions.join("\n\n")
    })
}
pub fn define(term: &str) -> String {
    lookup(term).unwrap_or_else(||"English dictionary unavailable. Place the WordNet 3.0 wordnet.zip beside hanni-desktop.".into())
}
