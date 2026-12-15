# Hanni

Hanni is the working name of a local ebook manager inspired by Calibre.
The goal is to help you organize your books and prepare a copy for your
e-reader without having to look up which formats it supports.

**Status:** Early prototyping. There is no installable release yet.

See the [approved desktop design](apps/desktop/assets/README.md) for the
library layout, light and dark themes, and compact view.

Hanni uses Rust with [Rune](https://github.com/anomalyco/rune) and
[Rune Kit](https://github.com/anomalyco/rune/tree/dev/crates/rune-kit)
for the desktop interface. The [modular architecture](reports/Hanni%20modular%20architecture.md)
keeps library logic independent of the UI and file format engines.

Hanni targets Linux, Windows, and macOS, starting with Linux. See the
[platform validation plan](ROADMAP.md#desktop-platforms) and the
[MVP roadmap](ROADMAP.md).

## Product vision

Hanni aims to bring library management, conversion, device transfer, and
reading together in one local application. Longer term, the same library
could support editing, annotations, optional synchronization, and extensions.

### The first workflow we want to test

1. Add a book and see where Hanni keeps it.
2. Find it by title or author after restarting the application.
3. Open it in an external reader and locate the original file.

Later, readers should be able to choose a device without knowing which
formats it supports. Prefer a compatible copy, explain when conversion
would help, and let readers adjust the recommended settings.

### Accessibility and usability

Use everyday language and visible labels: “Add books” instead of “Import
resources.” If a step fails, preserve the work and offer a way forward.
Support keyboard navigation, visible focus, and screen reader labels.
Communicate progress and errors without relying on color alone.

### Evaluating the first prototype

Ask a newcomer to add a sample book, restart Hanni, and find and open
the book without button hints. Check whether they can identify the original
and the library copy. Repeat with a keyboard alone and a screen reader.

## Run the desktop library

From the repository root, with stable Rust:

```sh
cargo run --locked -p hanni-desktop
```

By default Hanni opens or creates `Hanni Library` in your home directory.
To use a different library, pass its root folder (the one containing
`library.db`), for example:

```sh
cargo run --locked -p hanni-desktop -- ./local/demo-library
```

Only one process can open a library at a time. Opening a version 1 catalog
upgrades it to version 2 for favorites. Older builds reject the newer schema.
To back up a library, close Hanni and copy the entire library folder.

**Add books** reviews one EPUB at a time. Check the source, destination
and copy size before choosing **Add to library**. Identical files are
identified by size and SHA-256 and can be skipped. Escape cancels the
remaining reviews and keeps previously confirmed copies. You can also
start a review by passing EPUB paths after the library folder:

```sh
cargo run --locked -p hanni-desktop -- ./local/demo-library "path/to/book.epub"
```

Title changes and favorites belong to the catalog; the source
file is untouched. Use **Ctrl+F** to search by title or author, **Enter**
to focus the selection and **↑/↓** to move between rows. **Open book**
uses the system reader. **Show library copy** locates the managed file.

## Try the metadata preview

With stable Rust installed, run the headless example from the repository root:

```sh
cargo run --locked -p hanni-desktop --example preview -- "path/to/book.epub"
```

This prototype reads the first title and creator from the first EPUB package.
It uses the filename when the title is missing. It reads UTF-8 metadata
from stored or deflated entries without extracting files or importing the book.
It does not validate the whole publication. See [local checks](CONTRIBUTING.md#local-checks).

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

`library.db` is authoritative. The [SQLite schema](apps/desktop/src/catalog/001.sql)
stores relative names. Edits update the catalog and `metadata.json` without
renaming or rewriting EPUBs. On restart, Hanni verifies pending publications
and retries pending metadata writes. Conflicting files require review.

For a backup, close Hanni and copy the entire library directory. Restore it
to an empty location, run `search` there and check file hashes against
`metadata.json`. A metadata file alone is not a complete backup.

## Privacy

Hanni is designed for offline use without telemetry. Read about
[local diagnostics and manual bug reports](PRIVACY.md) or
[report a vulnerability privately](SECURITY.md).

## Contributing

Start with the [contribution guide](CONTRIBUTING.md) and
[code of conduct](CODE_OF_CONDUCT.md). For implementation and review,
see the [coding style](CODE_STYLE.md).

- [Versioning and releases](CONTRIBUTING.md#versioning-and-releases)
- [Changelog](CHANGELOG.md)
- [Authors and contributors](AUTHORS.md)

## License

Copyright © 2026 Suprimir

Hanni is free software. You can redistribute it and/or modify it under the
terms of the GNU General Public License as published by the Free Software
Foundation, either version 3 of the License, or (at your option) any later version.

Hanni is distributed without any warranty, including the implied warranties
of merchantability or fitness for a particular purpose. See the [license](LICENSE)
for details.

SPDX-License-Identifier: `GPL-3.0-or-later`
