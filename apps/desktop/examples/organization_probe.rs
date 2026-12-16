//! Measure real catalog queries against a disposable, deterministic set of editions.
//! Run: cargo run --release --example organization_probe -- 10000
use hanni_desktop::catalog::{Catalog, organizer::Query};
use rusqlite::{Connection, params};
use std::time::Instant;
use uuid::Uuid;
fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .unwrap_or("10000".into())
        .parse()
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    drop(Catalog::open(folder.path()).unwrap());
    let mut conn = Connection::open(folder.path().join("library.db")).unwrap();
    let tx = conn.transaction().unwrap();
    {
        let mut book=tx.prepare("INSERT INTO book(id,title,sort_title,folder,folder_key,details) VALUES(?1,?2,lower(?2),?1,?1,?3)").unwrap();
        let mut asset=tx.prepare("INSERT INTO asset(id,book_id,filename,filename_key,format,size_bytes,sha256) VALUES(?1,?2,'test.epub','test.epub','epub',123,?3)").unwrap();
        let mut person = tx
            .prepare("INSERT INTO contributor VALUES(?1,?2,?2)")
            .unwrap();
        let mut credit = tx
            .prepare("INSERT INTO contribution VALUES(?1,?1,0,'author')")
            .unwrap();
        for i in 0..n {
            let id = Uuid::new_v4().to_string();
            let details = serde_json::json!({"series":format!("Navigation {}",i/10),"language":"es","year":"2020","volume":(i%10+1).to_string(),"tags":[if i%2==0{"Coast"}else{"Hill"}],"rating":(i%5+1).to_string(),"description":"Una historia sobre los viajes y las luces del puerto. ".repeat(8)});
            book.execute(params![id, format!("La bahía {i}"), details.to_string()])
                .unwrap();
            asset
                .execute(params![Uuid::new_v4().to_string(), id, format!("{i:064x}")])
                .unwrap();
            person
                .execute(params![id, format!("Author {}", i % 100)])
                .unwrap();
            credit.execute([id]).unwrap();
        }
    }
    tx.commit().unwrap();
    drop(conn);
    let db = Catalog::open(folder.path()).unwrap();
    let start = Instant::now();
    let all = db.library_books().unwrap();
    assert_eq!(all.len(), n);
    println!("{n} rows loaded in {:?}", start.elapsed());
    for (raw, expected) in [
        ("bahia", n),
        ("nonexistent", 0),
        (
            "tag:coast rating:>=4 format:epub",
            (0..n).filter(|i| i % 2 == 0 && i % 5 >= 3).count(),
        ),
    ] {
        let q = Query::new(raw);
        let time = Instant::now();
        let count = all.iter().filter(|b| q.matches(b)).count();
        assert_eq!(count, expected);
        println!("{raw}: {count} matches in {:?}", time.elapsed());
    }
    let time = Instant::now();
    assert!(db.duplicate_groups(&all).unwrap().is_empty());
    println!("Duplicate scan in {:?}", time.elapsed());
}
