-- Original locations are advisory. Never use them to resolve a managed asset.
ALTER TABLE asset ADD COLUMN source_path TEXT;
ALTER TABLE import_job ADD COLUMN source_path TEXT;
