//! M6: verify user-visible results across catalog transactions and restarts.
use hanni_desktop::catalog::{
    Catalog, ImportOutcome,
    advanced::Request,
    organizer::{Patch, Query},
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{fs, path::Path, sync::atomic::AtomicBool};
use tempfile::tempdir;

fn import(db: &mut Catalog, path: &Path, bytes: &[u8]) -> String {
    fs::write(path, bytes).unwrap();
    let plan = db.plan_import(path).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!("unexpected duplicate")
    };
    id
}
fn patch(fields: &[(&str, &str)]) -> Patch {
    fields
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}
fn apply(db: &mut Catalog, id: &str, fields: &[(&str, &str)]) {
    let p = db.plan_edits(&[(id.to_string(), patch(fields))]).unwrap();
    assert_eq!(db.commit_edits(p).unwrap(), 1)
}
fn sidecar(db: &Catalog, id: &str) -> Value {
    serde_json::from_slice(
        &fs::read(db.asset_path(id).unwrap().with_file_name("metadata.json")).unwrap(),
    )
    .unwrap()
}

#[test]
fn review_is_atomic_stale_safe_and_undo_preserves_original_credits() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let a = import(&mut db, &dir.path().join("One.txt"), b"First work.");
    let b = import(&mut db, &dir.path().join("Two.txt"), b"Second work.");
    let person = db.add_contributor(&a, "A. River", "author").unwrap();
    db.credit_existing(&b, &person, "author").unwrap();
    db.add_contributor(&b, "Engineer", "editor").unwrap();
    let before = sidecar(&db, &b);
    let path = db.asset_path(&a).unwrap();
    let p = patch(&[
        ("author", "New author"),
        ("tags", "Ocean, Sea, OCEAN"),
        ("collections", "Reading club, Summer"),
        ("series", "Coast"),
        ("volume", "2.5"),
        ("rating", "5"),
        ("status", "reading"),
        ("favorite", "true"),
    ]);
    let edits = [(a.clone(), p.clone()), (b.clone(), p)];
    let plan = db.plan_edits(&edits).unwrap();
    assert_eq!(plan.changes().len(), 2);
    assert_eq!(sidecar(&db, &b), before);
    db.rename(&b, "Changed").unwrap();
    assert!(db.commit_edits(plan).is_err());
    assert!(db.details(&a).unwrap().tags.is_empty());
    assert!(db.last_edit().unwrap().is_none());
    let plan = db.plan_edits(&edits).unwrap();
    db.commit_edits(plan).unwrap();
    assert_eq!(sidecar(&db, &b)["details"]["tags"], json!(["Ocean", "Sea"]));
    assert_eq!(db.verified_path(&a).unwrap(), path);
    assert_eq!(fs::read(&path).unwrap(), b"First work.");
    drop(db);
    let mut db = Catalog::open(&root).unwrap();
    assert_eq!(db.last_edit().unwrap().unwrap().changes().len(), 2);
    assert_eq!(db.undo_edits(db.last_edit().unwrap().unwrap()).unwrap(), 2);
    assert_eq!(sidecar(&db, &b)["contributors"], before["contributors"]);
    assert_eq!(sidecar(&db, &b)["title"], "Changed");
    assert_eq!(
        sidecar(&db, &a)["contributors"][0]["contributor_id"],
        person
    );
    assert!(db.details(&a).unwrap().series.is_empty());
    assert!(db.last_edit().unwrap().is_none());
}

#[test]
fn queries_shelves_and_list_operations_follow_later_edits() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let id = import(
        &mut db,
        &dir.path().join("La bahía.txt"),
        b"Title and prose.",
    );
    apply(
        &mut db,
        &id,
        &[
            ("author", "Muñoz"),
            ("tags", "Luz, Río"),
            ("collections", "Club de lectura"),
            ("language", "es-MX"),
            ("year", "1999"),
            ("rating", "4"),
            ("series", "Faros"),
            ("volume", "10.5"),
            ("description", "Libros del mar"),
        ],
    );
    let q = "bahia author:munoz collection:\"Club de lectura\" tag:rio year:<2000 rating:>=4 -status:finished lang:es format:txt volume:>10";
    db.save_search("Next", Some(q)).unwrap();
    drop(db);
    let mut db = Catalog::open(&root).unwrap();
    let b = &db.library_books().unwrap()[0];
    assert!(Query::new(&db.saved_searches().unwrap()[0].1).matches(b));
    assert!(Query::new("format:pdf | description:\"del mar\" missing:isbn").matches(b));
    assert!(!Query::new("tag:ri").matches(b));
    assert!(!Query::new("favorite:true | missing:author").matches(b));
    apply(
        &mut db,
        &id,
        &[
            ("add_tags", "LUZ, Agüita"),
            ("remove_tags", "RÍO"),
            ("status", "finished"),
        ],
    );
    let b = &db.library_books().unwrap()[0];
    assert_eq!(b.details.tags, ["Luz", "Agüita"]);
    assert!(!Query::new(q).matches(b));
    db.save_search("next", None).unwrap();
    assert!(db.saved_searches().unwrap().is_empty());
    let previous = db.last_edit().unwrap().unwrap();
    apply(&mut db, &id, &[("year", "2002")]);
    assert!(db.undo_edits(previous).is_err());
    assert_eq!(db.details(&id).unwrap().year, "2002");
    db.rename(&id, "Later edit").unwrap();
    assert!(db.undo_edits(db.last_edit().unwrap().unwrap()).is_err());
    assert_eq!(db.details(&id).unwrap().status, "finished");
}

#[test]
fn isbn_and_title_are_evidence_not_identity_and_review_is_reversible() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let a = import(&mut db, &dir.path().join("A.txt"), b"First edition.");
    let b = import(&mut db, &dir.path().join("B.txt"), b"Second edition.");
    let c = import(&mut db, &dir.path().join("C.txt"), b"Unrelated.");
    apply(
        &mut db,
        &a,
        &[
            ("title", "El Río!"),
            ("author", "Luis"),
            ("isbn", "0-306-40615-2"),
        ],
    );
    apply(
        &mut db,
        &b,
        &[
            ("title", "EL RIO"),
            ("author", "Luís"),
            ("isbn", "9780306406157"),
        ],
    );
    apply(&mut db, &c, &[("title", "El río"), ("author", "Other")]);
    assert_eq!(db.details(&a).unwrap().isbn, "9780306406157");
    let groups = db.duplicate_groups(&db.library_books().unwrap()).unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].reasons.len(), 2);
    assert!(!groups[0].ids.contains(&c));
    let fingerprint = &groups[0].fingerprint;
    db.review_group(fingerprint, "related").unwrap();
    drop(db);
    let mut db = Catalog::open(&root).unwrap();
    assert_eq!(
        db.duplicate_groups(&db.library_books().unwrap()).unwrap()[0].decision,
        "related"
    );
    db.review_group(fingerprint, "distinct").unwrap();
    db.review_group(fingerprint, "").unwrap();
    apply(&mut db, &b, &[("isbn", ""), ("title", "Something else")]);
    assert!(
        db.duplicate_groups(&db.library_books().unwrap())
            .unwrap()
            .is_empty()
    );
    assert!(db.review_group(fingerprint, "distinct").is_err());
    for id in [a, b, c] {
        db.verified_path(&id).unwrap();
    }
}

#[test]
fn invalid_values_cannot_partially_apply() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("lib")).unwrap();
    let id = import(&mut db, &dir.path().join("Data.txt"), b"Some words");
    for pair in [
        ("rating", "6"),
        ("year", "18000"),
        ("volume", "1"),
        ("language", "english"),
        ("isbn", "9780306406158"),
        ("status", "huh"),
        ("title", " "),
        ("bogus", "test"),
    ] {
        assert!(
            db.plan_edits(&[(id.clone(), patch(&[("tags", "bad"), pair]))])
                .is_err(),
            "{pair:?}"
        );
    }
    assert!(db.details(&id).unwrap().tags.is_empty());
    assert!(db.last_edit().unwrap().is_none());
}

#[test]
fn library_metadata_reaches_conversion_and_local_enrichment_respects_overrides() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("source")).unwrap();
    let id = import(
        &mut db,
        &dir.path().join("Islands.txt"),
        b"Chapter 1\n\nThe ship was back.",
    );
    apply(
        &mut db,
        &id,
        &[
            ("author", "Pilot"),
            ("isbn", "0306406152"),
            ("publisher", "River"),
            ("language", "en"),
            ("year", "2020"),
            ("series", "The bay"),
            ("volume", "2"),
            ("tags", "Water, Sea"),
            ("description", "A journey"),
            ("collections", "Private shelf"),
        ],
    );
    let r = Request {
        book: id,
        target: "epub".into(),
        options: json!({"use_library":true}),
        ..Default::default()
    };
    let out = db.prepare(&r, &AtomicBool::new(false)).unwrap();
    let mut other = Catalog::open(&dir.path().join("destination")).unwrap();
    let copy = import(&mut other, &dir.path().join("Book.epub"), out.bytes());
    let d = other.details(&copy).unwrap();
    assert_eq!(
        (&d.isbn, &d.publisher, &d.year),
        (
            &"9780306406157".to_string(),
            &"River".to_string(),
            &"2020".to_string()
        )
    );
    assert_eq!(d.series, "The bay");
    assert_eq!(d.volume, "2");
    assert_eq!(d.tags, ["Water", "Sea"]);
    assert!(d.collections.is_empty());
    apply(&mut other, &copy, &[("publisher", "Local"), ("isbn", "")]);
    assert!(matches!(
        other.scan_metadata(std::slice::from_ref(&copy), |n| n == 0),
        Err(hanni_desktop::catalog::Error::Cancelled)
    ));
    assert!(other.details(&copy).unwrap().isbn.is_empty());
    let plan = other.plan_enrichment(std::slice::from_ref(&copy)).unwrap();
    assert_eq!(plan.changes()[0].differences().len(), 1);
    other.commit_edits(plan).unwrap();
    assert_eq!(other.details(&copy).unwrap().publisher, "Local");
    assert_eq!(other.details(&copy).unwrap().isbn, "9780306406157");
}

#[test]
fn v9_upgrade_duplicate_file_hash_and_sidecar_recovery() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let a = import(&mut db, &dir.path().join("A.txt"), b"Shared bytes");
    let b = import(&mut db, &dir.path().join("B.txt"), b"Other bytes!");
    let pa = db.verified_path(&a).unwrap();
    let pb = db.verified_path(&b).unwrap();
    drop(db);
    fs::copy(&pa, &pb).unwrap();
    let c = Connection::open(root.join("library.db")).unwrap();
    c.execute_batch("DROP INDEX book_isbn; ALTER TABLE book DROP COLUMN details; DROP TABLE saved_search; DROP TABLE edition_review; DROP TABLE edit_history; PRAGMA user_version=9;").unwrap();
    c.execute(
        "UPDATE asset SET sha256=(SELECT sha256 FROM asset WHERE book_id=?1) WHERE book_id=?2",
        [&a, &b],
    )
    .unwrap();
    drop(c);
    let mut db = Catalog::open(&root).unwrap();
    let g = db.duplicate_groups(&db.library_books().unwrap()).unwrap();
    assert!(g[0].reasons[0].contains("SHA-256"));
    let file = pa.with_file_name("metadata.json");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    let p = db
        .plan_edits(&[(a.clone(), patch(&[("publisher", "Local")]))])
        .unwrap();
    assert!(db.commit_edits(p).is_err());
    fs::remove_dir(&file).unwrap();
    drop(db);
    let db = Catalog::open(&root).unwrap();
    assert_eq!(sidecar(&db, &a)["details"]["publisher"], "Local");
    assert_eq!(
        fs::read(db.verified_path(&b).unwrap()).unwrap(),
        b"Shared bytes"
    );
}

#[test]
fn library_cover_is_reviewed_saved_and_undone_with_edition_edits() {
    use hanni_desktop::catalog::organizer::LibraryCover;
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let id = import(&mut db, &dir.path().join("A.txt"), b"Original text");
    let img = image::RgbaImage::from_pixel(45, 70, image::Rgba([12, 98, 50, 255]));
    let cover = LibraryCover::from_image(&img).unwrap();
    let plan = db
        .plan_cover_edit(&id, patch(&[("title", "Renamed")]), Some(cover.clone()))
        .unwrap();
    assert!(
        plan.changes()[0]
            .differences()
            .iter()
            .any(|(k, ..)| *k == "Cover")
    );
    assert!(db.library_cover(&id).unwrap().is_none());
    db.commit_edits(plan).unwrap();
    drop(db);
    let mut db = Catalog::open(&root).unwrap();
    let bytes = db.library_cover(&id).unwrap().unwrap().png().unwrap();
    assert_eq!(image::load_from_memory(&bytes).unwrap().to_rgba8(), img);
    let stale = db
        .plan_cover_edit(&id, patch(&[("title", "Stale")]), None)
        .unwrap();
    let restore = db.plan_cover_edit(&id, Patch::new(), None).unwrap();
    db.commit_edits(restore).unwrap();
    assert!(db.commit_edits(stale).is_err());
    assert!(db.library_cover(&id).unwrap().is_none());
    assert_eq!(db.library_books().unwrap()[0].title, "Renamed");
    db.undo_edits(db.last_edit().unwrap().unwrap()).unwrap();
    assert!(db.library_cover(&id).unwrap() == Some(cover));
    db.undo_edits(db.last_edit().unwrap().unwrap()).unwrap();
    assert!(db.library_cover(&id).unwrap().is_none());
    assert_eq!(db.library_books().unwrap()[0].title, "A");
    assert_eq!(
        fs::read(db.verified_path(&id).unwrap()).unwrap(),
        b"Original text"
    );
}

#[test]
fn collection_style_survives_restart_and_undo_without_editing_book_metadata() {
    use hanni_desktop::catalog::organizer::CollectionStyle;
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let id = import(&mut db, &dir.path().join("One.txt"), b"One.");
    apply(&mut db, &id, &[("collections", "Manga, Favorites")]);
    let metadata = sidecar(&db, &id);
    let items = [(id.clone(), Patch::new())];
    let style = CollectionStyle {
        icon: "Flower".into(),
        color: "Pink".into(),
    };
    let plan = db
        .plan_collection(&items, "Manga", "Manga", Some(style.clone()))
        .unwrap();
    db.commit_edits(plan).unwrap();
    drop(db);
    let mut db = Catalog::open(&root).unwrap();
    assert_eq!(db.collection_profiles().unwrap()["manga"].style, style);
    let reset = db
        .plan_collection(&items, "Manga", "Manga", Some(Default::default()))
        .unwrap();
    db.commit_edits(reset).unwrap();
    assert_eq!(
        db.collection_profiles().unwrap()["manga"].style,
        CollectionStyle::default()
    );
    db.undo_edits(db.last_edit().unwrap().unwrap()).unwrap();
    assert_eq!(db.collection_profiles().unwrap()["manga"].style, style);
    db.undo_edits(db.last_edit().unwrap().unwrap()).unwrap();
    assert!(db.collection_profiles().unwrap().is_empty());
    assert_eq!(sidecar(&db, &id), metadata);
    assert_eq!(db.details(&id).unwrap().collections, ["Manga", "Favorites"]);
}

#[test]
fn metadata_edits_retire_only_empty_profiles_and_undo_restores_them() {
    use hanni_desktop::catalog::organizer::CollectionStyle;
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let a = import(&mut db, &dir.path().join("One.txt"), b"First book.");
    let b = import(&mut db, &dir.path().join("Two.txt"), b"Second book.");
    let style = |icon: &str| {
        Some(CollectionStyle {
            icon: icon.into(),
            color: "Pink".into(),
        })
    };
    for name in ["Manga", "Art", "Shared"] {
        let items = [(a.clone(), patch(&[("add_collections", name)]))];
        let plan = db
            .plan_collection(&items, name, name, style("Heart"))
            .unwrap();
        db.commit_edits(plan).unwrap();
    }
    apply(&mut db, &b, &[("collections", "SHARED")]);
    let original = db.collection_profiles().unwrap();
    apply(&mut db, &a, &[("collections", "Other")]);
    let profiles = db.collection_profiles().unwrap();
    assert_eq!(profiles.keys().collect::<Vec<_>>(), ["shared"]);
    assert_eq!(profiles["shared"], original["shared"]);
    let items = [(a.clone(), patch(&[("collections", "Manga")]))];
    let plan = db
        .plan_collection(&items, "Other", "Manga", style("Sword"))
        .unwrap();
    db.commit_edits(plan).unwrap();
    assert_eq!(
        db.collection_profiles().unwrap()["manga"].style.icon,
        "Sword"
    );
    for _ in 0..2 {
        db.undo_edits(db.last_edit().unwrap().unwrap()).unwrap();
    }
    assert_eq!(db.collection_profiles().unwrap(), original);
    let items = [
        (a, patch(&[("remove_collections", "shared")])),
        (b, patch(&[("collections", "")])),
    ];
    let plan = db.plan_edits(&items).unwrap();
    db.commit_edits(plan).unwrap();
    assert!(!db.collection_profiles().unwrap().contains_key("shared"));
    db.undo_edits(db.last_edit().unwrap().unwrap()).unwrap();
    assert_eq!(db.collection_profiles().unwrap(), original);
}

#[test]
fn rename_replaces_an_orphan_left_by_an_older_catalog() {
    use hanni_desktop::catalog::organizer::{CollectionProfile, CollectionStyle};
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let id = import(&mut db, &dir.path().join("One.txt"), b"First book.");
    apply(&mut db, &id, &[("collections", "Other")]);
    let orphan = CollectionProfile {
        id: uuid::Uuid::new_v4().to_string(),
        name: "Manga".into(),
        style: CollectionStyle::default(),
    };
    Connection::open(root.join("library.db"))
        .unwrap()
        .execute(
            "INSERT INTO catalog_meta(key,value) VALUES(?1,?2)",
            [
                format!("collection:v1:{}", orphan.id),
                serde_json::to_string(&orphan).unwrap(),
            ],
        )
        .unwrap();
    let items = [(id, patch(&[("collections", "Manga")]))];
    let style = CollectionStyle {
        icon: "Sword".into(),
        color: "Blue".into(),
    };
    let plan = db
        .plan_collection(&items, "Other", "Manga", Some(style.clone()))
        .unwrap();
    db.commit_edits(plan).unwrap();
    let profiles = db.collection_profiles().unwrap();
    assert_eq!(profiles["manga"].style, style);
    assert_ne!(profiles["manga"].id, orphan.id);
    let count: i64 = Connection::open(root.join("library.db"))
        .unwrap()
        .query_row(
            "SELECT count(*) FROM catalog_meta WHERE key GLOB 'collection:v1:*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn undoing_only_the_icon_preserves_a_later_favorite() {
    use hanni_desktop::catalog::organizer::CollectionStyle;
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let id = import(&mut db, &dir.path().join("One.txt"), b"First book.");
    let items = [(id.clone(), patch(&[("collections", "Manga")]))];
    let create = db
        .plan_collection(&items, "Manga", "Manga", Some(Default::default()))
        .unwrap();
    db.commit_edits(create).unwrap();
    let original = db.collection_profiles().unwrap();
    let style = CollectionStyle {
        icon: "Flower".into(),
        color: "Pink".into(),
    };
    let edit = db
        .plan_collection(&[(id.clone(), Patch::new())], "Manga", "Manga", Some(style))
        .unwrap();
    db.commit_edits(edit).unwrap();
    db.set_favorite(&id, true).unwrap();
    let saved = sidecar(&db, &id);
    db.undo_edits(db.last_edit().unwrap().unwrap()).unwrap();
    assert_eq!(db.collection_profiles().unwrap(), original);
    assert!(db.library_books().unwrap()[0].favorite);
    assert_eq!(sidecar(&db, &id), saved);
    // The earlier creation actually changed the book, so it still needs the guard.
    assert!(db.undo_edits(db.last_edit().unwrap().unwrap()).is_err());
    assert_eq!(db.details(&id).unwrap().collections, ["Manga"]);
}

#[test]
fn shelf_follows_global_renames_and_undo_restores_the_original_expression() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let a = import(&mut db, &dir.path().join("A.txt"), b"One.");
    let b = import(&mut db, &dir.path().join("B.txt"), b"Two.");
    apply(
        &mut db,
        &a,
        &[
            ("collections", "Club del Mar"),
            ("tags", "Río"),
            ("series", "Faros"),
            ("rating", "5"),
        ],
    );
    apply(&mut db, &b, &[("collections", "Reserva")]);
    let q = r#"collection:"Club del Mar"  TAG:rio series:Faros rating:>=4 | title:"tag:rio" -tag:Río tag:rios"#;
    db.save_search("Pendientes", Some(q)).unwrap();
    let items = [(a.clone(), patch(&[("collections", "Reserva")]))];
    let plan = db
        .plan_collection(&items, "Club del Mar", "Reserva", None)
        .unwrap();
    assert_eq!(db.saved_searches().unwrap()[0].1, q);
    db.commit_edits(plan).unwrap();
    for (field, k, old, new) in [
        ("tag", "tags", "Río", r#"Isla "A" \ B"#),
        ("series", "series", "Faros", "Luces del sur"),
    ] {
        let items = [(a.clone(), patch(&[(k, new)]))];
        let plan = db.plan_relabel(&items, field, old, new).unwrap();
        db.commit_edits(plan).unwrap();
    }
    drop(db);
    let mut db = Catalog::open(&root).unwrap();
    let raw = &db.saved_searches().unwrap()[0].1;
    assert_eq!(
        raw,
        r#"collection:"Reserva"  TAG:"Isla \"A\" \\ B" series:"Luces del sur" rating:>=4 | title:"tag:rio" -tag:"Isla \"A\" \\ B" tag:rios"#
    );
    let query = Query::new(raw);
    let books = db.library_books().unwrap();
    assert!(query.matches(books.iter().find(|x| x.id == a).unwrap()));
    assert!(!query.matches(books.iter().find(|x| x.id == b).unwrap()));
    for _ in 0..3 {
        db.undo_edits(db.last_edit().unwrap().unwrap()).unwrap();
    }
    assert_eq!(db.saved_searches().unwrap()[0].1, q);
    assert_eq!(db.details(&a).unwrap().collections, ["Club del Mar"]);
    assert_eq!(db.details(&b).unwrap().collections, ["Reserva"]);
}

#[test]
fn shelf_changes_are_atomic_and_do_not_follow_individual_edits_or_deletion() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let id = import(&mut db, &dir.path().join("One.txt"), b"One.");
    db.save_search("A", Some("tag:old")).unwrap();
    apply(&mut db, &id, &[("tags", "Old")]);
    apply(&mut db, &id, &[("tags", "New")]);
    assert_eq!(db.saved_searches().unwrap()[0].1, "tag:old");
    db.save_search("A", Some("tag:New")).unwrap();
    let plan = |db: &Catalog, new: &str| {
        db.plan_relabel(&[(id.clone(), patch(&[("tags", new)]))], "tag", "New", new)
            .unwrap()
    };
    let stale = plan(&db, "Updated");
    db.save_search("A", Some("favorite:true")).unwrap();
    assert!(db.commit_edits(stale).is_err());
    assert_eq!(db.details(&id).unwrap().tags, ["New"]);
    db.save_search("A", Some("tag:New")).unwrap();
    db.commit_edits(plan(&db, "Updated")).unwrap();
    db.save_search("A", Some("favorite:true")).unwrap();
    assert!(db.undo_edits(db.last_edit().unwrap().unwrap()).is_err());
    assert_eq!(db.saved_searches().unwrap()[0].1, "favorite:true");
    assert_eq!(db.details(&id).unwrap().tags, ["Updated"]);
    db.save_search("A", Some("tag:Updated")).unwrap();
    let deleted = db
        .plan_relabel(
            &[(id.clone(), patch(&[("tags", "")]))],
            "tag",
            "Updated",
            "",
        )
        .unwrap();
    db.commit_edits(deleted).unwrap();
    assert_eq!(db.saved_searches().unwrap()[0].1, "tag:Updated");
}
