//! Parse once per query, not once per edition. Never interpolate search strings in SQL.
use super::{Catalog, Error, LibraryBook, Result, isbn13, key};
use rusqlite::params;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use unicode_normalization::char::is_combining_mark;

pub fn fold(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    key(s).chars().filter(|&c| !is_combining_mark(c)).collect()
}
// Build on the catalog worker, not on every keystroke. NUL separates
// fields so a quoted phrase cannot straddle a title and a contributor.
pub(in crate::catalog) fn index(b: &LibraryBook) -> String {
    let d = &b.details;
    [
        &b.title,
        &b.author,
        &d.series,
        &d.publisher,
        &d.isbn,
        &d.language,
        &d.year,
        &d.description,
    ]
    .into_iter()
    .chain(d.tags.iter())
    .chain(d.collections.iter())
    .map(|s| fold(s))
    .collect::<Vec<_>>()
    .join("\0")
}
fn normalized(s: &str) -> String {
    fold(s).chars().filter(|c| c.is_alphanumeric()).collect()
}
fn range(s: &str, arg: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let Ok(n) = s.parse::<f64>() else {
        return false;
    };
    for prefix in [">=", "<=", ">", "<", "=", ""] {
        if let Some(rest) = arg.strip_prefix(prefix) {
            let Ok(v) = rest.parse::<f64>() else {
                return false;
            };
            return match prefix {
                ">=" => n >= v,
                "<=" => n <= v,
                ">" => n > v,
                "<" => n < v,
                _ => n == v,
            };
        }
    }
    false
}
struct Term {
    field: String,
    arg: String,
    negative: bool,
}
// Keep source spans so a rename can leave all other terms and spacing intact.
fn words(raw: &str, mut visit: impl FnMut(usize, usize, &str)) {
    let mut word = String::new();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    for (i, ch) in raw.char_indices() {
        if escaped {
            word.push(ch);
            escaped = false;
        } else if ch == '\\' && quoted {
            escaped = true
        } else if ch == '"' {
            quoted = !quoted
        } else if ch.is_whitespace() && !quoted {
            if !word.is_empty() {
                visit(start, i, &word);
                word.clear();
            }
            start = i + ch.len_utf8();
        } else {
            word.push(ch)
        }
    }
    if !word.is_empty() {
        visit(start, raw.len(), if quoted { word.trim() } else { &word });
    }
}

pub(super) fn relabel(raw: &str, field: &str, old_key: &str, new: &str) -> Option<String> {
    let mut out = String::new();
    let mut end = 0;
    words(raw, |i, j, word| {
        let Some((prefix, value)) = word.split_once(':') else {
            return;
        };
        if prefix
            .strip_prefix('-')
            .unwrap_or(prefix)
            .eq_ignore_ascii_case(field)
            && fold(value) == old_key
        {
            out.push_str(&raw[end..i]);
            out.push_str(prefix);
            out.push_str(":\"");
            out.push_str(&new.replace('\\', "\\\\").replace('"', "\\\""));
            out.push('"');
            end = j;
        }
    });
    if end == 0 {
        return None;
    }
    out.push_str(&raw[end..]);
    (out != raw).then_some(out)
}

pub struct Query(Vec<Vec<Term>>);
impl Query {
    pub fn new(raw: &str) -> Self {
        let mut groups = vec![Vec::new()];
        words(raw, |_, _, word| {
            if word == "|" {
                groups.push(Vec::new())
            } else if !word.is_empty() {
                groups.last_mut().unwrap().push(Term::new(word))
            }
        });
        groups.retain(|g| !g.is_empty());
        Self(groups)
    }
    pub fn matches(&self, b: &LibraryBook) -> bool {
        self.0.is_empty()
            || self
                .0
                .iter()
                .any(|g| g.iter().all(|t| t.matches(b) != t.negative))
    }
}
impl Term {
    fn new(word: &str) -> Self {
        let negative = word.starts_with('-') && word.len() > 1;
        let text = if negative { &word[1..] } else { word };
        let (field, arg) = text.split_once(':').unwrap_or(("", text));
        let field = field.to_ascii_lowercase();
        let arg = match field.as_str() {
            "isbn" => isbn13(arg).unwrap_or_else(|_| normalized(arg)),
            "title" | "author" | "series" | "publisher" | "description" | "format" | "lang"
            | "language" | "tag" | "collection" | "status" | "favorite" | "rating" | "year"
            | "volume" | "missing" => fold(arg),
            _ => {
                return Self {
                    field: String::new(),
                    arg: fold(text),
                    negative,
                };
            }
        };
        Self {
            field,
            arg,
            negative,
        }
    }
    fn matches(&self, b: &LibraryBook) -> bool {
        let d = &b.details;
        let a = self.arg.as_str();
        if a.is_empty() {
            return false;
        }
        let has = |s: &str| fold(s).contains(a);
        let exact = |s: &str| fold(s) == a;
        match self.field.as_str() {
            "title" => has(&b.title),
            "author" => has(&b.author),
            "publisher" => has(&d.publisher),
            "series" => exact(&d.series),
            "description" => has(&d.description),
            "format" => b.stored.iter().any(|s| exact(s)),
            "lang" | "language" => exact(&d.language) || d.language.starts_with(&format!("{a}-")),
            "tag" => d.tags.iter().any(|s| exact(s)),
            "collection" => d.collections.iter().any(|s| exact(s)),
            "status" => exact(&d.status),
            "favorite" => b.favorite.to_string() == a,
            "year" => range(&d.year, a),
            "volume" => range(&d.volume, a),
            "rating" => range(&d.rating, a),
            "isbn" => d.isbn.contains(a),
            "missing" => match a {
                "tag" => d.tags.is_empty(),
                "collection" => d.collections.is_empty(),
                "series" => d.series.is_empty(),
                "rating" => d.rating.is_empty(),
                "status" => d.status.is_empty(),
                "any" => !d.missing(&b.author).is_empty(),
                _ => d.missing(&b.author).contains(&a),
            },
            _ => b.search_text.contains(a),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Group {
    pub fingerprint: String,
    pub reasons: Vec<String>,
    pub ids: Vec<String>,
    pub decision: String,
}
impl Catalog {
    /// Group by evidence, not transitive similarity. A title alone never joins editions.
    pub fn duplicate_groups(&self, books: &[LibraryBook]) -> Result<Vec<Group>> {
        let mut buckets: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut stmt = self.db.prepare(
            "SELECT sha256,size_bytes,book_id FROM asset WHERE sha256 IN
        (SELECT sha256 FROM asset GROUP BY sha256 HAVING count(distinct book_id)>1)",
        )?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, u64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (hash, size, id) = row?;
            buckets
                .entry(format!("1:{hash}:{size}"))
                .or_default()
                .insert(id);
        }
        for b in books {
            if !b.details.isbn.is_empty() {
                buckets
                    .entry(format!("2:{}", b.details.isbn))
                    .or_default()
                    .insert(b.id.clone());
            }
            let title = normalized(&b.title);
            let author = normalized(&b.primary_author);
            if !title.is_empty() && !author.is_empty() {
                buckets
                    .entry(format!("3:{title}:{author}"))
                    .or_default()
                    .insert(b.id.clone());
            }
        }
        let mut merged: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
        for (reason, ids) in buckets {
            if ids.len() > 1 {
                merged
                    .entry(ids.into_iter().collect())
                    .or_default()
                    .push(reason)
            }
        }
        let decisions = self
            .db
            .prepare("SELECT fingerprint,decision FROM edition_review")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        let mut groups = Vec::new();
        for (ids, evidence) in merged {
            let fingerprint: String =
                Sha256::digest(serde_json::to_vec(&(&ids, &evidence)).map_err(|_| Error::Invalid)?)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
            let reasons = evidence
                .iter()
                .map(|r| match r.as_bytes()[0] {
                    b'1' => format!("Matching file · SHA-256 {}…", &r[2..14]),
                    b'2' => format!("Same ISBN · {}", &r[2..]),
                    _ => "Similar title and primary author".into(),
                })
                .collect();
            let decision = decisions.get(&fingerprint).cloned().unwrap_or_default();
            groups.push(Group {
                ids,
                reasons,
                decision,
                fingerprint,
            });
        }
        groups.sort_by_key(|g| {
            (
                !g.decision.is_empty(),
                !g.reasons[0].starts_with("Matching"),
                !g.reasons[0].starts_with("Same"),
            )
        });
        Ok(groups)
    }
    pub fn review_group(&self, fingerprint: &str, decision: &str) -> Result<()> {
        if !matches!(decision, "" | "related" | "distinct")
            || !self
                .duplicate_groups(&self.library_books()?)?
                .iter()
                .any(|g| g.fingerprint == fingerprint)
        {
            return Err(Error::Invalid);
        }
        if decision.is_empty() {
            self.db.execute(
                "DELETE FROM edition_review WHERE fingerprint=?1",
                [fingerprint],
            )?;
        } else {
            self.db.execute(
                "INSERT OR REPLACE INTO edition_review VALUES(?1,?2)",
                params![fingerprint, decision],
            )?;
        }
        Ok(())
    }
}
