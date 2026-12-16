# Advanced conversion — Linux x86_64, 0.10.0-alpha.1

2026-12-16. Tests used disposable libraries, unprotected books and local helpers.

## Reproduction

```sh
cargo fmt --all --check
cargo clippy --workspace --locked --offline --all-targets -- -D warnings
HANNI_REQUIRE_PRINT=1 cargo test --workspace --locked --offline
node --check apps/desktop/src/layout.js
python3 apps/desktop/tests/publisher.py
python3 apps/desktop/tests/kindle.py
cargo build --release --locked --offline -p hanni-desktop
unshare -Urn python3 apps/desktop/tests/routes.py target/release/hanni-convert samples/*
```

Supply one distinct readable sample per input format in `samples/`, including
a PDF with a text layer. Python 3.11+ is required for the matrix. For OCR,
install Tesseract and set `TESSDATA_PREFIX` to a directory with trained data
when running from source. The Linux package includes the two models below.

## Observations

- 187 Rust tests passed. The integrated tests reopen and export all ten prose
  outputs, compare bytes, reject stale previews and cross-book assets, retain
  original metadata by default, and check independent TXT and EPUB positions.
  A paused job rolled back during publication. Closing and reopening with an
  interrupted job recovered one copy; a committed job was not replayed.
- Network namespace without external connectivity: 129 conversions across
  14 inputs; 143 SHA-256 checks, SQLite integrity and foreign keys passed.
  Each of EPUB, TXT, DOCX, HTML, HTM, RTF, FB2, FB2.ZIP, KEPUB, AZW3 and
  MOBI had ten targets, PDF had eleven and CBZ and CBR had four each.
  Samples included Alice, Diario del faro, Luz de mar and a short letter.
  The matrix verifies publication and hashes, not visual fidelity.
- Additional offline run: 29 files verified. Converted a bilingual image-only
  scan with `spa+eng` and recovered “Una mañana de octubre entramos en la
  bahía” and “The lighthouse stands beside the quiet sea”. Checked generated
  PDF text with `pdftotext`, split a CBR into three CBZ volumes and completed
  two queued jobs after pause and resume.
- Wayland, keyboard and Orca: imported a 65,163-byte DOCX, opened Ctrl+G,
  selected Paperwhite, compared rendered pages and saved a 30,153-byte
  AZW3. Orca announced the profile, preview, save action and completion.
  The illustration changed to grayscale. Both reports counted 125 words and
  one image; navigation changed from three entries to one and was flagged.
  A subsequent queued EPUB conversion completed in the same edition.
- Qt publisher layout, selection, persistent colors and annotation removal
  passed. Simulated MTP inventory, interruption, readback, removal and mixed
  batch checks passed. No physical device or Windows/macOS pass for this build.

## Interpretation and limits

Reports are heuristic. Text excerpts are capped at 64 KiB. PDF structural
counts can be approximate; RAR contents are decoded by the comic helper,
not fully audited by the quality scanner. OCR cannot reliably capture text
inside images on pages with substantial digital text. Raster PDF output
drops the text layer. The AZW3 comic writer creates full-width illustrations,
not fixed-layout KF8. Styles and navigation can change across formats.
A multivolume preview shows the combined pages before archive splitting.
The tests do not establish fidelity for every book or device.

Offline data: Tesseract `tessdata_fast`, Apache-2.0, SHA-256:

- `eng.traineddata`: `7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2`
- `spa.traineddata`: `6f2e04d02774a18f01bed44b1111f2cd7f3ba7ac9dc4373cd3f898a40ea6b464`

---

# TXT to EPUB 3 — Linux validation, 0.2.0

A plain text reader shows the author's hard line breaks but provides no
linked chapters. For prose on a narrow display, the EPUB adds a table of
contents, semantic headings, language metadata and paragraphs that reflow.
No network service, Java runtime or external converter is needed by Hanni.

## Reproduce

Save the following as `Viaje.txt` in UTF-8 with LF endings and a final LF.
SHA-256: `f98deed35f2f73a731eff99f895ce1f8d3196c3471c41876d20013617f20c925`.

```text
Capítulo 1 — El río

Ana vio el sol & la luna
desde el puente. 3 < 5.

Capítulo 2 — La estación

«¡Llegamos!», dijo José.
El tren salió al amanecer.
```

Run `./target/release/hanni-desktop ./local/conversion-check Viaje.txt`
with a new library. Confirm the import, choose **Convert to EPUB…**, select
Spanish, leave chapter detection and line joining enabled and create the EPUB.
Use `epubcheck "$file"` and `ace-puppeteer -o report "$file"` with the
resulting EPUB path. These are development checks, not bundled dependencies.
The identifier and timestamp can differ between runs.

## Observations

- On nested Wayland, the pointer workflow and a keyboard-only run both
  completed. From import review, Shift+Tab and Enter added the TXT. Ctrl+F,
  Enter and three Tabs reached conversion with the wide details pane open.
  Orca announced the heading count, language, settings and create action.
  Initially focus interrupted the completion message; the focused button
  now describes both formats. The retest produced “Open EPUB button” and
  “Both TXT and EPUB are available for this book.” Logs capture generated
  speech, not a human usability study.
- Kate opened the managed TXT and Okular displayed both EPUB chapters.
  The original and managed TXT hashes matched. Using Chromium 148 on the
  extracted XHTML, three Tabs and Enter in `nav.xhtml` reached
  `text.xhtml#c2`. After normalizing whitespace the headings and paragraphs
  matched the source. At 320 CSS pixels, doubling font size from 16 to
  32 px increased the first paragraph height from 18 to 111 px without
  horizontal overflow. eSpeak NG synthesized 11.23 seconds of Spanish
  speech from the extracted headings and paragraphs.
- EPUBCheck 5.4.0 (EPUB 3.3 rules): zero errors and warnings. Ace by DAISY
  1.4.6 initially reported a missing package `xml:lang`. After adding it,
  the package, content and navigation checks reported no issues.
- Escape dismissed the preview. Cancelling an active 8,100,000-byte TXT
  conversion returned focus to conversion and left only TXT and metadata.
  Automated tests cover a writer failure after 10,000 headings, changed
  source bytes, occupied paths, invalid text, line-break settings, restart,
  independent repair and conversion provenance. Run
  `cargo test --locked -p hanni-desktop --test conversion`.
- A copy of a three-book schema 3 library upgraded to 4 with identical
  asset IDs, filenames, book associations, hashes and original paths.
  SQLite integrity and foreign key checks passed.
- With `unshare -Urn` and `strace -f -e trace=network` around Hanni, a
  separate import and conversion run recorded zero IPv4 or IPv6 socket
  events. The check follows child processes, not independently activated
  desktop services. The converter uses local files and SQLite only.

## EPUB to Kindle KF8 — 0.6.0

On Linux, a keyboard-only Wayland run with Orca converted a full-length
EPUB 2 novel through the desktop. Hanni displayed 37 contents entries.
The input and managed copy shared a SHA-256 before and after conversion.
The exported AZW3 matched the managed 1,721,771-byte file.

KindleUnpack 0.83 identified KF8 version 8. All 37 NCX labels matched;
each linked to a distinct document with matching normalized body text
(case-folded, excluding punctuation and spaces). All 36 original JPEG
byte streams were in the AZW3. EXTH 201 pointed at the exact source
cover. KindleUnpack also treated that same record as a thumbnail, so
counting only the images in its repacked EPUB would undercount by one.

After the simulated MTP test, the packaged Linux desktop 0.6.0 sent
the 1,721,771-byte AZW3 to the physical Paperwhite 12 over USB on
2026-12-15. The helper compared the full readback with the source,
and the receipt SHA-256 matched the folder export. The USB address
remained unchanged through verification. The owner confirmed indexing,
author, chapter navigation, images, formatting and adjustable font and
size. The library thumbnail remained absent in airplane mode after sleep
and wake.

The embedded cover and the library thumbnail are distinct. Hanni 0.6.0
writes only the book. Calibre's [MTP driver](https://github.com/kovidgoyal/calibre/blob/master/src/calibre/devices/mtp/driver.py#L679-L756)
also uploads and caches a JPEG. The generated file's EXTH 113 is Boko's
fixed placeholder `EBOK000000`. Do not reuse this as a shared thumbnail
key for different books.

On reconnection, a read-only MTP check confirmed that the AZW3 was
present and the thumbnail directory was accessible. The expected
`thumbnail_EBOK000000_EBOK_portrait.jpg` was missing. The sole matching
name had the additional suffix `.tmp.partial` and contained zero bytes.
This does not establish which process created it or why. No device files
were modified. A 331 × 500 JPEG was prepared locally from EXTH 201 for
a controlled thumbnail-only test.

With owner approval, a separate MTP test helper created only the missing
JPEG in `system/thumbnails`. Readback verified all 58,234 bytes by SHA-256
both immediately and in a second session. The AZW3 hash remained unchanged
and the zero-byte partial was left in place. After disconnecting USB,
the owner confirmed that the correct cover appeared in the Paperwhite
library. This validates the separate JPEG workaround for this book.

### Second physical AZW3 and automatic thumbnail

A second EPUB was converted through the desktop with a source-derived
EXTH 113 key. KindleUnpack exposed all six original navigation labels
and valid targets. All 40 original image streams were present. The Linux
desktop sent and verified a 6,396,534-byte AZW3 and a distinct 327 × 500
JPEG (68,962 bytes) in one session. A separate readback verified the
new book and confirmed that the previous AZW3 and JPEG hashes were
unchanged. The owner confirmed that the new cover appeared after the
first disconnect, without reconnecting, and the earlier book retained
its correct cover. The owner also confirmed navigation throughout the
new book's contents and correct display of images and formatting.

After restarting the Paperwhite 12 (firmware `5.18.5.0.1`) in airplane
mode, the owner confirmed that both AZW3 books retained their respective
library covers and reopened successfully.

Run `cargo test --workspace --locked --offline` and
`python3 apps/desktop/tests/kindle.py`. The tests include schema 4 to 5
migration with provenance, a generated EPUB 3 fixture, KF8 round trip,
collision and cancellation, export, corruption and binary USB handling.
