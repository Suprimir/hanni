use hanni_desktop::catalog::{Catalog, Error, ImportOutcome, conversion::Settings, reading::Block};
use std::{fs, sync::atomic::AtomicBool};
use tempfile::tempdir;

#[test]
fn generated_epub_restores_passage_and_preferences_without_changing_files() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("Sample.txt");
    let root = dir.path().join("reader");
    let paragraphs = "Bajo el sol, cruzamos el río. ".repeat(150);
    let original = format!("Chapter 1\n\n{paragraphs}\n\nChapter 2\n\nThe destination is here.");
    fs::write(&src, &original).unwrap();
    let mut db = Catalog::open(&root).unwrap();
    let plan = db.plan_import(&src).unwrap();
    let ImportOutcome::Imported(id) = db.commit_import(plan).unwrap() else {
        panic!()
    };
    let asset = db
        .convert(&id, Settings::default(), &AtomicBool::new(false))
        .unwrap();
    let path = db.verified_file(&id, Some(&asset)).unwrap();
    let bytes = fs::read(&path).unwrap();
    let book = db.open_reader(&id, Some(&asset)).unwrap();
    let target = book
        .sections
        .iter()
        .find(|s| s.title == "Chapter 2")
        .unwrap()
        .start;
    assert!(target > 1);
    assert!(
        book.passages[target]
            .blocks
            .iter()
            .any(|b| matches!(b,Block::Paragraph(v) if v.contains("destination")))
    );
    let mut position = book.position;
    position.passage = target;
    position.size = 26;
    position.offset = 108;
    position.theme = 2;
    position.sans = true;
    position.margin = 2;
    db.save_position(&book.key, position).unwrap();
    let publisher = db.layout(&book).unwrap();
    db.save_layout(&publisher.key, [1, 242, 1, 0, 22, 1, 1, 2, 1, 0])
        .unwrap();
    use hanni_desktop::catalog::notebook::{Notebook, find};
    let mut matches = find(&book.images, &publisher.sections, "DESTINATION");
    assert_eq!(matches.total, 1);
    let mut mark = matches.hits.pop().unwrap();
    assert_eq!(mark.quote, "destination");
    assert_eq!(publisher.sections[mark.section].2, "Chapter 2");
    mark.color = 3;
    mark.note = "Revisit this passage — río".into();
    let notes = Notebook {
        marks: vec![mark],
        seconds: 67,
        turns: 8,
    };
    db.save_notebook(&publisher.key, &notes).unwrap();
    drop(db);
    let db = Catalog::open(&root).unwrap();
    let resumed = db.open_reader(&id, Some(&asset)).unwrap();
    assert_eq!(resumed.position, position);
    let mut stream = Vec::new();
    let layout = db.layout(&resumed).unwrap();
    assert_eq!(layout.notebook, notes);
    assert!(db.notebook("layout:v1:other").unwrap().marks.is_empty());
    db.save_notebook(&layout.key, &Notebook::default()).unwrap();
    assert!(db.notebook(&layout.key).unwrap().marks.is_empty());
    assert_eq!(layout.location, [1, 242, 1, 0, 22, 1, 1, 2, 1, 0]);
    layout.stream(&mut stream).unwrap();
    let length = u32::from_be_bytes(stream[..4].try_into().unwrap()) as usize;
    let header: serde_json::Value = serde_json::from_slice(&stream[4..4 + length]).unwrap();
    let sections = header["sections"].as_array().unwrap();
    let chapter = |name: &str| sections.iter().find(|s| s[2] == name).unwrap();
    assert_ne!(chapter("Chapter 1")[1], chapter("Chapter 2")[1]);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::read_to_string(&src).unwrap(), original);
    let text = db.open_reader(&id, None).unwrap();
    assert_ne!(text.key, resumed.key);
    assert!(text.sections.iter().any(|s| s.title == "Chapter 2"));
    assert!(db.layout(&text).unwrap().notebook.marks.is_empty());
    fs::write(path, b"changed").unwrap();

    assert!(matches!(
        db.open_reader(&id, Some(&asset)),
        Err(Error::Damaged)
    ));
}
