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

impl Catalog {
    pub fn collection_profiles(&self) -> Result<BTreeMap<String, CollectionProfile>> {
        let mut stmt = self
            .db
            .prepare("SELECT value FROM catalog_meta WHERE key GLOB 'collection:v1:*'")?;
        let mut profiles = BTreeMap::new();
        for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
            let profile: CollectionProfile =
                serde_json::from_str(&row?).map_err(|_| Error::Invalid)?;
            profiles.insert(fold(&profile.name), profile);
        }
        Ok(profiles)
    }

    // Store one shared profile change on the first affected edition for atomic undo.
    pub fn plan_collection(
        &self,
        items: &[(String, Patch)],
        old: &str,
        name: &str,
        style: Option<CollectionStyle>,
    ) -> Result<Plan> {
        let mut profiles = self.collection_profiles()?;
        let before = profiles.remove(&fold(old));
        let after = if name.is_empty() || profiles.contains_key(&fold(name)) {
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
        self.plan_changes(items, None, profile)
    }
}
