# Hanni

**Hanni 0.11.0-alpha.1** is an offline desktop library for unprotected EPUB 2,
EPUB 3, PDF, CBZ, CBR, MOBI, AZW3, FB2, FB2.ZIP, KEPUB, HTML, HTM, RTF, DOCX and TXT books. Convert books locally while keeping the originals.

See the [approved desktop design](apps/desktop/assets/README.md) for the
library layout, light and dark themes, and compact view.

Hanni uses Rust with [Rune](https://github.com/anomalyco/rune) and
[Rune Kit](https://github.com/anomalyco/rune/tree/dev/crates/rune-kit)
for the desktop interface. The [modular architecture](reports/Hanni%20modular%20architecture.md)
keeps library logic independent of the UI and file format engines.

Linux is the primary platform. A [Windows test build](docs/windows.md) has been
[validated in a Windows 10 VM](reports/platform-validation.md). macOS is pending. See the
[platform validation plan](ROADMAP.md#desktop-platforms) and the
[MVP roadmap](ROADMAP.md).

## Product vision

Hanni aims to bring library management, conversion, device transfer, and
reading together in one local application. Longer term, the same library
could support editing, annotations, optional synchronization, and extensions.

### Local library workflow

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

### Evaluating usability

Ask a newcomer to add a sample book, restart Hanni, and find and open
the book without button hints. Check whether they can identify the original
and the library copy. Repeat with a keyboard alone and a screen reader.

## Run the desktop library

On Linux, use a desktop session with a working file chooser portal. Only
external opening needs an associated EPUB reader (tested with Okular).
Build with stable Rust from the repository root:

```sh
cargo build --release --locked -p hanni-desktop
./target/release/hanni-desktop
```

The first build needs the dependencies in `Cargo.lock`. Once built, Hanni
does not need a network connection. Run the executable directly or pass an
explicit library folder and optional EPUB, PDF, CBZ, CBR, MOBI, AZW3, FB2, FB2.ZIP, KEPUB, HTML, HTM, RTF, DOCX or TXT files to review:

```sh
./target/release/hanni-desktop ./local/demo-library "path/to/book.epub"
```

By default Hanni opens or creates `Hanni Library` in your home directory.
A library root contains `library.db` and `books/`. Only one Hanni process
can use it at a time. If opening fails, **Choose library folder** selects
another root for the current session. Pass that path again on the next run.

**Upgrading:** back up the entire folder before opening a development
catalog. Versions 1–9 migrate to schema 10 automatically in a transaction.
Older builds cannot open the upgraded catalog. To roll back, use the old
build with the untouched backup. Imports from schemas 1 and 2 have no recorded source path.

### Organize your library (Ctrl+O)

Select an edition, open **Organize library** and choose **Edit metadata**.
Use comma-separated names for tags and collections. A book can belong to
several collections. Reading status is your own label, independent of the
position stored by the reader. Rate books from 1 to 5 or leave them unrated.
ISBN-10 is checked and stored as ISBN-13. A volume needs a series.

- **Edit multiple books** starts with the current library view. Select shown
  books, filter again, and keep selecting. Add, remove or replace tags and
  collections. Blank batch fields are ignored; **Clear** removes a value.
  Review the differences for each edition before saving.
- **Review last edit for undo** can undo up to ten organizer saves across
  restarts. A later conflicting change blocks undo. Quick edits outside the
  organizer, smart shelves and duplicate decisions have separate controls.
- **Collections, tags & series** opens a group. Use **Manage** to rename a
  group, combine it with an existing name or remove the label everywhere.
  Removing a series clears its volume numbers. Book files stay in place.
- **Review duplicates** compares recorded file hashes and sizes, checked
  ISBNs and normalized titles with the same primary author. Review a group,
  organize its members together, mark related editions or keep them
  distinct. Reopen decisions under reviewed groups. A match never merges
  or deletes files. Use **Library check** to verify current file bytes.
- **Missing metadata** finds incomplete fields. New imports read optional
  local metadata from EPUB, KEPUB, FB2, FB2.ZIP, DOCX and CBZ. Check older
  files up to 64 MiB to preview missing values. Nothing is fetched online.
- **Search, sort & smart shelves** saves a query by name. Smart shelves
  update when books are added or edited. Use **All books** to clear filters.

Use the same expressions in the library search bar (**Ctrl+F**):

| Example | Result |
| --- | --- |
| `bahia tag:viajes -status:finished` | Match “bahía” and tag Viajes, excluding finished books |
| `collection:"Book club" rating:>=4` | Members rated four or five |
| `format:epub year:>=2000 language:es` | EPUB copies or originals, Spanish including regional codes |
| `series:"The coast" volume:<3` | Earlier volumes; choose Series to order numerically |
| `missing:isbn \| missing:author` | Editions missing either value |

Spaces combine conditions; a separate `|` starts another alternative. Quote
phrases. Other fields include `title`, `author`, `publisher`, `description`,
`isbn` and `favorite:true`. Status values: `unread`, `reading`, `finished`,
`paused`, `abandoned`. Use `missing:status` for unassigned editions.
See [organization validation](reports/organization-validation.md).

### Add, find and open books

1. Choose **Add books** and select one or more EPUB, PDF, CBZ, CBR, MOBI, AZW3, FB2, FB2.ZIP, KEPUB, HTML, HTM, RTF, DOCX or TXT files. Review the title,
   source, proposed destination and copy size. Hanni checks path length and
   available space before staging, with a 1 MiB allowance for metadata.
   **Add to library** copies the file and verifies the bytes. **Skip** leaves
   a duplicate out. **Esc** cancels remaining reviews, keeping completed ones.
2. Search by title or author with **Ctrl+F**. Press **Enter** to focus the
   selection and **↑/↓** to move between rows. Switch between **List** and
   **Covers**, use **Details** to hide or show the right pane, or select a
   book in a narrow window to open its details. **Esc** returns to the list.
   Set `HANNI_REDUCE_MOTION=1` to force reduced motion.
3. **Edit details** changes the title and primary author on that edition
   only. Clearing the author removes the primary credit. Additional credits
   stay in order. Neither edits nor favorites change or move the EPUB.
4. **Open externally** verifies the managed file before requesting the system
   reader. **Show library copy** locates it in the file manager. **Show
   original** locates the source when its recorded path and contents still
   match. Moving the source does not affect the managed copy.

### Read local documents

Add an HTML or HTM file (up to 16 MiB), RTF or DOCX (up to 64 MiB).
Choose **Read in Hanni** (Ctrl+R). The reader adapts the text to your
window, with headings in **Contents** (Ctrl+T), search (Ctrl+F), notes
and bookmarks. **Convert to EPUB…** saves a separate EPUB 3 after review.
**Export to folder…** can also copy the verified original unchanged.

- HTML uses the page title, author metadata, semantic formatting, internal
  links and embedded raster images. Adjacent files, remote resources,
  scripts and author CSS are excluded. Use self-contained HTML for images.
- RTF supports Unicode, common code pages, emphasis, basic tables, heading
  styles and supported embedded pictures.
- DOCX includes the main text, heading styles, basic lists, tables and
  embedded raster images. Password-protected files, macro-enabled documents
  and legacy binary DOC files are unsupported. Word parts are limited to
  16 MiB each and 256 MiB in total.

This is a reflowable reading view. Complex layouts, fields, footnotes,
headers, precise pagination and drawings may change or be omitted.
Keep the matching `hanni-document` executable beside `hanni-desktop`.
No office suite or network service is required.

### Read comics, manga and webtoons

Add an unencrypted CBZ (ZIP) or CBR (RAR) and press **Ctrl+R**. Hanni
sorts page paths in natural order (2 before 10), uses the first page as
the cover and reads title, writer and manga direction from ComicInfo.xml
when available. The original archive is preserved and exported unchanged.

- **View** (Ctrl+J) sets left-to-right or right-to-left reading. Manga mode
  reverses the page order within spreads, clicks and left/right page turns.
  Page Down always goes forward.
- **Ctrl+D** switches between single and double pages. The cover stands
  alone. **Ctrl+P** switches to a continuous strip with no page gaps.
- **Ctrl++ / Ctrl+−** zoom relative to width. Pan with the arrow keys when
  zoomed in. **Ctrl+0** returns to fitted pages.
- **Pages** (Ctrl+T) offers thumbnails and page numbers. **Ctrl+B** saves
  a bookmark and **Ctrl+N** attaches a note. **Ctrl+L** opens the notebook.
  Page images have no text layer. The reader remembers direction, layout,
  zoom and position per edition.

Archives are limited to 256 MiB, 512 MiB unpacked and 10,000 image pages.
Each image may use up to 64 MiB, 40 megapixels and 32,000 pixels per side.
Supported images: JPEG, PNG, WebP and GIF (first frame). RAR features depend
on libarchive; some solid or multipart archives may not open.

Building `hanni-comic` requires C++20, pkg-config, Qt6Gui and libarchive.
Keep it next to `hanni-desktop` and install Qt image format plugins
(`qt6-imageformats` on Arch). No external archive application is needed.

### Read FictionBook and Kobo books

Select a DRM-free `.fb2`, `.fb2.zip`, `.kepub` or `.kepub.epub` file up
to 64 MiB. A FictionBook ZIP must contain just one FB2 file, up to 64 MiB
unpacked. Select the ZIP itself. Hanni reads it in memory. FictionBook
titles become navigation entries; inline emphasis, internal references
and supported embedded images carry over. Complex formatting can vary.

Use **Read in Hanni** (Ctrl+R) for either format. **Convert to EPUB…**
previews the contents and adds an optional EPUB to the same edition.
Conversion keeps Kobo span IDs for internal links and removes the
segmentation class. The library stores the original Kobo bytes as
`.kepub`; **Export to folder…** uses the Kobo suffix `.kepub.epub`.
The reader keeps progress and notes with the original even after conversion.

### Read MOBI and AZW3

Add a DRM-free MOBI or AZW3 up to 64 MiB. Choose **Read in Hanni** (Ctrl+R).
Hanni verifies the original and prepares an EPUB in memory. Search, notes,
bookmarks and reading position belong to the original edition. Legacy MOBI
layout may change; KF8 keeps publisher styles where available.

**Convert to EPUB…** previews the contents. **Create EPUB** adds a separate
file to the same entry. **Export to folder…** lets you choose either format.
Direct USB transfer is for UTF-8 TXT and unprotected AZW3.

Keep the matching `hanni-kindle-book` executable next to `hanni-desktop`.
The build above produces both. Decoding runs locally without Calibre or
an Amazon account. Protected books are rejected.

### Read a PDF inside Hanni

Add an unprotected PDF up to 256 MiB and 10,000 pages. Hanni uses the
embedded title and author when available, otherwise the filename supplies
the title. The first page is the cover. Select **Read in Hanni** (Ctrl+R)
to use the same window, notebook and reading tools as EPUB.

- **Pages** (Ctrl+T) shows six thumbnails at a time and a page number field.
  Use Page Up / Down to move between pages, or F11 for full screen.
- **View** (Ctrl+J) offers Fit page (Ctrl+0) and Fit width with continuous
  scrolling. Ctrl+P switches modes. Zoom with Ctrl++ / Ctrl+− or the toolbar.
  100% means page width. Use the wheel or Up / Down to scroll and Left /
  Right to pan when zoomed past the viewport width.
- Ctrl+F searches extracted words. Drag to select words within one page.
  Pick a color, attach a note or open the dictionary. Ctrl+B bookmarks
  a page. Search, selection and spoken text depend on a usable text layer.
  Image-only scans can be viewed and bookmarked; use the conversion center for offline OCR.
- Positions and annotations live in the local database. Folder export
  copies the original PDF, without flattening notes into it.

Building `hanni-pdf` requires a native Linux C++20 compiler, pkg-config,
Qt6Gui and poppler-qt6 development files. For distribution keep `hanni-pdf`
beside the desktop binary with the corresponding system libraries installed
(`poppler-qt6` on Arch Linux). The PDF helper is independent of WebEngine.

### Read an EPUB inside Hanni

Select **Read in Hanni** or press **Ctrl+R**. TXT editions use their
generated EPUB when available and otherwise open directly. The reader displays the book in
the library window. Switch between **Publisher** and **Personal** with
the toolbar or **Ctrl+D**. Both designs share the same text position.
The original EPUB is never rewritten.

- **Aa** (Ctrl+J) opens reading settings. Pick pages or continuous scrolling,
  margins, size, typeface, paper/sepia/night, line height and letter spacing.
  Text adjustments switch to Personal. Ctrl++ and Ctrl+- change text size.
- **Ctrl+P** switches between pages and scrolling. Use Left/Right or Page
  Up/Down to turn pages, or scroll with the wheel or Up/Down. In a paged
  view click the left or right side to turn. At a document boundary Hanni
  moves to the adjacent spine document. Chapter page counts depend on
  layout, and the book percentage is an estimate based on sections.
- **Contents** (Ctrl+T) jumps to a section. Ctrl+[ and Ctrl+] step through
  the contents, Home and End reach the book boundaries. Follow a link to
  another spine location and use Back or Backspace to return.
- **F11** hides the controls and enters full screen. Escape or a center tap
  exits full screen. Escape closes a panel, then returns to the library.
  `HANNI_REDUCE_MOTION=1` suppresses page transitions.
- Progress is saved locally per edition and file hash. On first opening a
  book read in earlier previews, Hanni tries the former publisher position
  first, otherwise the adjustable reader's passage. An old pixel offset
  can be approximate after reflow. Both legacy records remain intact.

On native Linux, Cargo builds the offscreen `hanni-layout` helper with
C++20, pkg-config and Qt 6 WebEngine Widgets development files (tested
with Qt 6.12). Keep the helper beside `hanni-desktop` for distribution and
install the matching Qt WebEngine runtime including QtWebEngineProcess.
The helper has no visible window. Without this engine Hanni falls back
to the basic passage reader. Windows test builds use the bundled Qt helpers.

The renderer targets reflowable EPUB screen styles, not print pagination
or fixed spreads. Unsupported fonts and proprietary styles can differ.
Scripts from books, frames, external navigation, downloads and network
resources are blocked. The input limits are 64 MiB, 256 MiB unpacked and
10,000 ZIP entries. **Open externally** remains available. To test the
layout engine run `python3 apps/desktop/tests/publisher.py` with fontconfig
and DejaVu Serif.

#### Reading tools (Linux, unified layout)

Open **Tools** (Ctrl+L) for the notebook, dictionary, search and reading
estimates. All are local to this edition and available offline.

- Ctrl+B toggles a bookmark. Ctrl+N adds a note at the current position.
  Select a notebook entry to return to it, or use Edit, Remove and Undo
  removal. Undo is available for the last removal until the book closes.
- Drag across text to select up to 4,096 UTF-16 units. The blue preview
  follows the selected words. Release or right-click a word to open the
  floating toolbar. Choose a color to save immediately, Note to review
  the excerpt and annotate it, or Look up for a short selection.
- Hover over a highlight to see its underline. Click it to change color,
  edit its note or delete it. Shift+F10 cycles through visible highlights.
  Delete removes the active highlight, Ctrl+Z restores the last removal,
  and Escape or a click elsewhere on the page dismisses the toolbar.
- Ctrl+F searches the book. Enter a word or phrase, press Enter and Tab
  through results. Activate a result to jump to it or choose Highlight
  or annotate. Backspace returns to the previous location. Search ignores
  case and accents, shows up to 200 matches and reports skipped documents.
  It targets UTF-8 XHTML and PDF text layers, not text inside illustrations.
- Ctrl+K opens the offline English dictionary. You can also look up a
  selection directly. The Linux preview includes WordNet 3.0 (see
  `WORDNET-LICENSE.txt`). For source builds, put the unmodified
  [WordNet archive](https://raw.githubusercontent.com/nltk/nltk_data/gh-pages/packages/corpora/wordnet.zip)
  beside the executable as `wordnet.zip`. SHA-256:
  `cbda5ea6eef7f36a97a43d4a75f85e07fccbb4f23657d27b4ccbc93e2646ab59`.
  The app never downloads it.
- Remaining time estimates use 220 words per minute to the end of the
  current spine document. Reading time counts intervals between reader
  actions up to two minutes each, excluding tool panels. Page turns are
  navigation actions, not a count of distinct printed pages.

### Conversion center (Ctrl+G)

Select a book and press **Ctrl+G**. Choose **Formats** to read, export or
reconvert a specific copy, review its history, send an AZW3 to Kindle on
Linux or remove a derivative. New conversions add copies to the edition.

1. Choose the output or a device profile. Profiles suggest dimensions,
   color and a destination. Adjust the settings and save a named preset.
2. Customize appearance, cleanup, contents, images, metadata or PDF and
   comic handling. For older TXT files, set the encoding under **Text cleanup**.
   To rename an index entry, enter its exact heading and the replacement
   under **Contents**, then choose **Rename**.
3. **Preview** compares text, counts and warnings. **Compare rendered pages**
   shows the local reader's interpretation; device pagination may differ.
   Save the reviewed copy or press **Esc** to discard it. **Convert** sends
   the job straight to the queue instead.
4. **Convert multiple books** uses the original of each selected edition.
   Existing outputs are skipped by default in this mode. Pausing stops the
   current attempt; resuming starts it again. **Automatic conversions**
   applies an opt-in rule to future imports of a given type.

Prose outputs: EPUB, AZW3, TXT, HTML, KEPUB, DOCX, FB2, RTF, MOBI and PDF.
EPUB is the working format. Export to a different format can simplify
tables, fonts, links and CSS. Use **Images to CBZ** to assemble a comic
from a folder. CBZ/CBR can produce CBZ volumes, PDF, fixed EPUB and
illustrated AZW3. PDF can become images (CBZ, fixed EPUB, PDF) or reflowable
text. Rasterizing a PDF removes the selectable text layer.

For scans choose a reflowable target and turn on OCR under **PDF & comics**.
Install Tesseract locally. The Linux archive includes English and Spanish
[tessdata_fast](https://github.com/tesseract-ocr/tessdata_fast) models
(Apache-2.0); set `TESSDATA_PREFIX` to a different data directory to use
other installed models. OCR runs on pages with fewer than 30 digital text
characters. Check names, columns and line breaks before saving.

Keep the matching helpers beside Hanni, including `hanni-print` (Qt6Gui).
See the [CLI guide](docs/conversion-cli.md) and [validation report](reports/conversion-validation.md).

### Convert a text book to EPUB 3

1. Add a non-empty UTF-8 `.txt` file up to 8 MiB. Hanni uses its filename
   without the extension as the title. Use **Edit details** before converting
   if you want another title or author in the EPUB.
2. Choose **Convert to EPUB…** in the details pane. Set **Book language**
   to match the text for speech and pronunciation. The button cycles through
   English (default), Spanish, French, German, Italian and Portuguese.
   It does not translate the text.
3. Review the opening passage and detected headings. Short lines beginning
   with a chapter marker such as `Chapter`, `Capítulo`, `#` or `##` followed
   by a space and text become headings and links. Switch **Contents** to
   title only for false matches or more than 10,000 headings.
   Blank lines separate paragraphs. **Join wrapped lines** replaces single
   line breaks with spaces; choose **Keep line breaks** for verse.
4. Choose **Create EPUB**. Press **Esc** or **Cancel** before publication
   to discard the conversion. **Open TXT** and **Open EPUB** use their
   respective system applications. Both files belong to one library entry.

This shortcut creates one EPUB per TXT edition. It never overwrites a
destination. Catalog edits after conversion do not rewrite the EPUB.
Back up both files: restoring a generated EPUB requires its exact bytes.
See [conversion validation](reports/conversion-validation.md).

### Convert EPUB to Kindle AZW3

1. Select an imported, unprotected EPUB. Choose **Convert to AZW3…**.
   Review the number of contents entries and the first few labels.
2. Choose **Create AZW3**. Hanni uses [Boko 0.6.0](https://github.com/zacharydenton/boko)
   locally to write KF8. Cancel before publication to discard the result.
   The EPUB and AZW3 share one library entry. The original stays intact.
3. Choose **Open AZW3** with a compatible system reader, **Export to
   folder…** → **Use AZW3 instead**, or **Send to Kindle…** on Linux.

Hanni reads the embedded EPUB metadata. Styling, fonts and page layout can
change. An EPUB without navigation may not have chapter links on Kindle.
The converter accepts up to 64 MiB per EPUB, entry and output, 256 MiB
total declared unpacked size and 10,000 entries. The shortcut creates one derivative;
Ctrl+G supports multiple copies. Back up both files. See [conversion checks](reports/conversion-validation.md).

### Export to a folder

1. Select a book and choose **Export to folder…**. Hanni prefers an
   existing EPUB. Choose **Use TXT instead** to copy the original text.
   If only TXT is available, you can copy it directly or convert it first.
2. Choose a writable destination outside the library. Edit the filename
   without its extension. Hanni adds `.epub`, `.azw3` or `.txt`. Check the full
   destination before choosing **Copy and verify**.
3. Use **Cancel export** or **Esc** before publication to stop. For a name
   conflict, change the name or folder. After a disconnection, reconnect
   the same folder and retry from the same library. Hanni checks its
   recorded temporary file before cleaning it up; it does not sweep
   unrelated `.part` files.
4. **Folder copy verified** shows the byte count and SHA-256. It confirms
   a matching file, not that a reading device imported it. If using a
   removable drive, eject it through your operating system before unplugging.

Export copies the selected file as-is. Catalog edits do not change the
embedded metadata. Protected or unsupported inputs cannot be exported.
See the [folder export checks](reports/export-validation.md).

#### Mounted drives on Linux

In **Export to folder…**, choose **Find mounted drives**. Hanni checks for
mounted USB and removable volumes under `/run/media`, `/media` and `/mnt`.
If yours is missing, mount it in the file manager, then scan again or use
**Choose folder…**. Hanni never mounts a drive automatically.

Select a destination to review the path, file size and available space.
Read-only destinations are blocked. If the volume disconnects or changes,
select it again before retrying. A `.kobo` folder on a removable volume
enables a reminder to check **My Books**; it does not identify the model.

At the root of a detected drive, **Unmount volume** asks GIO to unmount
that volume without forcing it. Close open files and use your file manager
if the request fails. Unmounting one volume does not eject a whole disk.
After safe removal, confirm that the reader actually lists and opens the book.
The mounted-drive workflow has only been tested with simulated storage.
A [separate USB MTP test](reports/export-validation.md#kindle-paperwhite-usb-probe--2026-12-15)
confirmed offline TXT reading on a 12th-generation Kindle Paperwhite.

### Send a batch or manage the Kindle library (Linux)

Use **Devices → Send books…** or **Ctrl K**. On narrow windows, open the
library filters first. Select rows with Enter or choose **Select shown**.
Searching by title or author keeps previous selections. **Clear selection**
also drops edited filenames. The details pane's current book is independent.

1. Choose **Convert … and review** or **Review … selected**. Hanni creates
   missing AZW3 assets locally. Completed conversions remain in the library
   even if you cancel the send. AZW3 is preferred when available.
2. Check the Kindle, free space and filenames. Edit stems without extensions.
   Repeated or invalid destinations block sending. The new-file total does
   not include thumbnails. The helper checks actual space before each write.
3. Choose **Send and verify**. Stop between items with Escape. After a
   disconnect, reconnect and choose **Review pending books**. Review again
   before sending. Hanni retains pending selections while the app stays open.
   A verified book with an unverified thumbnail stays pending for retry.
4. **On Kindle** or **Devices → Kindle library** lists top-level TXT and AZW3
   files in `documents`. Search by filename or sort by size. **Refresh** gets
   a new names-only snapshot. **Verify copies** reads nonempty supported
   files up to 64 MiB and compares SHA-256 against catalog records, including
   renamed copies. **Device only** means no matching catalog hash. Optional
   list indicators refer to the last snapshot, not a live USB connection.
5. To remove copies, first verify, select device rows and choose **Review
   removal**. Check every filename, including hidden selections. **Cancel**
   is focused first. **Delete from Kindle** permanently removes just those
   files, one at a time. Hanni rechecks connection, handle, exact name and
   digest before each removal. Local books, device sidecars and thumbnail
   caches are left alone. Refresh after an uncertain result.

### Send TXT or AZW3 to Kindle over USB (Linux)

1. Connect one unlocked Kindle with a USB data cable. Enable file transfer
   if prompted and close any file manager using the reader.
2. Choose **Send to Kindle…**. For an imported EPUB, first create the AZW3
   copy. Hanni prefers AZW3, then the original UTF-8 TXT.
3. Review free space and the filename under `documents/`. Choose **Send
   and verify** and keep USB connected until Hanni reports the result.
4. Disconnect after verification and check the Kindle library. A verified
   copy confirms file contents, not indexing by the reader.

This experimental route targets USB ID `1949:9981`, shared by multiple
models. It uses libmtp, not Amazon's online service. TXT transfer and readback were tested on a Paperwhite 12 with
firmware `5.18.5.0.1`. Review the filename within five minutes; if the
session expires, check the connection again.

The tested reader rejected renaming. Hanni creates the final file directly,
so interruption may leave an incomplete file. Reconnect, choose **Check
again** and retry the same name. Hanni verifies identical files without
uploading twice. For a retry within 24 hours on the same computer, Hanni
checks the reader, destination, object handle, source hash and every
byte of a nonempty partial against the source. If they match its pending
upload, it deletes that partial and sends the entire book again. Otherwise
it preserves the conflict; choose another name. A physical Paperwhite retry succeeded after a cable pull left no visible
partial. Replacement of retained partial files was tested in simulation. Cancel before sending; an active upload
cannot be canceled safely.

Keep `hanni-mtp` beside the packaged executable. Native Linux builds
compile this helper when a C compiler, pkg-config, libmtp and GLib
development files are installed. On Arch, install `base-devel libmtp glib2`
before building. Both shared libraries are required at runtime for Kindle
transfer only.


### Back up, restore and repair

1. Close Hanni. Copy the **entire library folder**, including `library.db`,
   `books/` and hidden files, to a separate location. Keep original files
   separately if you need their original paths or other unimported data.
2. To restore, copy the backup into an **empty directory**. Open that
   directory, not its `books/` subfolder. Do not merge two catalogs.
3. Run **Library check** in the footer. It retries pending imports and
   metadata writes and verifies each managed file against its stored size
   and SHA-256. Check a known title, edit and favorite before relying on
   the restored library. Keep the backup until verification succeeds.
4. For a missing or changed book, choose **Restore from file** and supply
   an unchanged original or backup. Hanni rejects different bytes and keeps
   a changed copy as `changed-<UUID>.bak` alongside the restored file.
   If the filesystem cannot preserve the old file with a hard link, move
   that file to a safe location yourself and retry.
5. For a pending conflict, back up the affected folder first. Move unrelated
   files out of the reported path or restore the expected bytes, then choose
   **Check again**. Other records remain available. If `library.db` itself
   is missing or corrupt, restore the complete backup. `metadata.json`
   alone is not a replacement database.

See the [Linux validation record](reports/library-validation.md) for fixture
generation, tested workflows and limits.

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
renaming or rewriting book files. On restart, Hanni verifies pending publications
and retries pending metadata writes. Conflicting files require review.

See [backup and recovery](#back-up-restore-and-repair) before moving a library.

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
