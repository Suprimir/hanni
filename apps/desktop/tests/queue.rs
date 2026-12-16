use hanni_desktop::catalog::{Catalog, ImportOutcome, advanced::Request};
use serde_json::json;
use std::{fs, sync::atomic::AtomicBool};
use tempfile::tempdir;

fn book(db: &mut Catalog, dir: &std::path::Path, name: &str) -> String {
    let src = dir.join(format!("{name}.txt"));
    fs::write(&src, format!("{name}\n\nChapter one.\n\nBody text.\n")).unwrap();
    let plan = db.plan_import(&src).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!("duplicate")
    };
    id
}

fn req(book: &str, target: &str, options: serde_json::Value) -> Request {
    Request {
        book: book.into(),
        source: None,
        target: target.into(),
        options,
    }
}

#[test]
fn queue_is_ordered_durable_and_recoverable() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let a = book(&mut db, dir.path(), "alpha");
    let b = book(&mut db, dir.path(), "beta");
    assert_eq!(
        db.enqueue(&[req(&a, "epub", json!({})), req(&b, "epub", json!({}))])
            .unwrap(),
        2
    );
    assert_eq!(
        db.enqueue(&[req(&a, "epub", json!({}))]).unwrap(),
        0,
        "live duplicate"
    );
    assert!(db.enqueue(&[req("missing", "epub", json!({}))]).is_err());
    let first = db.next_job().unwrap().unwrap();
    assert_eq!(
        (first.request.book.as_str(), first.state.as_str()),
        (a.as_str(), "running")
    );
    drop(db);

    let db = Catalog::open(&root).unwrap();
    assert_eq!(db.jobs().unwrap()[0].state, "running");
    db.recover_jobs().unwrap();
    let jobs = db.jobs().unwrap();
    assert_eq!(
        jobs.iter().map(|j| j.state.as_str()).collect::<Vec<_>>(),
        ["pending", "pending"]
    );
    let first = db.next_job().unwrap().unwrap();
    assert_eq!(first.request.book, a);
    db.finish_job(&first.id, Ok("asset-1")).unwrap();
    let second = db.next_job().unwrap().unwrap();
    assert_eq!(second.request.book, b);
    db.finish_job(&second.id, Err("boom")).unwrap();
    assert!(db.next_job().unwrap().is_none());
    let jobs = db.jobs().unwrap();
    assert_eq!(
        (jobs[0].state.as_str(), jobs[0].message.as_str()),
        ("done", "asset-1")
    );
    assert_eq!(
        (jobs[1].state.as_str(), jobs[1].message.as_str()),
        ("failed", "boom")
    );
    assert!(!jobs[0].title.is_empty());
    assert!(
        db.finish_job(&first.id, Ok("x")).is_err(),
        "only running jobs finish"
    );

    db.control(Some(&second.id), "retry").unwrap();
    assert_eq!(db.jobs().unwrap()[1].state, "pending");
    db.control(None, "clear").unwrap();
    assert_eq!(db.jobs().unwrap().len(), 1);
}

#[test]
fn pause_resume_cancel_and_unknown_actions() {
    let dir = tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let a = book(&mut db, dir.path(), "alpha");
    let b = book(&mut db, dir.path(), "beta");
    db.enqueue(&[req(&a, "epub", json!({})), req(&b, "azw3", json!({}))])
        .unwrap();
    db.control(None, "pause").unwrap();
    assert!(db.next_job().unwrap().is_none());
    let id = db.jobs().unwrap()[1].id.clone();
    db.control(Some(&id), "resume").unwrap();
    assert_eq!(db.next_job().unwrap().unwrap().id, id);
    db.control(Some(&id), "cancel").unwrap();
    db.finish_job(&id, Ok("late")).unwrap();
    assert_eq!(db.jobs().unwrap()[1].state, "cancelled");
    assert!(db.control(None, "explode").is_err());
    assert!(db.control(Some("nope"), "cancel").is_err());
    db.control(None, "cancel").unwrap();
    assert!(db.jobs().unwrap().iter().all(|j| j.state == "cancelled"));
}

#[test]
fn skip_existing_and_automation_rules() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("library");
    let mut db = Catalog::open(&root).unwrap();
    let a = book(&mut db, dir.path(), "alpha");
    assert_eq!(db.auto_enqueue(&a).unwrap(), 0, "rules are opt-in");
    db.set_rule("txt", "epub", &json!({"skip_existing": true}))
        .unwrap();
    drop(db);
    let mut db = Catalog::open(&root).unwrap();
    assert_eq!(
        db.rules().unwrap(),
        vec![("txt".into(), "epub".into(), json!({"skip_existing": true}))]
    );
    assert_eq!(db.auto_enqueue(&a).unwrap(), 1);
    assert_eq!(db.auto_enqueue(&a).unwrap(), 0, "already queued");
    db.control(None, "cancel").unwrap();
    db.control(None, "clear").unwrap();

    db.convert(&a, Default::default(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(db.auto_enqueue(&a).unwrap(), 0, "target exists");
    db.enqueue(&[req(&a, "epub", json!({"skip_existing": true}))])
        .unwrap();
    assert!(db.next_job().unwrap().is_none());
    let jobs = db.jobs().unwrap();
    assert_eq!(jobs[0].state, "skipped");

    let c = book(&mut db, dir.path(), "gamma");
    db.set_rule("txt", "", &json!({})).unwrap();
    assert!(db.rules().unwrap().is_empty());
    assert_eq!(db.auto_enqueue(&c).unwrap(), 0);
    assert!(db.set_rule("", "epub", &json!({})).is_err());
}
