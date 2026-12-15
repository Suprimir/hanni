-- Catalog schema, version 1. Applied once inside the migration transaction by schema.rs,
-- which also sets application_id / user_version and writes catalog_meta('key_algorithm').
-- Timestamps are unix seconds (INTEGER). Ids are lowercase 36-char UUIDs.
CREATE TABLE catalog_meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT;

CREATE TABLE book (
  id            TEXT PRIMARY KEY CHECK (length(id) = 36 AND id = lower(id)),
  title         TEXT NOT NULL CHECK (title <> ''),
  sort_title    TEXT NOT NULL,
  folder        TEXT NOT NULL CHECK (folder <> '' AND folder NOT IN ('.', '..')
                  AND instr(folder, '/') = 0 AND instr(folder, char(92)) = 0),
  folder_key    TEXT NOT NULL UNIQUE,
  sidecar_stale INTEGER NOT NULL DEFAULT 0 CHECK (sidecar_stale IN (0, 1)),
  created_at    INTEGER NOT NULL DEFAULT (unixepoch()) CHECK (created_at >= 0),
  updated_at    INTEGER NOT NULL DEFAULT (unixepoch()) CHECK (updated_at >= 0)
) STRICT;

CREATE TABLE contributor (
  id           TEXT PRIMARY KEY CHECK (length(id) = 36 AND id = lower(id)),
  display_name TEXT NOT NULL CHECK (display_name <> ''),
  sort_name    TEXT
) STRICT;

CREATE TABLE contribution (
  book_id        TEXT NOT NULL REFERENCES book(id) ON DELETE CASCADE,
  contributor_id TEXT NOT NULL REFERENCES contributor(id) ON DELETE RESTRICT,
  position       INTEGER NOT NULL CHECK (position >= 0),
  role           TEXT NOT NULL DEFAULT 'author'
                   CHECK (role IN ('author', 'editor', 'translator', 'illustrator', 'other')),
  PRIMARY KEY (book_id, position),
  UNIQUE (book_id, contributor_id, role)
) STRICT;
CREATE INDEX contribution_by_person ON contribution(contributor_id);

CREATE TABLE asset (
  id           TEXT PRIMARY KEY CHECK (length(id) = 36 AND id = lower(id)),
  book_id      TEXT NOT NULL REFERENCES book(id) ON DELETE CASCADE,
  filename     TEXT NOT NULL CHECK (filename <> '' AND filename NOT IN ('.', '..')
                 AND instr(filename, '/') = 0 AND instr(filename, char(92)) = 0),
  filename_key TEXT NOT NULL,
  format       TEXT NOT NULL CHECK (format IN ('epub', 'pdf')),
  label        TEXT,
  size_bytes   INTEGER NOT NULL CHECK (size_bytes >= 0),
  sha256       TEXT NOT NULL CHECK (length(sha256) = 64 AND sha256 = lower(sha256)
                 AND sha256 NOT GLOB '*[^0-9a-f]*'),
  added_at     INTEGER NOT NULL DEFAULT (unixepoch()) CHECK (added_at >= 0),
  UNIQUE (book_id, filename_key)
) STRICT;
CREATE INDEX asset_sha256 ON asset(sha256);

CREATE TABLE import_job (
  id         TEXT PRIMARY KEY,
  book_id    TEXT NOT NULL,
  asset_id   TEXT NOT NULL,
  folder     TEXT NOT NULL UNIQUE,
  folder_key TEXT NOT NULL UNIQUE,
  filename   TEXT NOT NULL,
  size_bytes INTEGER NOT NULL,
  sha256     TEXT NOT NULL,
  title      TEXT NOT NULL,
  author     TEXT,
  state      TEXT NOT NULL CHECK (state IN ('planned', 'published')),
  created_at INTEGER NOT NULL DEFAULT (unixepoch()) CHECK (created_at >= 0)
) STRICT;
