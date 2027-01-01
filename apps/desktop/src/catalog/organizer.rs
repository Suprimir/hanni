//! Offline edition organization. The database is authoritative; never rewrite an asset.
pub(super) mod embedded;
mod profiles;
mod search;
use super::{Catalog, Error, LibraryBook, Result, restyle::options};
use crate::layout::key;
use base64::prelude::*;
use profiles::ProfileChange;
pub(super) use profiles::drop_empty_profiles;
pub use profiles::{CollectionProfile, CollectionStyle};
use rusqlite::{Connection, OptionalExtension, params};
pub(super) use search::index;
pub use search::{Group, Query, fold};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Details {
    pub series: String,
    pub volume: String,
    pub publisher: String,
    pub year: String,
    pub language: String,
    pub isbn: String,
    pub description: String,
    pub tags: Vec<String>,
    pub collections: Vec<String>,
    pub status: String,
    pub rating: String,
}
pub(super) fn decode(raw: String) -> rusqlite::Result<Details> {
    serde_json::from_str(&raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}
fn problem(message: &str) -> Error {
    Error::Organization(message.into())
}

pub const FIELDS: &[(&str, &str)] = &[
    ("title", "Title"),
    ("author", "Primary author"),
    ("series", "Series"),
    ("volume", "Volume"),
    ("publisher", "Publisher"),
    ("year", "Publication year"),
    ("language", "Language code"),
    ("isbn", "ISBN"),
    ("tags", "Tags"),
    ("collections", "Collections"),
    ("status", "Reading status"),
    ("rating", "Rating"),
    ("favorite", "Favorite"),
    ("description", "Description"),
];
pub type Patch = BTreeMap<String, String>;

fn isbn13(raw: &str) -> Result<String> {
    let s = raw.to_ascii_lowercase().replace([' ', '-'], "");
    let s = s
        .strip_prefix("urn:isbn:")
        .or_else(|| s.strip_prefix("isbn:"))
        .unwrap_or(&s);
    if s.is_empty() && !raw.is_empty() {
        return Err(problem("Enter an ISBN or clear the field."));
    }
    let valid = options::isbn(&json!(s))
        .map_err(|_| problem("Check the ISBN-10 or ISBN-13 digits and checksum."))?;
    if valid.len() == 10 {
        let prefix = format!("978{}", &valid[..9]);
        let sum: u32 = prefix
            .bytes()
            .enumerate()
            .map(|(i, b)| u32::from(b - b'0') * if i % 2 == 0 { 1 } else { 3 })
            .sum();
        return Ok(format!("{prefix}{}", (10 - sum % 10) % 10));
    }
    if !valid.is_empty() && !valid.starts_with("978") && !valid.starts_with("979") {
        return Err(problem("An ISBN-13 must begin with 978 or 979."));
    }
    Ok(valid)
}
fn names(list: &mut Vec<String>, op: &str, value: &str) -> Result<()> {
    if op == "set" {
        list.clear()
    }
    for name in value.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let k = fold(name);
        if name.chars().count() > 200 {
            return Err(problem(
                "Each tag or collection name can contain up to 200 characters.",
            ));
        }
        if op == "remove" {
            list.retain(|s| fold(s) != k)
        } else if !list.iter().any(|s| fold(s) == k) {
            list.push(name.into())
        }
    }
    if list.len() > 100 {
        return Err(problem("Choose up to 100 names per field."));
    }
    Ok(())
}
impl Details {
    pub fn missing(&self, author: &str) -> Vec<&'static str> {
        [
            ("author", author),
            ("language", &self.language),
            ("year", &self.year),
            ("publisher", &self.publisher),
            ("isbn", &self.isbn),
            ("description", &self.description),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.is_empty().then_some(k))
        .collect()
    }
    pub fn values(&self) -> Patch {
        [
            ("series", self.series.clone()),
            ("volume", self.volume.clone()),
            ("publisher", self.publisher.clone()),
            ("year", self.year.clone()),
            ("language", self.language.clone()),
            ("isbn", self.isbn.clone()),
            ("description", self.description.clone()),
            ("status", self.status.clone()),
            ("rating", self.rating.clone()),
            ("tags", self.tags.join(", ")),
            ("collections", self.collections.join(", ")),
        ]
        .into_iter()
        .map(|(k, v)| (k.into(), v))
        .collect()
    }
    fn set(&mut self, k: &str, v: &str) -> Result<()> {
        match k {
            "series" => self.series = v.into(),
            "publisher" => self.publisher = v.into(),
            "description" => self.description = v.into(),
            "volume" => {
                self.volume = options::volume(&json!(v))
                    .map_err(|_| problem("Use a volume number, for example 2 or 2.5."))?
            }
            "language" => {
                self.language = options::language(&json!(v.to_ascii_lowercase().replace('_', "-")))
                    .map_err(|_| problem("Use a language code such as es, en or pt-BR."))?
            }
            "isbn" => self.isbn = isbn13(v)?,
            "year"
                if v.is_empty()
                    || v.len() == 4
                        && v.parse::<u16>().is_ok_and(|y| y > 0)
                        && v.bytes().all(|b| b.is_ascii_digit()) =>
            {
                self.year = v.into()
            }
            "year" => return Err(problem("Enter a four-digit publication year.")),
            "status"
                if matches!(
                    v,
                    "" | "unread" | "reading" | "finished" | "paused" | "abandoned"
                ) =>
            {
                self.status = v.into()
            }
            "rating" if matches!(v, "" | "1" | "2" | "3" | "4" | "5") => self.rating = v.into(),
            "tags" | "add_tags" | "remove_tags" => {
                names(&mut self.tags, k.split_once('_').map_or("set", |p| p.0), v)?
            }
            "collections" | "add_collections" | "remove_collections" => names(
                &mut self.collections,
                k.split_once('_').map_or("set", |p| p.0),
                v,
            )?,
            _ => return Err(problem(&format!("Invalid field or value: {k}."))),
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub title: String,
    pub author: String,
    pub favorite: bool,
    pub details: Details,
    author_count: i64,
    credit: Option<(i64, String)>,
}
impl Snapshot {
    pub fn values(&self) -> Patch {
        let mut fields = self.details.values();
        fields.insert("title".into(), self.title.clone());
        fields.insert("author".into(), self.author.clone());
        fields.insert("favorite".into(), self.favorite.to_string());
        fields
    }
    fn load(db: &Connection, id: &str) -> Result<Self> {
        Ok(db.query_row("SELECT b.title,b.favorite,b.details,c.position,p.id,coalesce(p.display_name,''),
            (SELECT count(*) FROM contribution WHERE book_id=b.id AND role='author')
            FROM book b LEFT JOIN contribution c ON b.id=c.book_id AND c.role='author'
            LEFT JOIN contributor p ON c.contributor_id=p.id WHERE b.id=?1 ORDER BY c.position LIMIT 1",[id],|r|Ok(Self{
                id:id.into(),title:r.get(0)?,favorite:r.get(1)?,details:decode(r.get(2)?)?,
                author_count:r.get(6)?,credit:r.get::<_,Option<i64>>(3)?.zip(r.get(4)?),author:r.get(5)?
            }))?)
    }
    fn apply(&mut self, patch: &Patch) -> Result<()> {
        for (k, raw) in patch {
            let v = raw.trim();
            let limit = match k.as_str() {
                "description" => 20000,
                "title" => 500,
                "author" => 200,
                k if k.ends_with("tags") || k.ends_with("collections") => 20200,
                _ => 300,
            };
            if v.chars().count() > limit
                || v.chars().any(|c| {
                    c.is_control() && !(k == "description" && matches!(c, '\r' | '\n' | '\t'))
                })
            {
                return Err(problem(&format!(
                    "Check {k}: maximum {limit} characters, no control codes."
                )));
            }
            match k.as_str() {
                "title" if !v.is_empty() => self.title = v.into(),
                "title" => return Err(problem("Title cannot be blank.")),
                "author" => self.author = v.into(),
                "favorite" => self.favorite = v.parse().map_err(|_| Error::Invalid)?,
                _ => self.details.set(k, v)?,
            }
        }
        if self.details.series.is_empty() && !self.details.volume.is_empty() {
            return Err(problem(
                "Enter a series for this volume, or clear the volume.",
            ));
        }
        Ok(())
    }
    fn write(&self, db: &Connection) -> Result<()> {
        let extra = serde_json::to_string(&self.details).map_err(|_| Error::Invalid)?;
        db.execute("UPDATE book SET title=?2,sort_title=?3,favorite=?4,details=?5,updated_at=unixepoch(),sidecar_stale=1 WHERE id=?1",
            params![self.id,self.title,key(&self.title),self.favorite,extra])?;
        Ok(())
    }
}

/// A library-only thumbnail. Keep image data out of book lists and ordinary edits.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryCover(String);

impl LibraryCover {
    pub fn from_image(image: &image::RgbaImage) -> Result<Self> {
        if image.width() == 0 || image.height() == 0 || image.width() > 380 || image.height() > 570
        {
            return Err(Error::Invalid);
        }
        let mut png = std::io::Cursor::new(Vec::new());
        image
            .write_to(&mut png, image::ImageFormat::Png)
            .map_err(|_| Error::Invalid)?;
        Ok(Self(BASE64_STANDARD.encode(png.into_inner())))
    }

    pub fn png(&self) -> Result<Vec<u8>> {
        BASE64_STANDARD.decode(&self.0).map_err(|_| Error::Invalid)
    }

    fn load(db: &Connection, id: &str) -> Result<Option<Self>> {
        Ok(db
            .query_row(
                "SELECT value FROM catalog_meta WHERE key=?1",
                [format!("cover:v1:{id}")],
                |row| row.get(0).map(Self),
            )
            .optional()?)
    }
}

#[derive(PartialEq, Serialize, Deserialize)]
struct CoverChange {
    before: Option<LibraryCover>,
    after: Option<LibraryCover>,
}

impl std::fmt::Debug for CoverChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoverChange").finish_non_exhaustive()
    }
}

impl CoverChange {
    fn write(&self, db: &Connection, id: &str, undo: bool) -> Result<()> {
        let (old, new) = if undo {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        if LibraryCover::load(db, id)?.as_ref() != old.as_ref() {
            return Err(problem("Cover changed since review. Preview again."));
        }
        let key = format!("cover:v1:{id}");
        match new {
            Some(cover) => db.execute(
                "INSERT OR REPLACE INTO catalog_meta(key,value) VALUES(?1,?2)",
                params![key, cover.0],
            )?,
            None => db.execute("DELETE FROM catalog_meta WHERE key=?1", [key])?,
        };
        Ok(())
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct ShelfChange {
    name: String,
    before: String,
    after: String,
}

impl ShelfChange {
    fn write(&self, db: &Connection, undo: bool) -> Result<()> {
        let (from, to) = if undo {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        if db.execute(
            "UPDATE saved_search SET query=?1 WHERE name_key=?2 AND query=?3",
            params![to, key(&self.name), from],
        )? != 1
        {
            return Err(problem(
                "A smart shelf changed since this edit. Check its search and try again.",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shelves: Vec<ShelfChange>,
    before: Snapshot,
    after: Snapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cover: Option<CoverChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile: Option<ProfileChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retired: Vec<ProfileChange>,
}
impl Change {
    fn profile_only(&self) -> bool {
        self.profile.is_some() && self.before == self.after && self.cover.is_none()
    }
    pub fn before(&self) -> &Snapshot {
        &self.before
    }
    pub fn after(&self) -> &Snapshot {
        &self.after
    }
    pub fn differences(&self) -> Vec<(&'static str, String, String)> {
        let a = self.before.values();
        let b = self.after.values();
        let mut diff: Vec<_> = FIELDS
            .iter()
            .filter(|(k, _)| a[*k] != b[*k])
            .map(|(k, label)| (*label, a[*k].clone(), b[*k].clone()))
            .collect();
        if let Some(cover) = &self.cover {
            let old = if cover.before.is_some() {
                "Custom image"
            } else {
                "Original"
            };
            let new = if cover.after.is_some() {
                "New image"
            } else {
                "Original"
            };
            diff.push(("Cover", old.into(), new.into()));
        }
        for shelf in &self.shelves {
            diff.push((
                "Smart shelf",
                format!("{} · {}", shelf.name, shelf.before),
                format!("{} · {}", shelf.name, shelf.after),
            ));
        }
        for profile in self.profile.iter().chain(&self.retired) {
            let describe = |p: &Option<CollectionProfile>| {
                p.as_ref()
                    .map(|p| {
                        format!(
                            "{} · {} {}",
                            p.name,
                            if p.style.icon.is_empty() {
                                "Folder"
                            } else {
                                &p.style.icon
                            },
                            if p.style.color.is_empty() {
                                "Neutral"
                            } else {
                                &p.style.color
                            }
                        )
                    })
                    .unwrap_or_default()
            };
            diff.push((
                "Collection appearance",
                describe(&profile.before),
                describe(&profile.after),
            ));
        }
        diff
    }
    pub fn cover_changed(&self) -> bool {
        self.cover.is_some()
    }
}
#[derive(Debug)]
pub struct Plan(Vec<Change>);
impl Plan {
    pub fn changes(&self) -> &[Change] {
        &self.0
    }
}
fn history(db: &Connection) -> Result<Option<Vec<Change>>> {
    let row: Option<String> = db
        .query_row(
            "SELECT changes FROM edit_history ORDER BY seq DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    row.map(|s| serde_json::from_str(&s).map_err(|_| Error::Invalid))
        .transpose()
}

impl Catalog {
    pub fn details(&self, id: &str) -> Result<Details> {
        Ok(self
            .db
            .query_row("SELECT details FROM book WHERE id=?1", [id], |r| {
                decode(r.get(0)?)
            })?)
    }
    pub fn plan_edits(&self, items: &[(String, Patch)]) -> Result<Plan> {
        self.plan_changes(items, None, None)
    }
    /// Only global sidebar operations rename references. Editing a book's
    /// membership or deleting a label must not change the saved filter.
    pub fn plan_relabel(
        &self,
        items: &[(String, Patch)],
        field: &str,
        old: &str,
        new: &str,
    ) -> Result<Plan> {
        match field {
            "collection" => self.plan_collection(items, old, new, None),
            "tag" | "series" => self.with_shelves(self.plan_edits(items)?, field, old, new),
            _ => Err(Error::Invalid),
        }
    }
    fn with_shelves(&self, mut plan: Plan, field: &str, old: &str, new: &str) -> Result<Plan> {
        if new.is_empty() || old == new {
            return Ok(plan);
        }
        let old_key = fold(old);
        for (name, before) in self.saved_searches()? {
            if let Some(after) = search::relabel(&before, field, &old_key, new) {
                if after.len() > 2048 {
                    return Err(problem(
                        "This rename would make a smart shelf search too long. Shorten its search first.",
                    ));
                }
                plan.0[0].shelves.push(ShelfChange {
                    name,
                    before,
                    after,
                });
            }
        }
        Ok(plan)
    }
    pub fn library_cover(&self, id: &str) -> Result<Option<LibraryCover>> {
        LibraryCover::load(&self.db, id)
    }
    pub fn plan_cover_edit(
        &self,
        id: &str,
        patch: Patch,
        image: Option<LibraryCover>,
    ) -> Result<Plan> {
        let before = self.library_cover(id)?;
        let cover = (before != image).then_some(CoverChange {
            before,
            after: image,
        });
        self.plan_changes(&[(id.to_owned(), patch)], cover, None)
    }
    fn plan_changes(
        &self,
        items: &[(String, Patch)],
        mut cover: Option<CoverChange>,
        mut profile: Option<ProfileChange>,
    ) -> Result<Plan> {
        let mut seen = HashSet::new();
        let mut changes = Vec::new();
        for (id, patch) in items {
            if !seen.insert(id) {
                return Err(Error::Invalid);
            }
            let before = Snapshot::load(&self.db, id)?;
            let mut after = before.clone();
            after.apply(patch)?;
            if !before.author.is_empty() && after.author.is_empty() && before.author_count > 1 {
                return Err(problem(
                    "This edition has several authors. Replace its primary credit rather than clearing it.",
                ));
            }
            if before != after || cover.is_some() || profile.is_some() {
                changes.push(Change {
                    before,
                    after,
                    cover: cover.take(),
                    profile: profile.take(),
                    retired: Vec::new(),
                    shelves: Vec::new(),
                })
            }
        }
        if changes.is_empty() {
            return Err(problem("No changes detected."));
        }
        changes[0].retired = profiles::retirements(&self.db, &changes)?;
        Ok(Plan(changes))
    }
    fn refresh_changes(&self, changes: &[Change]) -> Result<usize> {
        let mut failed = false;
        for c in changes {
            if c.profile_only() {
                continue;
            }
            failed |= self.refresh(&c.before.id).is_err();
        }
        if failed {
            return Err(problem(
                "Changes saved. Some recovery files need attention. Run Library check.",
            ));
        }
        Ok(changes.len())
    }
    pub fn commit_edits(&mut self, mut plan: Plan) -> Result<usize> {
        let tx = self.db.transaction()?;
        let first = plan.0.first().ok_or(Error::Invalid)?;
        if profiles::retirements(&tx, &plan.0)? != first.retired {
            return Err(problem("Collection membership changed. Preview again."));
        }
        for c in &mut plan.0 {
            let id = &c.before.id;
            if Snapshot::load(&tx, id)? != c.before {
                return Err(problem("Details changed since review. Preview again."));
            }
            if let Some(cover) = &c.cover {
                cover.write(&tx, id, false)?;
            }
            for shelf in &c.shelves {
                shelf.write(&tx, false)?;
            }
            for profile in c.profile.iter().chain(&c.retired) {
                profile.write(&tx, false)?;
            }
            if !c.profile_only() {
                c.after.write(&tx)?;
            }
            if c.after.author != c.before.author {
                Self::change_author(&tx, id, &c.after.author)?;
                c.after = Snapshot::load(&tx, id)?;
            }
        }
        tx.execute(
            "INSERT INTO edit_history(changes) VALUES(?1)",
            [serde_json::to_string(&plan.0).map_err(|_| Error::Invalid)?],
        )?;
        tx.execute("DELETE FROM edit_history WHERE seq NOT IN (SELECT seq FROM edit_history ORDER BY seq DESC LIMIT 10)",[])?;
        tx.commit()?;
        self.refresh_changes(&plan.0)
    }
    pub fn last_edit(&self) -> Result<Option<Plan>> {
        Ok(history(&self.db)?.map(Plan))
    }
    pub fn undo_edits(&mut self, reviewed: Plan) -> Result<usize> {
        let tx = self.db.transaction()?;
        let changes = history(&tx)?.ok_or_else(|| problem("No edits to undo."))?;
        if reviewed.0 != changes {
            return Err(problem(
                "Something else was saved after this edit, so it can no longer be undone.",
            ));
        }
        for c in &changes {
            let id = &c.before.id;
            // A style-only change uses an edition as its history anchor, but
            // only ProfileChange::write needs to check for conflicting edits.
            if !c.profile_only() && Snapshot::load(&tx, id)? != c.after {
                return Err(problem(
                    "The book changed after this edit, so it can no longer be undone.",
                ));
            }
            if let Some(cover) = &c.cover {
                cover.write(&tx, id, true)?;
            }
            for shelf in &c.shelves {
                shelf.write(&tx, true)?;
            }
            for profile in c.profile.iter().chain(&c.retired) {
                profile.write(&tx, true)?;
            }
            if !c.profile_only() {
                c.before.write(&tx)?;
            }
            if c.before.credit != c.after.credit {
                if let Some((pos, _)) = &c.after.credit {
                    tx.execute(
                        "DELETE FROM contribution WHERE book_id=?1 AND position=?2",
                        params![id, pos],
                    )?;
                }
                if let Some((pos, person)) = &c.before.credit {
                    tx.execute("INSERT INTO contribution(book_id,position,contributor_id,role) VALUES(?1,?2,?3,'author')",params![id,pos,person])?;
                }
            }
        }
        tx.execute(
            "DELETE FROM edit_history WHERE seq=(SELECT max(seq) FROM edit_history)",
            [],
        )?;
        tx.commit()?;
        self.refresh_changes(&changes)
    }
    pub fn save_search(&self, name: &str, query: Option<&str>) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.len() > 160 || name.chars().any(char::is_control) {
            return Err(problem("Choose a short name for this search."));
        }
        if let Some(q) = query {
            if q.trim().is_empty() || q.len() > 2048 {
                return Err(problem("Enter a search of up to 2048 bytes."));
            }
            self.db.execute(
                "INSERT OR REPLACE INTO saved_search VALUES(?1,?2,?3)",
                params![key(name), name, q.trim()],
            )?;
        } else {
            self.db
                .execute("DELETE FROM saved_search WHERE name_key=?1", [key(name)])?;
        }
        Ok(())
    }
    pub fn saved_searches(&self) -> Result<Vec<(String, String)>> {
        Ok(self
            .db
            .prepare("SELECT name,query FROM saved_search ORDER BY name_key")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
}
