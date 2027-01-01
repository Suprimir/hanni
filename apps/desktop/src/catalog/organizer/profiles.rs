use super::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CollectionStyle {
    pub icon: String,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CollectionProfile {
    pub id: String,
    pub name: String,
    pub style: CollectionStyle,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct ProfileChange {
    pub before: Option<CollectionProfile>,
    pub after: Option<CollectionProfile>,
}

impl ProfileChange {
    pub fn write(&self, db: &Connection, undo: bool) -> Result<()> {
        let (old, new) = if undo {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        let id = &old.as_ref().or(new.as_ref()).ok_or(Error::Invalid)?.id;
        let key = format!("collection:v1:{id}");
        let current: Option<String> = db
            .query_row("SELECT value FROM catalog_meta WHERE key=?1", [&key], |r| {
                r.get(0)
            })
            .optional()?;
        let current = current
            .map(|v| serde_json::from_str::<CollectionProfile>(&v).map_err(|_| Error::Invalid))
            .transpose()?;
        if &current != old {
            return Err(problem("Collection changed. Review again."));
        }
        if let Some(profile) = new {
            db.execute(
                "INSERT OR REPLACE INTO catalog_meta(key,value) VALUES(?1,?2)",
                params![
                    key,
                    serde_json::to_string(profile).map_err(|_| Error::Invalid)?
                ],
            )?;
        } else {
            db.execute("DELETE FROM catalog_meta WHERE key=?1", [key])?;
        }
        Ok(())
    }
}

fn load_profiles(db: &Connection) -> Result<BTreeMap<String, CollectionProfile>> {
    let mut stmt = db.prepare("SELECT value FROM catalog_meta WHERE key GLOB 'collection:v1:*'")?;
    let mut profiles = BTreeMap::new();
    for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
        let profile: CollectionProfile = serde_json::from_str(&row?).map_err(|_| Error::Invalid)?;
        profiles.insert(fold(&profile.name), profile);
    }
    Ok(profiles)
}

// Membership lives on editions. Compute the final set for the entire batch so
// transferring the last member to another edition keeps the same profile.
pub(super) fn retirements(db: &Connection, changes: &[Change]) -> Result<Vec<ProfileChange>> {
    let mut edited = HashSet::new();
    let mut before = HashSet::new();
    let mut after = HashSet::new();
    for c in changes {
        if c.before.details.collections != c.after.details.collections {
            edited.insert(c.before.id.as_str());
            before.extend(c.before.details.collections.iter().map(|n| fold(n)));
            after.extend(c.after.details.collections.iter().map(|n| fold(n)));
        }
    }
    if edited.is_empty() {
        return Ok(Vec::new());
    }
    // A newly used name can have a stale profile from an older metadata edit.
    let mut candidates: HashSet<_> = before.symmetric_difference(&after).cloned().collect();
    if let Some(old) = changes[0].profile.as_ref().and_then(|p| p.before.as_ref()) {
        candidates.remove(&fold(&old.name));
    }
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let mut profiles = load_profiles(db)?;
    profiles.retain(|key, _| candidates.contains(key));
    if profiles.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt =
        db.prepare("SELECT b.id,c.value FROM book b, json_each(b.details,'$.collections') c")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        if !edited.contains(row.get::<_, String>(0)?.as_str()) {
            profiles.remove(&fold(&row.get::<_, String>(1)?));
            if profiles.is_empty() {
                break;
            }
        }
    }
    Ok(profiles
        .into_values()
        .map(|profile| ProfileChange {
            before: Some(profile),
            after: None,
        })
        .collect())
}

fn has_members(db: &Connection, key: &str) -> Result<bool> {
    let mut stmt =
        db.prepare("SELECT c.value FROM book b, json_each(b.details,'$.collections') c")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        if fold(&row.get::<_, String>(0)?) == key {
            return Ok(true);
        }
    }
    Ok(false)
}
/// Forget the look of collections that no longer have books.
pub(in crate::catalog) fn drop_empty_profiles(db: &Connection, names: &[String]) -> Result<()> {
    let mut profiles = load_profiles(db)?;
    for name in names {
        let key = fold(name);
        if let Some(profile) = profiles.remove(&key)
            && !has_members(db, &key)?
        {
            db.execute(
                "DELETE FROM catalog_meta WHERE key='collection:v1:'||?1",
                [&profile.id],
            )?;
        }
    }
    Ok(())
}
impl Catalog {
    pub fn collection_profiles(&self) -> Result<BTreeMap<String, CollectionProfile>> {
        load_profiles(&self.db)
    }
    // Store one shared profile change on the first affected edition for atomic undo.
    pub fn plan_collection(
        &self,
        items: &[(String, Patch)],
        old: &str,
        name: &str,
        style: Option<CollectionStyle>,
    ) -> Result<Plan> {
        let old_key = fold(old);
        let new_key = fold(name);
        let mut before = self.collection_profiles()?.remove(&old_key);
        if before.is_some() && old_key == new_key && !has_members(&self.db, &old_key)? {
            // Reusing an abandoned name creates a fresh identity. The old
            // profile is handled by the same retirement path as metadata edits.
            before = None;
        }
        let after = if name.is_empty() || (old_key != new_key && has_members(&self.db, &new_key)?) {
            // A merge keeps the destination's appearance.
            None
        } else {
            Some(CollectionProfile {
                id: before
                    .as_ref()
                    .map(|p| p.id.clone())
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                name: name.to_owned(),
                style: style
                    .or_else(|| before.as_ref().map(|p| p.style.clone()))
                    .unwrap_or_default(),
            })
        };
        let profile = (before != after).then_some(ProfileChange { before, after });
        let plan = self.plan_changes(items, None, profile)?;
        self.with_shelves(plan, "collection", old, name)
    }
}
