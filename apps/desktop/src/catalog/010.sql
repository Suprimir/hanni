-- Edition details are one versioned unit for previews, recovery and undo.
ALTER TABLE book ADD COLUMN details TEXT NOT NULL DEFAULT '{}'
    CHECK(json_valid(details) AND json_type(details)='object');
CREATE INDEX book_isbn ON book(json_extract(details,'$.isbn'));
CREATE TABLE saved_search (
    name_key TEXT PRIMARY KEY, name TEXT NOT NULL, query TEXT NOT NULL
) STRICT;
CREATE TABLE edition_review (
    fingerprint TEXT PRIMARY KEY, decision TEXT NOT NULL CHECK(decision IN ('related','distinct'))
) STRICT;
CREATE TABLE edit_history (
    seq INTEGER PRIMARY KEY, changes TEXT NOT NULL CHECK(json_valid(changes))
) STRICT;
