//! Cross-module invariants for conversion, separate from individual writer tests.
use hanni_desktop::catalog::{
    Catalog, Error, ImportOutcome,
    advanced::{Request, profile_options, targets},
};
use serde_json::json;
use std::{fs, path::Path, sync::atomic::AtomicBool};
use tempfile::tempdir;

fn import(db: &mut Catalog, path: &Path, data: &[u8]) -> String {
    fs::write(path, data).unwrap();
    let plan = db.plan_import(path).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!("unexpected duplicate")
    };
    id
}
fn request(id: &str, target: &str) -> Request {
    Request {
        book: id.into(),
        target: target.into(),
        options: json!({}),
        ..Default::default()
    }
}
const STORY:&[u8]=b"<html lang=\"en\"><head><title>A voyage</title></head><body><h1>The island</h1><p>Watch the lighthouse.</p><h2>Next day</h2><p>We sail home.</p></body></html>";

#[test]
fn chained_outputs_are_independent_and_preview_is_never_published_implicitly() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let id = import(&mut db, &dir.path().join("Island.html"), STORY);
    let flag = AtomicBool::new(false);
    let mut r = request(&id, "azw3");
    r.options = json!({"profile":"paperwhite","metadata":{"author":"Hanni","title":"New voyage"}});
    let preview = db.prepare(&r, &flag).unwrap();
    assert_eq!(db.formats(&id).unwrap().len(), 1);
    assert!(preview.after.words > 0);
    let bytes = preview.bytes().to_vec();
    let asset = db.publish(preview, &flag).unwrap();
    assert_eq!(db.kindle_asset(&id).unwrap().unwrap().id, asset);
    assert_eq!(
        fs::read(db.verified_file(&id, Some(&asset)).unwrap()).unwrap(),
        bytes
    );
    let mut r = request(&id, "epub");
    r.source = Some(asset.clone());
    let from_kindle = db.prepare(&r, &flag).unwrap();
    let epub = db.publish(from_kindle, &flag).unwrap();
    r.source = None;
    r.options = json!({"style":"optimized"});
    let different = db.prepare(&r, &flag).unwrap();
    let second = db.publish(different, &flag).unwrap();
    assert_ne!(epub, second);
    assert_eq!(db.formats(&id).unwrap().len(), 4);
    db.remove_format(&id, &asset).unwrap();
    drop(db);
    let db = Catalog::open(&root).unwrap();
    assert_eq!(db.conversion_history(&id).unwrap().len(), 3);
    assert_eq!(fs::read(db.verified_path(&id).unwrap()).unwrap(), STORY);
    for copy in [epub, second] {
        assert!(db.open_reader(&id, Some(&copy)).is_ok());
    }
    assert!(db.kindle_asset(&id).unwrap().is_none());
}

#[test]
fn reject_stale_cross_edition_and_cancelled_work() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let id = import(&mut db, &dir.path().join("Island.html"), STORY);
    let other = import(&mut db, &dir.path().join("Other.txt"), b"Other book");
    let mut r = request(&id, "txt");
    let flag = AtomicBool::new(false);
    r.source = Some(db.formats(&other).unwrap()[0].id.clone());
    assert!(db.prepare(&r, &flag).is_err());
    r.source = None;
    assert!(matches!(
        db.prepare(&request(&id, "../../evil"), &flag),
        Err(Error::Route)
    ));
    let cancelled = db.prepare(&r, &flag).unwrap();
    assert!(matches!(
        db.publish(cancelled, &AtomicBool::new(true)),
        Err(Error::Cancelled)
    ));
    let stale = db.prepare(&r, &flag).unwrap();
    fs::write(db.verified_path(&id).unwrap(), b"changed").unwrap();
    assert!(matches!(db.publish(stale, &flag), Err(Error::Damaged)));
    assert_eq!(db.formats(&id).unwrap().len(), 1);
}

#[test]
fn plain_text_without_headings_uses_the_catalog_title() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let id = import(&mut db, &dir.path().join("Source.txt"), b"Ships sail home.");
    db.rename(&id, "Harbour & Sea").unwrap();
    let flag = AtomicBool::new(false);
    let copy = db.prepare(&request(&id, "txt"), &flag).unwrap();
    let asset = db.publish(copy, &flag).unwrap();
    for source in [None, Some(asset.as_str())] {
        let text = db.open_reader(&id, source).unwrap();
        assert_eq!(db.layout(&text).unwrap().sections[0].2, "Harbour & Sea");
    }
}

#[test]
fn a_plain_text_title_is_not_printed_twice() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let id = import(
        &mut db,
        &dir.path().join("Harbour.txt"),
        b"Harbour\n\nShips sail home.",
    );
    let flag = AtomicBool::new(false);
    let preview = db.prepare(&request(&id, "pdf"), &flag).unwrap();
    let pdf = minji::Pdf::new(preview.bytes().to_vec()).unwrap();
    assert_eq!(pdf.page_count(), 1);
    assert_eq!(pdf.info().title.as_deref(), Some("Harbour"));
    let text = pdf.text(0).unwrap();
    assert_eq!(text.text().matches("Harbour").count(), 1);
    assert!(text.text().contains("Ships sail home."));
}

#[test]
fn profiles_and_legacy_text_preserve_original_bytes() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let raw = b"Cap\xedtulo I\n\nSe\xf1al en la bah\xeda.";
    let id = import(&mut db, &dir.path().join("Legacy.txt"), raw);
    let mut r = request(&id, "epub");
    r.options = json!({"encoding":"windows-1252","profile":"clara","width":850});
    db.save_profile("Mine", &r.options).unwrap();
    let opts = profile_options(&db.profiles().unwrap()[0].1).unwrap();
    assert_eq!(opts["width"], 850);
    assert_eq!(opts["grayscale"], true);
    r.options["find"] = json!("bahía");
    r.options["replace"] = json!("costa");
    let p = db.prepare(&r, &AtomicBool::new(false)).unwrap();
    assert!(p.before.sample.contains("bahía"));
    assert!(!p.before.sample.contains("costa"));
    assert!(p.after.sample.contains("costa"));
    db.open_reader(&id, None).unwrap();
    assert!(p.after.sample.contains("Señal"));
    assert_eq!(fs::read(db.verified_path(&id).unwrap()).unwrap(), raw);
}

#[test]
fn prose_destinations_can_be_read_back() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let id = import(&mut db, &dir.path().join("Island.html"), STORY);
    let flag = AtomicBool::new(false);
    for to in targets("html") {
        let p = db
            .prepare(&request(&id, to), &flag)
            .unwrap_or_else(|e| panic!("prepare {to}: {e:?}"));
        assert!(!p.bytes().is_empty());
        let copy = db.publish(p, &flag).unwrap();
        db.open_reader(&id, Some(&copy))
            .unwrap_or_else(|e| panic!("reopen {to}: {e:?}"));
        let out = db
            .export_file(&id, Some(&copy), dir.path(), "Output", |_| true)
            .unwrap();
        assert_eq!(
            fs::read(out.path).unwrap(),
            fs::read(db.verified_file(&id, Some(&copy)).unwrap()).unwrap()
        );
    }
}

#[test]
fn interrupted_job_recovers_once_and_paused_publication_rolls_back() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let id = import(&mut db, &dir.path().join("Island.html"), STORY);
    let flag = AtomicBool::new(false);
    db.enqueue(&[request(&id, "epub")]).unwrap();
    let t = db.next_job().unwrap().unwrap();
    db.control(Some(&t.id), "pause").unwrap();
    assert!(matches!(db.run_job(&t, &flag), Err(Error::Cancelled)));
    assert_eq!(db.formats(&id).unwrap().len(), 1);
    assert!(db.conversion_history(&id).unwrap().is_empty());
    db.control(None, "resume").unwrap();
    db.next_job().unwrap().unwrap();
    drop(db);
    let mut db = Catalog::open(&root).unwrap();
    db.recover_jobs().unwrap();
    let recovered = db.next_job().unwrap().unwrap();
    assert_eq!(t.id, recovered.id);
    let asset = db.run_job(&recovered, &flag).unwrap();
    drop(db);
    let mut db = Catalog::open(&root).unwrap();
    db.recover_jobs().unwrap();
    assert!(db.next_job().unwrap().is_none());
    assert_eq!(db.jobs().unwrap()[0].message, asset);
    assert_eq!(db.formats(&id).unwrap().len(), 2);
    db.rename(&id, "Library title").unwrap();
    let mut r = request(&id, "epub");
    r.source = Some(asset);
    let p = db.prepare(&r, &flag).unwrap();
    assert_eq!(p.after.title, "A voyage");
    r.options = json!({"use_library":true});
    assert_eq!(db.prepare(&r, &flag).unwrap().after.title, "Library title");
}
