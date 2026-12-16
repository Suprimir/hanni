//! Catalog schema bootstrap: ownership checks and the atomic migrations (v1–v10).

use rusqlite::{Connection, Transaction, TransactionBehavior, ffi};

/// "HANI": identifies a database as a Hanni catalog.
const APPLICATION_ID: i32 = 0x4841_4E49;
const SCHEMA_VERSION: i32 = 10;
/// Algorithm that produced the stored `*_key` columns (see catalog_meta).
const KEY_ALGORITHM: &str = "1";
const MIGRATION_001: &str = include_str!("001.sql");
const MIGRATION_002: &str = include_str!("002.sql");

#[derive(PartialEq, Debug)]
enum State {
    Empty,
    /// A valid version 1 catalog that still needs migration 002.
    V1,
    V2,
    V3,
    V4,
    V5,
    V6,
    V7,
    V8,
    V9,
    Current,
}

fn reject(code: i32, msg: String) -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(ffi::Error::new(code), Some(msg))
}

/// Classifies the database, or fails for anything that is not ours or not understood.
fn inspect(conn: &Connection) -> rusqlite::Result<State> {
    let app: i32 = conn.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let ver: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if app == APPLICATION_ID {
        return match ver {
            1..=SCHEMA_VERSION => {
                let algorithm: String = conn.query_row(
                    "SELECT value FROM catalog_meta WHERE key='key_algorithm'",
                    [],
                    |r| r.get(0),
                )?;
                if algorithm != KEY_ALGORITHM {
                    return Err(reject(
                        ffi::SQLITE_SCHEMA,
                        "unsupported catalog key version".into(),
                    ));
                }
                Ok(match ver {
                    1 => State::V1,
                    2 => State::V2,
                    3 => State::V3,
                    4 => State::V4,
                    5 => State::V5,
                    6 => State::V6,
                    7 => State::V7,
                    8 => State::V8,
                    9 => State::V9,
                    _ => State::Current,
                })
            }
            v if v > SCHEMA_VERSION => Err(reject(
                ffi::SQLITE_SCHEMA,
                format!("catalog schema version {v} is newer than supported {SCHEMA_VERSION}"),
            )),
            v => Err(reject(
                ffi::SQLITE_NOTADB,
                format!("catalog has unusable schema version {v}"),
            )),
        };
    }
    if app != 0 || ver != 0 {
        return Err(reject(
            ffi::SQLITE_NOTADB,
            "database belongs to another application".into(),
        ));
    }
    let objects: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\'",
        [],
        |r| r.get(0),
    )?;
    if objects != 0 {
        return Err(reject(
            ffi::SQLITE_NOTADB,
            "unversioned database is not empty".into(),
        ));
    }
    Ok(State::Empty)
}

fn apply(tx: &Transaction<'_>, base: &str) -> rusqlite::Result<()> {
    tx.execute_batch(base)?;
    tx.execute(
        "INSERT INTO catalog_meta(key, value) VALUES ('key_algorithm', ?1)",
        [KEY_ALGORITHM],
    )?;
    tx.pragma_update(None, "application_id", APPLICATION_ID)?;
    upgrade(tx)
}

/// Version 1 -> current. Stamps the new version in the same transaction.
fn upgrade(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(MIGRATION_002)?;
    upgrade_v2(tx)
}
fn upgrade_v2(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(include_str!("003.sql"))?;
    upgrade_v3(tx)
}
fn upgrade_v3(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(include_str!("004.sql"))?;
    upgrade_v4(tx)
}
fn upgrade_v4(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(include_str!("005.sql"))?;
    upgrade_v5(tx)
}
fn upgrade_v5(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(include_str!("006.sql"))?;
    upgrade_v6(tx)
}
fn upgrade_v6(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(include_str!("007.sql"))?;
    upgrade_v7(tx)
}
fn upgrade_v7(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(include_str!("008.sql"))?;
    upgrade_v8(tx)
}
fn upgrade_v8(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(include_str!("009.sql"))?;
    upgrade_v9(tx)
}
fn upgrade_v9(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(include_str!("010.sql"))?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)
}

fn migrate(conn: &mut Connection, base: &str) -> rusqlite::Result<()> {
    // IMMEDIATE: take the write lock first, then re-check, so concurrent openers cannot both migrate.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    match inspect(&tx)? {
        State::Empty => apply(&tx, base)?,
        State::V1 => upgrade(&tx)?,
        State::V2 => upgrade_v2(&tx)?,
        State::V3 => upgrade_v3(&tx)?,
        State::V4 => upgrade_v4(&tx)?,
        State::V5 => upgrade_v5(&tx)?,
        State::V6 => upgrade_v6(&tx)?,
        State::V7 => upgrade_v7(&tx)?,
        State::V8 => upgrade_v8(&tx)?,
        State::V9 => upgrade_v9(&tx)?,
        State::Current => {}
    }
    tx.commit() // dropping `tx` on any error above rolls everything back
}

/// Prepares a catalog connection: foreign keys on (per connection), then verify or create the schema.
pub(super) fn initialize(conn: &mut Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "foreign_keys", true)?;
    if inspect(conn)? == State::Current {
        return Ok(());
    }
    migrate(conn, MIGRATION_001)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::ErrorCode;

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn id(n: u32) -> String {
        format!("{n:08x}-0000-4000-8000-000000000000")
    }

    fn open() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        initialize(&mut c).unwrap();
        c
    }

    fn pragma(c: &Connection, name: &str) -> i64 {
        c.pragma_query_value(None, name, |r| r.get(0)).unwrap()
    }

    fn book(c: &Connection, n: u32) -> String {
        let b = id(n);
        c.execute(
            "INSERT INTO book(id, title, sort_title, folder, folder_key) VALUES (?1, 'T', 't', ?2, ?2)",
            (&b, format!("folder{n}")),
        )
        .unwrap();
        b
    }

    fn person(c: &Connection, n: u32, name: &str) -> String {
        let p = id(n);
        c.execute(
            "INSERT INTO contributor(id, display_name) VALUES (?1, ?2)",
            (&p, name),
        )
        .unwrap();
        p
    }

    fn credit(c: &Connection, b: &str, p: &str, role: &str, pos: i64) -> rusqlite::Result<usize> {
        c.execute(
            "INSERT INTO contribution(book_id, contributor_id, position, role) VALUES (?1, ?2, ?3, ?4)",
            (b, p, pos, role),
        )
    }

    fn asset(c: &Connection, n: u32, b: &str, name: &str, sha: &str) -> rusqlite::Result<usize> {
        c.execute(
            "INSERT INTO asset(id, book_id, filename, filename_key, format, size_bytes, sha256)
             VALUES (?1, ?2, ?3, lower(?3), 'epub', 1, ?4)",
            (id(n), b, name, sha),
        )
    }

    fn code(r: rusqlite::Result<impl std::fmt::Debug>) -> ErrorCode {
        match r.unwrap_err() {
            rusqlite::Error::SqliteFailure(e, _) => e.code,
            e => panic!("unexpected error {e:?}"),
        }
    }

    #[test]
    fn schema_four_upgrade_preserves_conversion_and_hash() {
        let mut c = Connection::open_in_memory().unwrap();
        for sql in [
            MIGRATION_001,
            MIGRATION_002,
            include_str!("003.sql"),
            include_str!("004.sql"),
        ] {
            c.execute_batch(sql).unwrap();
        }
        c.execute(
            "INSERT INTO catalog_meta(key,value) VALUES ('key_algorithm','1')",
            [],
        )
        .unwrap();
        c.pragma_update(None, "application_id", APPLICATION_ID)
            .unwrap();
        c.pragma_update(None, "user_version", 4).unwrap();
        let b = book(&c, 1);
        asset(&c, 2, &b, "book.epub", SHA).unwrap();
        c.execute(
            "UPDATE asset SET conversion=json_object('converter','hanni-txt')",
            [],
        )
        .unwrap();
        initialize(&mut c).unwrap();
        let row: (String, String, String) = c
            .query_row(
                "SELECT id,sha256,json_extract(conversion,'$.converter') FROM asset",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, (id(2), SHA.to_owned(), "hanni-txt".to_owned()));
    }

    #[test]
    fn schema_five_keeps_kindle_copies_and_reading_data() {
        let mut c = Connection::open_in_memory().unwrap();
        for migration in [
            MIGRATION_001,
            MIGRATION_002,
            include_str!("003.sql"),
            include_str!("004.sql"),
            include_str!("005.sql"),
        ] {
            c.execute_batch(migration).unwrap();
        }
        c.execute_batch("INSERT INTO catalog_meta(key,value) VALUES ('key_algorithm','1'),('notes:v1:layout:v1:test','saved'); PRAGMA user_version=5;").unwrap();
        c.pragma_update(None, "application_id", APPLICATION_ID)
            .unwrap();
        let b = book(&c, 1);
        asset(&c, 2, &b, "book.epub", SHA).unwrap();
        asset(&c, 3, &b, "book.azw3", SHA).unwrap();
        c.execute(
            "UPDATE asset SET format='azw3',conversion=json_object('converter','boko') WHERE id=?1",
            [id(3)],
        )
        .unwrap();
        initialize(&mut c).unwrap();
        let unchanged: bool = c
            .query_row(
                "SELECT (SELECT count(*) FROM asset)=2 AND
             EXISTS(SELECT 1 FROM asset WHERE id=?1 AND book_id=?2 AND sha256=?3
             AND format='azw3' AND json_extract(conversion,'$.converter')='boko')
             AND (SELECT value FROM catalog_meta WHERE key='notes:v1:layout:v1:test')='saved'",
                rusqlite::params![id(3), b, SHA],
                |row| row.get(0),
            )
            .unwrap();
        assert!(unchanged);
        assert_eq!(pragma(&c, "user_version"), SCHEMA_VERSION as i64);
    }
    #[test]
    fn fresh_database_is_stamped_and_idempotent() {
        let mut c = open();
        assert_eq!(pragma(&c, "application_id"), APPLICATION_ID as i64);
        assert_eq!(pragma(&c, "user_version"), SCHEMA_VERSION as i64);
        assert_eq!(pragma(&c, "foreign_keys"), 1);
        let alg: String = c
            .query_row(
                "SELECT value FROM catalog_meta WHERE key='key_algorithm'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(alg, "1");
        initialize(&mut c).unwrap();
        let n: i64 = c
            .query_row("SELECT count(*) FROM catalog_meta", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn foreign_keys_are_enabled_on_every_open() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("library.db");
        {
            let mut c = Connection::open(&dir).unwrap();
            initialize(&mut c).unwrap();
        }
        let mut c = Connection::open(&dir).unwrap();
        c.pragma_update(None, "foreign_keys", false).unwrap();
        assert_eq!(pragma(&c, "foreign_keys"), 0);
        initialize(&mut c).unwrap();
        assert_eq!(pragma(&c, "foreign_keys"), 1);
    }

    #[test]
    fn rejects_foreign_and_unversioned_databases_untouched() {
        let mut other = Connection::open_in_memory().unwrap();
        other.execute_batch("CREATE TABLE t(x)").unwrap();
        assert_eq!(code(initialize(&mut other)), ErrorCode::NotADatabase);
        let n: i64 = other
            .query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(pragma(&other, "application_id"), 0);

        let mut versioned = Connection::open_in_memory().unwrap();
        versioned
            .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        assert_eq!(code(initialize(&mut versioned)), ErrorCode::NotADatabase);

        let mut foreign_id = Connection::open_in_memory().unwrap();
        foreign_id
            .pragma_update(None, "application_id", 0x1234_5678)
            .unwrap();
        assert_eq!(code(initialize(&mut foreign_id)), ErrorCode::NotADatabase);
        assert_eq!(pragma(&foreign_id, "user_version"), 0);
    }

    #[test]
    fn rejects_future_version_without_changes() {
        let mut c = open();
        c.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        assert_eq!(code(initialize(&mut c)), ErrorCode::SchemaChanged);
        assert_eq!(pragma(&c, "user_version"), SCHEMA_VERSION as i64 + 1);
    }

    #[test]
    fn failed_migration_leaves_database_pristine() {
        let mut c = Connection::open_in_memory().unwrap();
        let broken = format!("{MIGRATION_001}\nCREATE TABLE book(x);");
        assert!(migrate(&mut c, &broken).is_err());
        let n: i64 = c
            .query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
        assert_eq!(pragma(&c, "application_id"), 0);
        assert_eq!(pragma(&c, "user_version"), 0);
        initialize(&mut c).unwrap(); // retry succeeds
        assert_eq!(pragma(&c, "user_version"), SCHEMA_VERSION as i64);
    }

    #[test]
    fn shared_credits_namesakes_and_multiple_roles() {
        let c = open();
        let (a, b) = (book(&c, 1), book(&c, 2));
        let author = person(&c, 10, "Isaac Asimov");
        let alex1 = person(&c, 11, "Alex Lee");
        let alex2 = person(&c, 12, "Alex Lee");
        credit(&c, &a, &author, "author", 0).unwrap();
        credit(&c, &b, &author, "author", 0).unwrap(); // one person, two editions
        credit(&c, &a, &alex1, "illustrator", 1).unwrap();
        credit(&c, &a, &alex1, "editor", 2).unwrap(); // multi-role
        credit(&c, &a, &alex2, "translator", 3).unwrap(); // namesake, separate identity
        let n: i64 = c
            .query_row(
                "SELECT count(*) FROM contribution WHERE contributor_id=?1",
                [&author],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 2);
        assert_eq!(
            code(credit(&c, &a, &alex2, "other", 1)),
            ErrorCode::ConstraintViolation
        ); // position taken
        assert_eq!(
            code(credit(&c, &a, &alex1, "editor", 4)),
            ErrorCode::ConstraintViolation
        ); // same role twice
        assert_eq!(
            code(credit(&c, &a, &alex2, "wizard", 4)),
            ErrorCode::ConstraintViolation
        );
        assert_eq!(
            code(credit(&c, &id(99), &author, "author", 0)),
            ErrorCode::ConstraintViolation
        );
        assert_eq!(
            code(credit(&c, &b, &id(99), "author", 1)),
            ErrorCode::ConstraintViolation
        );
        let sort: Option<String> = c
            .query_row(
                "SELECT sort_name FROM contributor WHERE id=?1",
                [&author],
                |r| r.get(0),
            )
            .unwrap();
        assert!(sort.is_none());
    }

    #[test]
    fn cascade_and_restrict() {
        let c = open();
        let (a, b) = (book(&c, 1), book(&c, 2));
        let p = person(&c, 10, "Isaac Asimov");
        credit(&c, &a, &p, "author", 0).unwrap();
        credit(&c, &b, &p, "author", 0).unwrap();
        asset(&c, 20, &a, "a.epub", SHA).unwrap();
        asset(&c, 21, &b, "a.epub", SHA).unwrap(); // same file name and hash in another book
        assert_eq!(
            code(c.execute("DELETE FROM contributor WHERE id=?1", [&p])),
            ErrorCode::ConstraintViolation
        );
        c.execute("DELETE FROM book WHERE id=?1", [&a]).unwrap();
        let count = |t: &str, col: &str, v: &str| -> i64 {
            c.query_row(
                &format!("SELECT count(*) FROM {t} WHERE {col}=?1"),
                [v],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(count("contribution", "book_id", &a), 0);
        assert_eq!(count("asset", "book_id", &a), 0);
        assert_eq!(count("contribution", "book_id", &b), 1);
        assert_eq!(count("asset", "book_id", &b), 1);
        assert_eq!(count("contributor", "id", &p), 1);
    }

    #[test]
    fn path_and_value_checks() {
        let c = open();
        let ins_book = |n: u32, folder: &str| {
            c.execute(
                "INSERT INTO book(id, title, sort_title, folder, folder_key) VALUES (?1, 'T', 't', ?2, ?2)",
                (id(n), folder),
            )
        };
        for bad in ["", ".", "..", "a/b", "a\\b"] {
            assert_eq!(
                code(ins_book(50, bad)),
                ErrorCode::ConstraintViolation,
                "folder {bad:?}"
            );
        }
        let b = book(&c, 1);
        assert_eq!(code(ins_book(2, "folder1")), ErrorCode::ConstraintViolation); // folder_key unique
        for bad in ["", "..", "d/x.epub", "d\\x.epub"] {
            assert_eq!(
                code(asset(&c, 30, &b, bad, SHA)),
                ErrorCode::ConstraintViolation,
                "filename {bad:?}"
            );
        }
        for bad in ["XYZ", &SHA.to_uppercase(), &SHA.replace('0', "g")] {
            assert_eq!(
                code(asset(&c, 31, &b, "x.epub", bad)),
                ErrorCode::ConstraintViolation
            );
        }
        asset(&c, 32, &b, "X.epub", SHA).unwrap();
        assert_eq!(
            code(asset(&c, 33, &b, "x.EPUB", SHA)),
            ErrorCode::ConstraintViolation
        ); // filename_key
        ins_book(3, "ok").unwrap();
    }
}
