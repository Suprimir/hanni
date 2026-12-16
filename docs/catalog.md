# Catalog examples

[Back to Hanni](../README.md) · [User guide](user-guide.md)

## Try the metadata preview

With stable Rust installed, run the headless example from the repository root:

```sh
cargo run --locked -p hanni-desktop --example preview -- "path/to/book.epub"
```

This prototype reads the first title and creator from the first EPUB package.
It uses the filename when the title is missing. It reads UTF-8 metadata
from stored or deflated entries without extracting files or importing the book.
It does not validate the whole publication. See [local checks](../CONTRIBUTING.md#local-checks).

### Managed library layout

Add `--layout` before the book path to preview a new managed record:

```sh
cargo run --locked -p hanni-desktop --example preview -- --layout "path/to/book.epub"
```

```text
books/
└── Foundation - Isaac Asimov [a81f24bc901e]/
    ├── Foundation.epub
    └── metadata.json
```

Only the folder carries a short book ID. Copying the EPUB to a reader keeps
its filename clean. Distinct files of the same format can use a known label
such as `Foundation (Converted).epub`, or a number such as `Foundation (2).epub`.
Editions with different credits get separate records, even when they share an author.
The recovery JSON pairs each relative filename with its full asset UUID and
records the full book UUID. Catalog edits should not rename files automatically.

This command prints a draft for an empty destination. It generates fresh IDs
per run and writes neither the book nor the JSON to disk.

## Try the persistent catalog

Use a new local directory for this development example. Each invocation opens
the library exclusively, creating it if needed, then closes it on exit.

```sh
cargo run --locked -p hanni-desktop --example catalog -- ./library import "path/to/book.epub"
cargo run --locked -p hanni-desktop --example catalog -- ./library search
cargo run --locked -p hanni-desktop --example catalog -- ./library search "Asimov"
cargo run --locked -p hanni-desktop --example catalog -- ./library rename BOOK_ID "New title"
cargo run --locked -p hanni-desktop --example catalog -- ./library credit BOOK_ID illustrator "Alex Lee"
cargo run --locked -p hanni-desktop --example catalog -- ./library link OTHER_BOOK_ID illustrator CONTRIBUTOR_ID
```

Replace uppercase placeholders with the UUIDs printed by the commands.
Import copies one EPUB, verifies its SHA-256 and keeps the source intact.
A matching hash and size return the existing ID without another copy.
The current reader imports the first creator as an author. Add other credits
explicitly: `credit` creates a new identity and `link` reuses one. Roles are
`author`, `editor`, `translator`, `illustrator` and `other`. Search matches
literal text in titles and contributor names using Unicode case folding.

`library.db` is authoritative. The [SQLite schema](../apps/desktop/src/catalog/001.sql)
stores relative names. Edits update the catalog and `metadata.json` without
renaming or rewriting book files. On restart, Hanni verifies pending publications
and retries pending metadata writes. Conflicting files require review.

See [backup and recovery](user-guide.md#back-up-restore-and-repair) before moving a library.
