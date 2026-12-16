# Library organization — Linux x86_64, 0.11.0-alpha.1

2026-12-16. All tests used temporary catalogs and local, unprotected files.

## Reproduce

```sh
cargo fmt --all --check
cargo clippy --workspace --offline --locked --all-targets -- -D warnings
HANNI_REQUIRE_PRINT=1 cargo test --workspace --locked --offline
python3 apps/desktop/tests/publisher.py
python3 apps/desktop/tests/kindle.py
cargo build --release --workspace --bins --locked --offline
cargo run --release --locked --offline --example organization_probe -- 10000
```

The workspace suite passed 193 tests with zero failures. Formatting, Clippy,
Qt publisher rendering and the simulated Kindle regressions passed.

Use local English and Spanish Tesseract models for OCR. See the
[organizer guide](../docs/user-guide.md#organize-your-library-ctrlo) for queries.

## Catalog, recovery and file integrity

- Open a copy of a schema 9 library from M5.4 in a network namespace.
  Compare every asset before and after the upgrade: all 29 retained their
  identifiers, book associations, relative paths, sizes, SHA-256 hashes and
  conversion records. Rehashing the files, SQLite integrity and foreign-key
  checks passed. Older builds require the untouched backup.
- `apps/desktop/tests/organizer.rs` checks a stale two-edition preview,
  conflicting changes during undo, shared author identity, closed/reopened
  catalogs, malformed inputs and a blocked recovery JSON write. Database
  updates commit together; failed JSON writes are retried on reopen.
- Tests cover equivalent ISBN-10/13 values, same-title books with different
  authors, identical bytes, review persistence and changed evidence.
  Duplicate grouping uses recorded hashes; it is not an integrity scan.
- Convert TXT to EPUB with library metadata, import the result into a second
  catalog and verify the private collection stays out. A local scan proposes
  a missing ISBN, preserves an edited publisher and discards cancelled work.
  Optional extraction skips unsupported originals and files over 64 MiB.
  It does not contact metadata providers or infer reading status.

## Native keyboard and Orca

In an isolated Weston session, import DOCX, PDF and HTML editions. Use
Ctrl+O to assign a series and volume, then select all three, add Ocean and
Book club, review the differences and save. Orca announced the fields,
review and save result. SQLite contained both labels on all three editions.
Save `tag:Ocean -format:pdf` as Ocean reading; two editions matched.
Compare the DOCX and PDF with the same title and primary author, mark
them related, then open the reviewed list. The pending count fell to zero
and the database retained both editions. An initial keyboard run issued
Tab before focus settled; repeating after focus landed reached Compare.

The first undo attempt used temporary history written by an intermediate
M6 development build before author counts were recorded. That unreleased
snapshot format is incompatible; published schema 9 has no such history.
In the release build, add Spring and April to the three books under
`unshare -Urn`. Restart the release build and review undo using Orca.
It announced “Restored 3 editions.” The three original Ocean tags remained
and Spring was removed. The isolated edit and separate migration traces
(`strace -f -e trace=network`) contained zero IPv4 or IPv6 events. Orca
was checked separately with the desktop accessibility bus available.

## Scale

One release run with 10,000 synthetic editions and descriptions, on the
development machine. Times cover catalog loading and in-memory matching,
not rendering or disk verification. The probe checks result counts.

| Operation | Result | Time |
| --- | ---: | ---: |
| Load and build search text | 10,000 | 166 ms |
| `bahia` with accented titles | 10,000 | 1.23 ms |
| Unmatched text | 0 | 1.38 ms |
| `tag:coast rating:>=4 format:epub` | 2,000 | 1.64 ms |
| Scan for duplicate candidates | 0 | 17.1 ms |

The earlier unmatched search took 155 ms because it normalized descriptions
on every query. The catalog worker now prepares that text during loading.
This trades memory for search latency. The probe does not simulate 10,000
sidecar writes. Windows, macOS and physical device testing are outside
these Linux results.
