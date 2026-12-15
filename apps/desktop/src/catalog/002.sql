-- Catalog schema, version 2: persistent per-book favorite flag. Applied inside the migration
-- transaction by schema.rs, on top of version 1 (fresh catalogs) or an existing version 1 catalog.
ALTER TABLE book ADD COLUMN favorite INTEGER NOT NULL DEFAULT 0 CHECK (favorite IN (0, 1));
