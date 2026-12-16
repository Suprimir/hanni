-- Rebuild to widen the format constraint, preserving existing identities.
ALTER TABLE asset RENAME TO old_asset;
DROP INDEX asset_sha256;
CREATE TABLE asset (
  id           TEXT PRIMARY KEY CHECK (length(id) = 36 AND id = lower(id)),
  book_id      TEXT NOT NULL REFERENCES book(id) ON DELETE CASCADE,
  filename     TEXT NOT NULL CHECK (filename <> '' AND filename NOT IN ('.', '..')
                 AND instr(filename, '/') = 0 AND instr(filename, char(92)) = 0),
  filename_key TEXT NOT NULL,
  format       TEXT NOT NULL CHECK (format IN ('epub', 'pdf', 'txt', 'azw3', 'mobi', 'fb2', 'fb2.zip', 'kepub', 'cbz', 'cbr', 'html', 'htm', 'rtf', 'docx')),
  label        TEXT,
  size_bytes   INTEGER NOT NULL CHECK (size_bytes >= 0),
  sha256       TEXT NOT NULL CHECK (length(sha256) = 64 AND sha256 = lower(sha256)
                 AND sha256 NOT GLOB '*[^0-9a-f]*'),
  added_at     INTEGER NOT NULL DEFAULT (unixepoch()) CHECK (added_at >= 0),
  source_path  TEXT,
  conversion   TEXT CHECK (conversion IS NULL OR json_valid(conversion)),
  UNIQUE (book_id, filename_key)
) STRICT;
CREATE INDEX asset_sha256 ON asset(sha256);

INSERT INTO asset(id,book_id,filename,filename_key,format,label,size_bytes,sha256,added_at,source_path,conversion)
SELECT id,book_id,filename,filename_key,format,label,size_bytes,sha256,added_at,source_path,conversion FROM old_asset;
DROP TABLE old_asset;
