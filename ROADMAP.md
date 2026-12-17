# Hanni roadmap

**Product direction:** Build a complete ebook ecosystem in stages. Start
with a local library, then add conversion, transfer, and reading. Each stage
should be useful on its own. The [research report](reports/Hanni%20product%20roadmap.md)
informs the design; this roadmap sets the delivery order.

**First usable release: M1.** A newcomer can add a book, find it again after
restarting Hanni, and open it in an external reader without an account,
network connection, or dedicated device. M1 supports managed EPUB 2 and EPUB 3 copies.
See the [Linux validation record](reports/library-validation.md).

## Desktop platforms

Target all three platforms from the start. Validate the first MVP on Linux.
Keep platform-specific paths, dialogs, and external reader integration
outside the library core.

| Target | Validation plan | Evidence so far |
| --- | --- | --- |
| Linux | Develop on Wayland and test the full workflow with keyboard and Orca. | Validated on nested Wayland with Orca and Okular. |
| Windows | Use a VM to test launch, import, Unicode paths, restart, search, and opening a book. | [Windows 10 VM](reports/platform-validation.md): native desktop, 40 integration tests and all 129 conversion routes passed. |
| macOS | Build the desktop app and run non-graphical tests on a GitHub-hosted macOS runner. Arrange a hands-on Mac test with VoiceOver before claiming support. | Pending. |

Before reorganizing the interface, see the [post-M6 validation record](reports/platform-validation.md).

[GitHub Actions](.github/workflows/ci.yml) builds the desktop and runs core
tests on all three systems. Track build results separately from hands-on
validation. A successful build alone does not establish desktop support.
Record the OS version, architecture, environment, and workflows tested.
Do not extrapolate VM graphics performance or USB behavior to physical PCs.

## M0 — Define the library prototype

- [x] Choose a [two-crate modular monolith](reports/Hanni%20modular%20architecture.md).
  Keep library policy in `hanni-core` and compose adapters in `hanni-desktop`.
- [x] Verify the offline preview contract with a fixture reader and a real
  EPUB metadata reader. The first proof runs without a window.
- [x] Preview the [managed layout](docs/catalog.md#managed-library-layout) with
  readable filenames, a short folder ID, and full IDs in recovery metadata.

- [x] Select Rust with Rune and Rune Kit for the desktop UI. Both Linux
  prototypes sustained roughly 60 requested updates per second with 10,000
  synthetic records. Hands-on review favored the continuity of Rune's
  transitions over the abrupt changes in the GPUI prototype.
- [x] Adopt [Library (proposal D)](apps/desktop/assets/README.md) as the
  desktop reference: list first, optional covers, filters and book details.
- [x] Pin Rune and its required Cargo patches together. Start from the
  [tested revision](https://github.com/anomalyco/rune/tree/1cb1da99e5bf03fd888a2a7e7c94203f362be105)
  and verify a clean build before adopting updates.
- [x] Select Linux as the first validation host and Orca as the screen reader.
- [x] Validate the file chooser, searchable list, progress announcement, and retry dialog with keyboard
  and screen reader, including reduced motion.
- [x] Research a [SQLite catalog model](reports/Hanni%20library%20data%20model.md)
  and probe identity, duplicate handling, and recovery in Python.
- [x] Give contributors independent UUIDs and scope roles and credit order
  to each edition through `contribution`. Never merge people by name alone.
- [x] Validate the proposal with Rust and rusqlite, including a restore
  into a new library and a check that edited metadata survives.
- [x] Compare managed copies with links to existing files. Prototype managed
  copies first. Record the space cost, backup strategy, and behavior when
  the source moves. Keep book identity separate from file paths and hashes.
- [x] Prepare synthetic unprotected EPUB 2, EPUB 3, and PDF samples with
  SHA-256 hashes. Include a duplicate, two editions with the same title,
  missing metadata, a malformed file, and an unwritable library location.

**Exit:** Record the platform, toolkit, storage decision, fixture manifest,
and expected outcomes. Demonstrate the prototype with keyboard navigation
and a screen reader. Physical e-reader selection can wait until M3.

## M1 — Local library MVP

- [x] Connect the Rune library view to the local catalog. Exercise search,
  keyboard navigation, favorites, title edits and compact book details on Linux.
- [x] Verify the native chooser and external reader workflow on Wayland,
  including keyboard focus at desktop and compact widths in both themes.

- [x] Review one EPUB at a time. Preview the source, library location and
  copy size. Preserve the original and verify the reviewed bytes on import.
- [x] Check available disk space and make the original discoverable after import.
- [x] Persist managed EPUB IDs and relative paths. Reserve names without
  overwriting and regenerate pending `metadata.json` files from the catalog.
- [x] Check destination length before staging and present recovery conflicts
  without blocking access to unaffected records.
- [x] Show cover, title, and author with text fallbacks. Allow local metadata
  edits, search by title or author, and opening in an external reader.
- [x] Offer to skip identical files without merging distinct editions.
- [x] Document how to restore the catalog and books together from a backup.

**Exit:** After restarting offline, find and open each supported sample.
For managed copies, repeat with the source moved. Restore into an empty
location and verify hashes and edits. Skipping a duplicate adds no records;
both same-title editions remain available. Interrupted imports leave no
broken entries. A newcomer can recover from an unsupported file and a
read-only destination without coaching.

## M2 — Convert a book locally

- [x] Convert a managed EPUB to AZW3 locally, preview navigation, and
  keep both verified formats under the same edition.

- [x] Import UTF-8 TXT and produce a reflowable EPUB 3 with chapter links.
- [x] Preview settings, override language, headings and line breaks, or
  cancel. Keep both files on the edition and record conversion provenance.

[Linux validation and reproducible sample](reports/conversion-validation.md).

**Exit:** Open both formats independently. Verify unchanged source bytes,
preserved text, and no partial output after cancellation or failure. For
EPUB output, require zero EPUBCheck errors, review warnings and Ace findings,
and test navigation, speech, and resizing. Compare with the original to
confirm the intended reading benefit.

## M3 — Export and transfer

- [x] Verify AZW3 import, author, contents links, images and typography on the Paperwhite.
- [x] Confirm library cover display on the Paperwhite after a separate JPEG upload.
- [x] Automate thumbnail transfer with distinct, stable identifiers and
  check that two different AZW3 books retain their own covers.
- [x] Verify both AZW3 books reopen and retain their covers after an offline restart.

- [x] Export to a folder with format selection, a reason, a destination
  preview and an editable filename. Offer conversion for TXT-only books.
- [x] Stage, verify and publish without overwriting. Handle cancellation,
  retry and cleanup. See [Linux folder checks](reports/export-validation.md).
- [x] Discover mounted Linux volumes, check the reviewed destination and
  offer a non-forced unmount. Tested with simulated removable storage.
- [x] Verify TXT transfer, indexing and display on a Kindle Paperwhite
  (12th generation) using a separate USB MTP probe.
- [x] Confirm TXT reopening after a restart in airplane mode on Kindle
  firmware `5.18.5.0.1`.
- [x] Integrate Linux Kindle TXT transfer with byte verification and
  conflict-aware retries. Direct MTP writes are not atomic.
- [x] Verify desktop TXT upload and readback on the physical Paperwhite.
- [x] Simulate interrupted MTP writes and retries with persistent storage
  at 10%, 25%, 50%, 75% and 99%. See [results](reports/export-validation.md#repeated-interruption-tests--simulated-mtp).
- [x] Recover matching partial books on same-name retry in simulated MTP.
- [x] Validate a physical cable pull and same-name retry on the Paperwhite (no partial exposed).

**Exit:** Exported hashes match the selected files. Test collisions, full
storage, permission denial, cancellation, and interrupted writes. Require
zero overwrites or partial final copies. Clean up owned temporary files
on reconnection and retry without reimporting.

For device claims, record host OS, model, firmware, and route. Verify hashes,
eject, confirm import, open, and reopen after restarting offline. Without
hardware, report folder export only.

## M3.1 — Kindle batches and device library

- [x] Select several editions with keyboard-accessible controls. Keep
  selection separate from the book currently shown in the details pane.
- [x] Review filenames, formats, space and conflicts together. Offer local
  AZW3 conversion for selected EPUBs that need it, preserving originals.
- [x] Send sequentially, verify each book and report cover status separately.
  Stop between books on cancellation. On disconnect, require a fresh review
  and retry pending items without duplicating verified copies.
- [x] Show a read-only device inventory with available space. Distinguish
  filename matches from verified copies and keep device-only entries visible.
- [x] Add explicit removal of selected device copies with a destination
  summary and confirmation. Preserve local editions and unrelated files.
- [x] Exercise mixed batches, interrupted retries, keyboard and Orca with
  [simulated MTP](reports/export-validation.md#kindle-batch-workspace--linux-070-rc1).
- [x] Record the owner's successful manual test of the Kindle workspace on the Paperwhite.
- [x] Confirm batch cover display and device-only removal on the physical Paperwhite.

**Exit:** Send a mixed batch including an existing copy and a conflict.
Interrupt one transfer, reconnect, finish pending items and verify hashes,
covers and counts. Check keyboard and screen reader feedback. Test removal
with a disposable copy and verify the original and other books remain intact.

## M4 — Read inside Hanni

- [x] Read reflowable EPUB editions and generated copies. Support chapter
  navigation, text resizing, and local reading progress.
- [x] Render publisher XHTML and CSS offline on Linux.
- [x] Keep external readers available and store reading state separately
  from book files.

- [x] Check restart and keyboard navigation with Orca on Linux. See [reader results](reports/reader-validation.md).

**Exit:** Open a book from the library, navigate to another chapter, resize
text, and resume at the same passage after restarting offline. Verify keyboard
and screen reader navigation and an unchanged book hash.

## M4.1 — Unified reading experience

- [x] One entry point and one Rune window for editorial and personal styles.
- [x] Use one text anchor across style changes, resize and restart.
- [x] Add viewport pagination, continuous scroll, full screen, line height,
  letter spacing and page transitions with reduced motion support.
- [x] Check navigation and reflow with the offscreen engine and Orca.

## M4.2 — Reading tools

- [x] Bookmarks and four highlight colors with editable notes and undo.
- [x] Find inside the EPUB and navigate directly to matches.
- [x] Offer English definitions without network access.
- [x] Estimate remaining section time and record local reading totals.

## M5.1 — Fixed-layout PDF on Linux

- [x] Import unprotected PDFs, preserve their bytes and show first-page covers.
- [x] Reuse the reader with fit page, fit width, zoom and continuous scroll.
- [x] Navigate by thumbnail or page number. Resume after restarting offline.
- [x] Search, select, highlight and annotate PDF text; bookmark scanned pages.
- [x] Validate offline rendering, keyboard access, Orca and verified export.
  See [reader validation](reports/reader-validation.md).

## M5.2 — DRM-free MOBI and AZW3

- [x] Import metadata and covers, preserve originals and reject encrypted input.
- [x] Read in the shared reader with search, annotations and resume.
- [x] Preview and create a separate EPUB. Verify folder exports.
- [x] Check Linux offline decoding and keyboard access with Orca.
  See [reader validation](reports/reader-validation.md).

## M5.3.1 — FictionBook and Kobo

Goal: open DRM-free FB2, FB2.ZIP and KEPUB in the shared reader without
requiring a conversion or rewriting the original.

- [x] Import metadata, cover and original, including compound extensions.
- [x] Verify navigation, illustrations, search, annotations and resume.
- [x] Publish an optional EPUB and export either file without overwriting.
- [x] Validate offline operation, malformed inputs and catalog migration.

See [reader validation](reports/reader-validation.md).

## M5.3.2 — Comics and manga

- [x] Import and export CBZ and CBR, preserving originals and natural page order.
- [x] Add single and double pages, manga direction, vertical strips and zoom.
- [x] Reuse thumbnails, page jumps, notes, bookmarks and local resume.
- [x] Check offline image decoding and keyboard navigation on Linux.
  See [reader validation](reports/reader-validation.md).

## M5.3.3 — Documents

Goal: read local HTML/HTM, RTF and DOCX in the integrated reader.

- [x] Preserve and export the original with verified hashes.
- [x] Read headings, tables, text formatting and embedded images offline.
- [x] Create an optional EPUB and keep notes and progress with the edition.
- [x] Validate malformed input, active content, accessibility and migration.

## M5.4 — Advanced offline conversion (0.10.0-alpha.1)

- [x] 01 Plan routes through EPUB or page rasters; verify originals and derivatives.
- [x] 02 Provide a conversion center with multiple copies, history, export and removal.
- [x] 03 Offer device profiles and named user presets.
- [x] 04 Preserve publisher styling or customize typography, spacing, colors and fonts.
- [x] 05 Decode legacy text, clean page artifacts and apply literal or regex edits.
- [x] 06 Detect headings, edit navigation and split or join plain-text sections.
- [x] 07 Resize, compress, deduplicate and adapt images for e-ink.
- [x] 08 Extract PDF text, recognize scans locally and offer fixed-page conversion.
- [x] 09 Build comics from folders, split spreads and volumes, support RTL and webtoons.
- [x] 10 Edit output metadata and preserve, replace or generate covers.
- [x] 11 Compare text and rendered pages before publishing.
- [x] 12 Persist batch jobs, retry interrupted work and automate imports by opt-in rule.
- [x] 13 Inspect format structure, references, text and image changes; report warnings.

See [Linux validation and limits](reports/conversion-validation.md).

## M6 — Advanced library organization (0.11.0-alpha.1)

- [x] 6.1 Migrate existing editions in place and persist extended details in recovery JSON.
- [x] 6.2 Edit series, volume, publisher, publication year, language, ISBN and description.
- [x] 6.3 Assign tags, collections, reading status, ratings and favorites; rename or combine groups.
- [x] 6.4 Search with fields, ranges, exclusions and alternatives; save dynamic shelves and sort results.
- [x] 6.5 Select multiple editions, review edits, commit atomically and undo after restart.
- [x] 6.6 Compare file hashes, normalized ISBNs and title/author candidates; record reversible decisions.
- [x] 6.7 Find missing details, propose local metadata and pass selected public fields into conversion.
- [x] 6.8 Validate migration, accessible keyboard interaction, recovery, original hashes and scaling.

See [organization validation](reports/organization-validation.md). Further
device support, optional sync and plugins remain separate decisions.
DRM removal is out of scope.

## Checks for every milestone

- Test the new workflow without button hints, then with keyboard alone and
  a screen reader. Record completion, prompts, errors, and recovery. Retest
  failures, including focus loss or unannounced status changes.
- Preserve originals. For local workflows, block and monitor outbound traffic,
  including child processes. Require no network attempts, queued uploads, or
  private book data in diagnostics. Follow the [privacy policy](PRIVACY.md).
- Milestones describe outcomes, not version numbers. Use the
  [release policy](CONTRIBUTING.md#versioning-and-releases) when shipping.
