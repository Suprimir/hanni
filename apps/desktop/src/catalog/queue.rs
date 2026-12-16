//! Offline, durable batch conversion queue (M5.4.12). It only stores intent and state; the
//! worker that converts and the UI that renders are wired elsewhere, serially.
use super::{Catalog, Error, Result, advanced::Request};
use rusqlite::{OptionalExtension, params};

#[derive(Clone, Debug)]
pub struct Task {
    pub id: String,
    pub request: Request,
    /// pending, running, paused, done, failed, cancelled or skipped.
    pub state: String,
    pub message: String,
    pub title: String,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS queue_job (
  seq     INTEGER PRIMARY KEY AUTOINCREMENT,
  id      TEXT NOT NULL UNIQUE,
  book    TEXT NOT NULL,
  title   TEXT NOT NULL,
  request TEXT NOT NULL,
  state   TEXT NOT NULL CHECK (state IN ('pending','running','paused','done','failed','cancelled','skipped')),
  message TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS queue_rule (
  source  TEXT PRIMARY KEY,
  target  TEXT NOT NULL,
  options TEXT NOT NULL
);";

fn task(row: &rusqlite::Row) -> rusqlite::Result<(Task, String)> {
    let raw: String = row.get(2)?;
    Ok((
        Task {
            id: row.get(0)?,
            title: row.get(1)?,
            request: Request::default(),
            state: row.get(3)?,
            message: row.get(4)?,
        },
        raw,
    ))
}

fn decode((mut t, raw): (Task, String)) -> Result<Task> {
    t.request = serde_json::from_str(&raw).map_err(|_| Error::Invalid)?;
    Ok(t)
}

const COLUMNS: &str = "id,title,request,state,message";

impl Catalog {
    fn queue_ready(&self) -> Result<()> {
        self.db.execute_batch(SCHEMA)?;
        Ok(())
    }

    /// Adds jobs in order and returns how many were new; an identical live job is not repeated.
    pub fn enqueue(&self, requests: &[Request]) -> Result<usize> {
        self.queue_ready()?;
        let tx = self.db.unchecked_transaction()?;
        let mut added = 0;
        for r in requests {
            if r.target.trim().is_empty() || !(r.options.is_object() || r.options.is_null()) {
                return Err(Error::Invalid);
            }
            let title: String = tx
                .query_row("SELECT title FROM book WHERE id=?1", [&r.book], |x| {
                    x.get(0)
                })
                .optional()?
                .ok_or(Error::Invalid)?;
            let raw = serde_json::to_string(r).map_err(|_| Error::Invalid)?;
            let live: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM queue_job WHERE request=?1 AND state IN ('pending','running','paused'))",
                [&raw],
                |x| x.get(0),
            )?;
            if live {
                continue;
            }
            tx.execute(
                "INSERT INTO queue_job(id,book,title,request,state) VALUES(?1,?2,?3,?4,'pending')",
                params![uuid::Uuid::new_v4().to_string(), r.book, title, raw],
            )?;
            added += 1;
        }
        tx.commit()?;
        Ok(added)
    }

    pub fn jobs(&self) -> Result<Vec<Task>> {
        self.queue_ready()?;
        let mut st = self
            .db
            .prepare(&format!("SELECT {COLUMNS} FROM queue_job ORDER BY seq"))?;
        let rows = st
            .query_map([], task)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter().map(decode).collect()
    }

    /// Actions: pause, resume, cancel, retry, clear. `None` applies to every job.
    pub fn control(&self, id: Option<&str>, action: &str) -> Result<()> {
        self.queue_ready()?;
        let sql = match action {
            "pause" => "UPDATE queue_job SET state='paused' WHERE state IN ('pending','running')",
            "resume" => "UPDATE queue_job SET state='pending' WHERE state='paused'",
            "cancel" => {
                "UPDATE queue_job SET state='cancelled',message='Cancelled.' WHERE state IN ('pending','paused','running')"
            }
            "retry" => {
                "UPDATE queue_job SET state='pending',message='' WHERE state IN ('failed','cancelled','skipped')"
            }
            "clear" => {
                "DELETE FROM queue_job WHERE state IN ('done','failed','cancelled','skipped')"
            }
            _ => return Err(Error::Invalid),
        };
        let tx = self.db.unchecked_transaction()?;
        match id {
            Some(id) => {
                let known: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM queue_job WHERE id=?1)",
                    [id],
                    |x| x.get(0),
                )?;
                if !known {
                    return Err(Error::Invalid);
                }
                tx.execute(&format!("{sql} AND id=?1"), [id])?;
            }
            None => {
                tx.execute(sql, [])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Atomically claims the oldest pending job as running. Jobs whose target already exists
    /// and that asked for `skip_existing` are marked skipped and passed over.
    pub fn next_job(&self) -> Result<Option<Task>> {
        self.queue_ready()?;
        let tx = self.db.unchecked_transaction()?;
        loop {
            let row = tx
                .query_row(
                    &format!(
                        "SELECT {COLUMNS} FROM queue_job WHERE state='pending' ORDER BY seq LIMIT 1"
                    ),
                    [],
                    task,
                )
                .optional()?;
            let Some(row) = row else {
                tx.commit()?;
                return Ok(None);
            };
            let mut t = decode(row)?;
            if t.request
                .options
                .get("skip_existing")
                .and_then(|v| v.as_bool())
                == Some(true)
            {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM asset WHERE book_id=?1 AND format=?2)",
                    params![t.request.book, t.request.target],
                    |x| x.get(0),
                )?;
                if exists {
                    tx.execute(
                        "UPDATE queue_job SET state='skipped',message='Already has this format.' WHERE id=?1",
                        [&t.id],
                    )?;
                    continue;
                }
            }
            tx.execute(
                "UPDATE queue_job SET state='running',message='' WHERE id=?1",
                [&t.id],
            )?;
            t.state = "running".into();
            tx.commit()?;
            return Ok(Some(t));
        }
    }

    /// Ok carries the resulting asset ID, Err a user-facing failure. A job cancelled meanwhile stays cancelled.
    pub fn finish_job(&self, id: &str, result: std::result::Result<&str, &str>) -> Result<()> {
        self.queue_ready()?;
        let state: Option<String> = self
            .db
            .query_row("SELECT state FROM queue_job WHERE id=?1", [id], |x| {
                x.get(0)
            })
            .optional()?;
        match state.as_deref() {
            None => Err(Error::Invalid),
            Some("cancelled") => Ok(()),
            Some("running") => {
                let (state, message) = match result {
                    Ok(asset) => ("done", asset),
                    Err(text) => ("failed", text),
                };
                self.db.execute(
                    "UPDATE queue_job SET state=?2,message=?3 WHERE id=?1 AND state='running'",
                    params![id, state, message],
                )?;
                Ok(())
            }
            Some(_) => Err(Error::Invalid),
        }
    }

    /// Startup: a job left running by a crash or exit returns to the front of the pending line.
    pub fn recover_jobs(&self) -> Result<()> {
        self.queue_ready()?;
        self.db.execute(
            "UPDATE queue_job SET state='pending',message='Interrupted; will retry.' WHERE state='running'",
            [],
        )?;
        Ok(())
    }

    /// Opt-in automation: new books whose original format is `from` convert to `target`.
    /// An empty target disables the rule.
    pub fn set_rule(&self, from: &str, target: &str, options: &serde_json::Value) -> Result<()> {
        self.queue_ready()?;
        let from = from.trim().to_lowercase();
        if from.is_empty() || !(options.is_object() || options.is_null()) {
            return Err(Error::Invalid);
        }
        if target.trim().is_empty() {
            self.db
                .execute("DELETE FROM queue_rule WHERE source=?1", [&from])?;
            return Ok(());
        }
        if !super::advanced::targets(&from).contains(&target.trim()) || from == target.trim() {
            return Err(Error::Route);
        }
        let raw = serde_json::to_string(options).map_err(|_| Error::Invalid)?;
        self.db.execute(
            "INSERT INTO queue_rule(source,target,options) VALUES(?1,?2,?3)
             ON CONFLICT(source) DO UPDATE SET target=excluded.target,options=excluded.options",
            params![from, target.trim(), raw],
        )?;
        Ok(())
    }

    pub fn rules(&self) -> Result<Vec<(String, String, serde_json::Value)>> {
        self.queue_ready()?;
        let mut st = self
            .db
            .prepare("SELECT source,target,options FROM queue_rule ORDER BY source")?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(a, b, c)| Ok((a, b, serde_json::from_str(&c).map_err(|_| Error::Invalid)?)))
            .collect()
    }

    /// Queues the rule for the book's original format, if any and not already satisfied.
    pub fn auto_enqueue(&self, book: &str) -> Result<usize> {
        self.queue_ready()?;
        let format: Option<String> = self
            .db
            .query_row(
                "SELECT format FROM asset WHERE book_id=?1 AND conversion IS NULL ORDER BY added_at,rowid LIMIT 1",
                [book],
                |x| x.get(0),
            )
            .optional()?;
        let Some(format) = format else { return Ok(0) };
        let Some((_, target, options)) = self.rules()?.into_iter().find(|r| r.0 == format) else {
            return Ok(0);
        };
        let have: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM asset WHERE book_id=?1 AND format=?2)",
            params![book, target],
            |x| x.get(0),
        )?;
        if have || format == target {
            return Ok(0);
        }
        self.enqueue(&[Request {
            book: book.into(),
            source: None,
            target,
            options,
        }])
    }
}
