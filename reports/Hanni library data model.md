# Hanni's catalog starts with books and assets

**Hanni should model M1 as a small SQLite catalog of `book` rows that own one or more `asset` rows (files), with shared `contributor` identities and ordered `contribution` rows per book and a derived search index.** A book is the stable identity and the editable description. An asset is one managed file with its own UUID, relative filename, format, size and SHA-256. Hash is evidence for a skip prompt, never a key. Editions need no table yet: two editions with the same title are simply two books, and a nullable relation table can group them later. Calibre, Zotero, Kavita and Komga each confirm parts of this shape, but none supplies it whole ([calibre](https://github.com/kovidgoyal/calibre/blob/a4a4d5f1fae7739c17015b0d276065bf59e14275/resources/metadata_sqlite.sql#L103-L108), [Zotero](https://github.com/zotero/zotero/blob/301205bfeee5f3b2058e64287bc3b70072a70264/resource/schema/userdata.sql#L206-L215), [Komga](https://github.com/gotson/komga/blob/72fe1d6586a7e701a5d32400f6327f7831915013/komga/src/main/kotlin/org/gotson/komga/domain/model/Book.kt)). The catalog is authoritative; `metadata.json` is a recovery copy that must carry enough to verify files and rebuild descriptions, which the current draft in [`layout.rs`](../apps/desktop/src/layout.rs) does not yet do (no SHA-256, no contributor list). Every ambiguous case, from duplicates to damaged sidecars, should be shown to the user, who chooses; Hanni never skips silently. A local probe, [`catalog_probe.py`](catalog_probe.py), passed **67/67 checks** on SQLite 3.55.0 and Python 3.14.10. It is experimental: it tests SQLite behavior and a Python stand-in for the Rust code, not Hanni itself.

This report builds on the [modular architecture](Hanni%20modular%20architecture.md) and [product roadmap](Hanni%20product%20roadmap.md) reports. Where they differ, the [README](../README.md), [ROADMAP](../ROADMAP.md) and `layout.rs` take precedence. This report records the research proposal. The [Rust adapter](../apps/desktop/src/catalog/mod.rs) and [first migration](../apps/desktop/src/catalog/001.sql) now implement its initial managed EPUB subset. The implementation uses integer timestamps, stores the pending title and author for recovery, and searches folded text directly rather than using FTS5.

## Comparable tools split identity, files and metadata differently

**Calibre** is the closest reference. One `books` row owns metadata; `data` rows hold formats with `UNIQUE(book, format)`, so there is one file per format and no hash column ([`data`](https://github.com/kovidgoyal/calibre/blob/a4a4d5f1fae7739c17015b0d276065bf59e14275/resources/metadata_sqlite.sql#L103-L108)). Authors sit in a link table with no order column, identifiers are `UNIQUE(book, type)`, and a book has one series ([`identifiers`](https://github.com/kovidgoyal/calibre/blob/a4a4d5f1fae7739c17015b0d276065bf59e14275/resources/metadata_sqlite.sql#L115-L119), [`books_series_link`](https://github.com/kovidgoyal/calibre/blob/a4a4d5f1fae7739c17015b0d276065bf59e14275/resources/metadata_sqlite.sql#L44)). Only languages carry an explicit `item_order` ([L23-L26](https://github.com/kovidgoyal/calibre/blob/a4a4d5f1fae7739c17015b0d276065bf59e14275/resources/metadata_sqlite.sql#L23-L26)). Hanni's README allows several distinct files of one format, so it should key files by asset UUID and keep contributor order explicit. Calibre's recovery pattern transfers well: a `metadata_dirtied` table queues books whose sidecar is stale ([L130](https://github.com/kovidgoyal/calibre/blob/a4a4d5f1fae7739c17015b0d276065bf59e14275/resources/metadata_sqlite.sql#L130)), and `restore.py` rebuilds from per-book `metadata.opf` files, treating files with extensions such as `jpg` and `opf` as non-ebook ([restore.py](https://github.com/kovidgoyal/calibre/blob/a4a4d5f1fae7739c17015b0d276065bf59e14275/src/calibre/db/restore.py#L42)). Calibre also puts the integer book ID in the folder name and budgets path components at 100 characters, or 40 on Windows ([backend.py](https://github.com/kovidgoyal/calibre/blob/a4a4d5f1fae7739c17015b0d276065bf59e14275/src/calibre/db/backend.py#L712-L713)). Hanni's short-UUID folder with a full-UUID sidecar is a deliberate variation. I found no edition entity in calibre; distinct editions are separate books.

**Zotero** gives each attachment its own item row with a parent link, `linkMode`, `path`, `storageHash` and sync fields ([`itemAttachments`](https://github.com/zotero/zotero/blob/301205bfeee5f3b2058e64287bc3b70072a70264/resource/schema/userdata.sql#L206-L215)). Stored files use `storage:`-prefixed paths and linked files may be base-directory relative ([attachments.js](https://github.com/zotero/zotero/blob/301205bfeee5f3b2058e64287bc3b70072a70264/chrome/content/zotero/xpcom/attachments.js#L336), [placeholder](https://github.com/zotero/zotero/blob/301205bfeee5f3b2058e64287bc3b70072a70264/chrome/content/zotero/xpcom/attachments.js#L41)). The schema has a `storageHash` column, but I did not verify its algorithm or how Zotero uses it, so this report draws no conclusion about Zotero's hash use. What I did verify is narrower: `duplicates.js` cleans ISBNs and converts them to ISBN-13 for grouping ([source](https://github.com/zotero/zotero/blob/301205bfeee5f3b2058e64287bc3b70072a70264/chrome/content/zotero/xpcom/duplicates.js#L212-L215)), and the documented comparison fields are title, DOI, ISBN, year and creators ([docs](https://www.zotero.org/support/duplicate_detection), last updated 2017 and possibly outdated). Creators use an ordered join, `UNIQUE(itemID, orderIndex)`, over rows shared by name tuple ([`itemCreators`](https://github.com/zotero/zotero/blob/301205bfeee5f3b2058e64287bc3b70072a70264/resource/schema/userdata.sql#L285)), and the schema has no work entity, only generic relations ([`itemRelations`](https://github.com/zotero/zotero/blob/301205bfeee5f3b2058e64287bc3b70072a70264/resource/schema/userdata.sql#L254)).

**Kavita and Komga** are folder-scanned multi-user servers. Kavita nests Series → Volume → Chapter → files, and the chapter holds metadata plus a file list ([Chapter.cs](https://github.com/Kareadita/Kavita/blob/85721e1a452e0a204876a5b2abe50d4bc1ae09b0/Kavita.Models/Entities/Chapter.cs), [MangaFile.cs](https://github.com/Kareadita/Kavita/blob/85721e1a452e0a204876a5b2abe50d4bc1ae09b0/Kavita.Models/Entities/MangaFile.cs)). Komga's book holds exactly one file with an optional hash and a `oneshot` flag, so a standalone book still has a series row ([Book.kt](https://github.com/gotson/komga/blob/72fe1d6586a7e701a5d32400f6327f7831915013/komga/src/main/kotlin/org/gotson/komga/domain/model/Book.kt), [Series.kt](https://github.com/gotson/komga/blob/72fe1d6586a7e701a5d32400f6327f7831915013/komga/src/main/kotlin/org/gotson/komga/domain/model/Series.kt)). Both protect user edits with per-field lock flags and keep progress and collections in user-owned tables ([BookMetadata.kt](https://github.com/gotson/komga/blob/72fe1d6586a7e701a5d32400f6327f7831915013/komga/src/main/kotlin/org/gotson/komga/domain/model/BookMetadata.kt), [ReadProgress.kt](https://github.com/gotson/komga/blob/72fe1d6586a7e701a5d32400f6327f7831915013/komga/src/main/kotlin/org/gotson/komga/domain/model/ReadProgress.kt)). Komga's trash can restore metadata when moved files reappear with matching hashes, if hashing was enabled ([docs](https://komga.org/docs/guides/trash)). Neither models editions. The lessons for Hanni are negative ones: do not make a series the mandatory parent, do not let names decide identity, and keep manga concepts such as volume ranges out of the core.

For works and editions, Open Library groups editions under a work for search ([API docs](https://openlibrary.org/dev/docs/api/search)), and IFLA's LRM separates Work, Expression, Manifestation and Item ([ISBD-M](https://iflastandards.info/ISBDM/docs/intro/i024.html)). My mapping, which is interpretation rather than sourced, is that a Hanni `book` resembles a manifestation and an `asset` an item. Work grouping needs authority control an offline app lacks, and a wrong group is harder to undo than none, so M1 omits it.

## The M1 schema is five main tables and a rebuildable index

The diagram shows the **proposed** M1 catalog. A small `catalog_meta` table (not drawn) holds the key-algorithm version, and `PRAGMA user_version` holds the schema version.

```mermaid
erDiagram
    BOOK ||--o{ CONTRIBUTION : "ordered by position"
    CONTRIBUTOR ||--o{ CONTRIBUTION : "credited as"
    BOOK ||--|{ ASSET : "owns files"
    BOOK |o--o{ IMPORT_JOB : "planned, then removed"
    BOOK {
        text id PK "full lowercase UUID"
        text title
        text sort_title
        text folder "single component under books/"
        text folder_key UK
        int sidecar_stale
    }
    CONTRIBUTOR {
        text id PK
        text display_name
        text sort_name
    }
    CONTRIBUTION {
        text book_id PK,FK
        int position PK
        text contributor_id FK
        text role
    }
    ASSET {
        text id PK "full UUID"
        text book_id FK
        text filename "relative to folder"
        text filename_key "UK with book_id"
        text format
        text label
        int size_bytes
        text sha256 "indexed, not unique"
    }
    IMPORT_JOB {
        text id PK
        text book_id "planned, may not exist yet"
        text asset_id
        text folder UK
        text sha256
        text state "planned or published"
    }
```

Deferred entities attach to the same IDs without changing these tables. This second diagram is also **proposed** and untested.

```mermaid
erDiagram
    BOOK ||--o{ IDENTIFIER : "scheme and value, repeatable"
    BOOK ||--o{ BOOK_RELATION : "kind: edition-of, translation-of"
    BOOK }o--o{ COLLECTION : "membership"
    ASSET ||--o| READING_STATE : "M4, opaque locator"
    ASSET |o--o{ ASSET : "derived_from, M2"
```

The proposed DDL lives in `SCHEMA_M1_PROPOSED` inside the probe, and its constraints were smoke-tested with 15 checks. That shows the DDL loads and rejects the listed bad rows. It does not show the design is right, and it does not exercise Rust code.

| Table | Minimal columns | Constraints and invariants |
| --- | --- | --- |
| `book` | `id`, `title`, `sort_title`, `folder`, `folder_key`, `sidecar_stale`, `created_at`, `updated_at` | `id` is a 36-character lowercase UUID. `title` is **not unique**. `folder` is one path component (no `/` or `\`). `folder_key` is globally `UNIQUE`. |
| `contributor` | `id`, `display_name`, `sort_name` | Full UUID. Names are not unique. |
| `contribution` | `book_id`, `contributor_id`, `position`, `role` | Primary key on book and position. Unique per book, contributor and role. Roles: author, editor, translator, illustrator or other. |
| `asset` | `id`, `book_id`, `filename`, `filename_key`, `format`, `label`, `size_bytes`, `sha256`, `added_at` | `UNIQUE (book_id, filename_key)`. `filename` is relative to the book folder. `sha256` is 64 lowercase hex, indexed but **not unique**. Several assets of one format are allowed. |
| `import_job` | `id`, `book_id`, `asset_id`, `folder`, `folder_key`, `filename`, `size_bytes`, `sha256`, `state`, `created_at` | Written after duplicate review and before staging. `folder` and `folder_key` are `UNIQUE` among jobs only. Check committed paths and reserve the destination on disk separately. State is `planned` or `published`. |

Beyond these constraints, several rules live in application code because SQL cannot or should not express them. Every connection must run `PRAGMA foreign_keys=ON`, since SQLite leaves foreign keys off by default ([SQLite docs](https://sqlite.org/foreignkeys.html)); the probe confirmed an orphan insert succeeds without it. A book must have at least one asset when committed. Editing a book sets `sidecar_stale`, and sidecar regeneration clears it, echoing calibre's dirty queue. Editing never renames files, matching the README. Deleting a book removes catalog rows by cascade, but deleting its files is a separate confirmed step; the probe verifies only the catalog cascade. Stored keys must come from one Unicode algorithm, because SQLite's `NOCASE` folds only ASCII ([datatype docs](https://sqlite.org/datatype3.html)). The probe's Python `key()` is a stand-in for the `caseless` and `unicode-normalization` logic in `layout.rs`, which was **not** tested. Record the algorithm version in `catalog_meta` and recompute keys on upgrade. Finally, the 12-hex folder prefix is not a key. `layout.rs` extends it to 16 and 32 characters on conflict, and its comments say the importer must still reserve the directory exclusively.

**Edition-specific credits (M1 decision).** A book represents one edition. An original and an illustrated edition can share an author UUID while only the latter credits an illustrator. Files with different credits belong to separate records. A contributor may hold several roles on one book. Never link identities by name alone. Removing a book removes its credits, not the contributors. Restrict deletion of credited contributors.

Store contributor UUIDs, names, roles and positions in each recovery JSON. Editing a credit affects one book; explicitly renaming a shared contributor invalidates the search entries and recovery JSON of every linked book. Report conflicting names for the same UUID during recovery rather than accepting the last file read.

The experimental `SCHEMA_V1` uses a different join without unique positions. It stores a folder path including `books/` and tests one new asset per job. Adding an asset to an existing book still needs a separate recovery test.

Defer identifiers, series, custom covers and linked files beyond the first managed prototype. The preview reader returns only a title and first creator, so ISBNs are not yet extracted. When they are, use `identifier(book_id, scheme, value, original)` with a normalized ISBN-13, `UNIQUE(book_id, scheme, value)` and an index but **no global uniqueness**. An ISBN identifies a publication or edition format ([ISBN Users' Manual](https://www.nb.no/content/uploads/2018/04/ISBN-International-Users-Manual-7th-edition_absolutely_final.pdf)), not a file, and publishers and EPUBs reuse or omit them. M1 displays embedded covers with a text fallback. Cache regenerated thumbnails separately; preserve any future user-supplied artwork in backups. Linked files need a different path model, so add them later with `storage_mode` rather than overloading `filename`.

## Editions and extra formats are rows, not merges

Three match tiers give the user control without hiding anything. An identical SHA-256 and size means the same bytes; Hanni offers to skip, and a skip performs no writes. The probe confirmed that the lookup finds the existing asset and that `total_changes` and row counts do not move, but it models only the lookup, not the prompt. The same normalized ISBN-13, once identifiers exist, is a warning that this may be the same edition in another format. A similar title and first contributor is a hint only. The probe's same-title, different-bytes case produced two books, which is the behavior the ROADMAP's M1 exit requires.

For any match the user chooses among the actions that apply: skip, import as a separate book, or add as another file of the existing book. The last is an M1 interface decision the schema already supports. Hanni never picks for them, and a non-interactive caller stops and reports. A **unique hash would break legitimate cases**, such as one file kept under two books, so the index stays plain. A later conversion adds an asset to the same book with a nullable `derived_from_asset_id` plus converter and settings, matching the roadmap's "separate format of the same book". Add those columns when M2 starts rather than guessing now.

## Search is derived, bounded and rebuildable

Keep FTS5 tables out of the authoritative data: write them in the same transaction as the book, and provide a rebuild-from-catalog routine. The probe's standalone tables need that routine because the FTS5 `rebuild` command applies to external-content tables ([FTS5](https://sqlite.org/fts5.html)). `unicode61` with `remove_diacritics 2` matched "cafe" to "Café", "alvarez" to "Álvarez", a Cyrillic title, and a prefix query. It could not find the single character 京 inside an unsegmented Japanese run. The `trigram` tokenizer found a 3-character CJK substring and folded ASCII case, but it did **not** fold accents ("cafe" missed "Café") and returned nothing for a 2-character `MATCH`, though a `LIKE` scan of the same table worked. The practical design is `unicode61` for ordinary queries plus a trigram table or `LIKE` fallback for CJK. I did not measure index size, ranking or speed at 10,000 books. Editing a title or contributor must rewrite the FTS row. Before committing to a Rust binding, verify its bundled SQLite version and that FTS5, `trigram` and `STRICT` are compiled in; I did not confirm minimum versions from the docs.

## Backup and recovery put the catalog first and report every mismatch

**Backup.** Copy the catalog with the online backup API or `VACUUM INTO`, then copy `books/` ([backup API](https://sqlite.org/backup.html), [VACUUM](https://sqlite.org/lang_vacuum.html)). The probe showed that copying only `catalog.db` in WAL mode lost un-checkpointed commits (the copy had no `book` table), while both safe methods produced consistent copies with FTS intact. Catalog and files are two snapshots, not one atomic unit. Pause library changes throughout the snapshot, include the library manifest, and verify each relative path, size and digest on restore. WAL does not work over network filesystems ([WAL docs](https://sqlite.org/wal.html)). The probe also confirmed one writer at a time (a second writer got "database is locked") and that a hard kill left only committed data with `integrity_check` ok. Power-loss durability, `synchronous` settings and cross-filesystem staging are untested.

**Interrupted import.** Write an `import_job`, stage the file and `metadata.json`, publish by atomic rename without overwriting, then commit one catalog transaction ([atomic commit](https://sqlite.org/atomiccommit.html)). On restart, the probe's reconciliation handled five cases: nothing published (discard the job), published and verified (commit), committed but sidecar deleted (regenerate from the catalog), an unknown folder (report as orphan, leave intact), and a sidecar with a different `book_id` (report as ambiguous, do not adopt). A published folder is adopted only when the sidecar's book ID and the file's SHA-256 match the job. Hanni should still show even the "discard" and "commit" outcomes in a recovery summary; the probe's automatic actions are a lower bound on what a real importer needs, not the recommended interface.

**Sidecar mismatches.** I added a sidecar mismatch matrix to the probe, because the catalog and `metadata.json` can disagree. `verify_library` reports, without changing anything: missing folder, missing file, hash mismatch, extra file, missing or unreadable sidecar, a sidecar with a different book ID or title, and asset records that disagree in either direction. A catalog edit not yet mirrored shows up as a title difference, the stale-sidecar case. `rebuild_from_sidecars` into an empty catalog reports unreadable sidecars, missing files and hash mismatches instead of dropping them, and flags already-adopted folders on a second run. Its limits matter. The rebuild still *adopts* a book whose file is missing or altered, so a real importer must ask first. It has no repair interface and no precedence rule beyond "catalog authoritative". The probe's sidecar carries only book ID, title and files with SHA-256, so a rebuild loses contributors, unmirrored edits and the search index. The ROADMAP's restore exit criterion is "verify hashes and edits", so the primary restore path is the catalog backup plus `books/`, and sidecar rebuild is a fallback. To make the fallback worthwhile, `metadata.json` should carry the edited descriptive fields (title, ordered contributors and, later, identifiers) and each file's `sha256` and size. The `layout.rs` draft currently emits `asset_id`, `filename`, `format`, `title` and `author` only.

| Situation | Detected by | User choices (Hanni never decides alone) |
| --- | --- | --- |
| Identical bytes already present | indexed `sha256` lookup | Skip (no writes), or import anyway |
| Same ISBN or similar title | identifier or title key | Separate book, add as file of existing book, or skip |
| Folder with no job or book | folder scan | Adopt, leave, or move aside |
| Sidecar differs from catalog | `verify_library` | Regenerate sidecar, adopt sidecar values, or leave |
| File missing or hash changed | `verify_library` | Restore from backup, re-import, or keep the record flagged |
| Damaged sidecar during rebuild | `rebuild_from_sidecars` | Repair it, or exclude that folder with the finding kept in a report |
| Newer `user_version` than the app | open-time check | Refuse to open; SQLite will not refuse for you |

## What the probe can and cannot show

`catalog_probe.py` is a reproducible, stdlib-only script. It creates and deletes a temporary directory and makes no network calls. Run it with `python3 -I reports/catalog_probe.py`; exit code 0 means every check passed. The revised probe passed **67/67 checks** on Linux with SQLite 3.55.0 and Python 3.14.10.

Its limits are material. It tests SQLite and Python, not the Rust code, bindings or bundled SQLite. It ran only on Linux, so Windows and macOS path behavior (NFD file names, case-insensitive volumes, length limits, rename semantics) is untested. It has no power-loss, large-library or performance test. Its recovery model is simplified: one asset per job, no retry, no directory fsync. The sidecar tests exercise detection codes, not user choice. The migration fixture has no dependent rows. The proposed DDL and the table above have never run inside Hanni.

## Conclusion

The central decision is less about tables than about where authority sits. Calibre's database-first design with dirty-queued sidecars and Zotero's separate attachment identity both fit Hanni's roadmap, but each leaves gaps Hanni should close: explicit contributor order, repeatable files per format, hash as plain evidence, and a sidecar that can verify rather than merely describe. Putting `sha256`, size and edited fields into `metadata.json` is the one change outside the catalog on which M1's restore exit criterion depends, and `layout.rs` should gain them before the importer relies on it.

The deferred list is short and cheap to attach because IDs are stable: identifiers and ISBN warnings, series, custom artwork, linked files, collections, edition relations, derived-asset columns for M2, reading state for M4, and a sidecar repair interface. Two questions remain open for validation rather than design: whether plain FTS with a CJK fallback is fast enough on a realistic library, and how the interface presents "add as file of an existing book" so a newcomer can predict the outcome.
