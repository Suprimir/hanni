# Changelog

Notable changes to Hanni are recorded here. This file follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project's
[Semantic Versioning policy](CONTRIBUTING.md#versioning-and-releases).

## [Unreleased]

## [0.1.0] - 2026-12-15

Back up the closed library before opening it. Development catalogs at
schema 1 or 2 upgrade automatically to schema 3. Older builds cannot
open the upgraded database. Original paths are recorded for new imports.

### Added

- Native Linux library with list and cover views, light and dark themes,
  keyboard search, favorites, edition-specific title and primary author edits.
- EPUB review, duplicate detection, available-space checks, original-file
  lookup and verified opening in the system reader.
- Library checks, recovery of missing or changed copies, and retryable
  conflicts that leave unrelated books accessible.
- Local SQLite catalog example with verified EPUB copies, edition-specific
  credits, title edits, Unicode search and interrupted import recovery.
- Read-only EPUB metadata preview for development, with a filename fallback.
- Managed library layout preview with readable ebook filenames and a draft
  recovery record.
- Initial product vision and accessibility criteria for preparing books for e-readers.
- Privacy and security policies for local diagnostics and manual issue reporting.
- Contribution guidelines, coding conventions, and a code of conduct.
