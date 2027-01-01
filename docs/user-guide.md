# Hanni user guide

[Overview and build instructions](../README.md) · [Windows setup](windows.md) · [macOS setup](macos.md) · [Conversion CLI](conversion-cli.md)

- [Add and find books](#add-find-and-open-books) · [Organize and search](#organize-your-library-ctrlo)
- [Read ebooks](#read-an-epub-inside-hanni) · [PDF](#read-a-pdf-inside-hanni) · [Comics](#read-comics-manga-and-webtoons) · [Documents](#read-local-documents)
- [Convert books](#conversion-center-ctrlg) · [Export](#export-to-a-folder) · [Kindle](#send-a-batch-or-manage-the-kindle-library-linux-and-windows)
- [Backup and recovery](#back-up-restore-and-repair)

![Hanni on Linux with a smart shelf, a book list and the selected edition's details](images/library.png)

## Run the desktop library

The library follows your system theme by default. Select the theme icon in the
toolbar to cycle through **Auto** (half-filled circle), **Light** (sun) and
**Dark** (moon). Hover over the icon to see the current and next modes. Hanni remembers
your choice across libraries on this device. Reader controls, menus and
progress bars use the same theme as the library.

![Theme button in Auto, Light and Dark modes, from top to bottom](images/theme-modes.png)

On Linux, use a desktop session with a working file chooser portal. Only
opening books from your file manager requires a separate reader.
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

### Add, find and open books

1. Choose **Add books** and select one or more EPUB, PDF, CBZ, CBR, MOBI, AZW3, FB2, FB2.ZIP, KEPUB, HTML, HTM, RTF, DOCX or TXT files. Review the title,
   source, proposed destination and copy size. Hanni checks path length and
   available space before staging, with a 1 MiB allowance for metadata.
   **Add to library** copies the file and verifies the bytes. **Skip** leaves
   a duplicate out. **Esc** cancels remaining reviews, keeping completed ones.
   For comics, Hanni checks the size and SHA-256 before opening the archive.
   An exact match skips page processing. For a new comic, the library reuses
   the cover decoded during review.
2. Search by title or author with **Ctrl+F**. Press **Enter** to focus the
   selection and **↑/↓** to move between rows. In **Covers**, use **←/→** to
   move one book at a time. Switch between **List** and
   **Covers**, use **Details** to hide or show the right pane, or select a
   book in a narrow window to open its details. **Esc** returns to the list.
   The button beside **List** sorts the books. Select a section name in the
   sidebar, such as **Authors**, to fold or unfold it. Hanni remembers these
   choices on this computer.
   Set `HANNI_REDUCE_MOTION=1` to force reduced motion.
3. Right-click a book in **List** or **Covers**, or open **More options (⋯)**
   beside **Read in Hanni** to convert, edit metadata, organize, export or
   locate files. **Edit metadata** opens the selected edition’s library record.
   Edit the title, primary author, series, volume, publisher, publication year,
   language, ISBN, tags, collections, reading status, rating, favorite and
   description. Choose **Save changes**. The book
   file and other author credits stay intact.

   Hover over the cover or focus it with Tab to reveal the pencil. Click
   the cover or press Enter to preview a JPEG, PNG or WebP (up to 16 MiB).
   **Cancel change** discards the preview. After saving, **Restore original**
   returns to the book’s own cover or placeholder. Hanni stores a resized copy
   in the catalog for List, Covers and Details. The source image can be moved
   or deleted. This does not replace artwork inside the book or exported files.

4. Double-click a row in **List** or a book in **Covers** to open it in the
   reader, or choose **Read in Hanni**. To use another application, choose
   **More options (⋯) → Show library copy** and open the file from your file
   manager. **Show original** locates the source when its recorded path and
   contents still match. Moving the source does not affect the managed copy.
5. **Continue reading**, above **All books**, opens the last books you read.
   **Reading** in the sidebar lists all of them. A book you open counts as
   being read until you give it a status. To take it off the list,
   right-click it and choose **Reading status → Finished**, or another status.

### Organize your library (Ctrl+O)

Right-click a book in **List** or **Covers** and choose **Add to collection**.
Pick a collection, or choose **Create collection…**, enter a name and select
**Create and add**. A check mark identifies collections that already contain
the book.

Select a collection in the sidebar to browse its books in **List** or
**Covers**. Search within the collection and clear the search to show all
its members. Use the back arrow beside the collection title or select
**All books** to return to the full library. Right-click a book in a collection
and choose **Remove from collection** to keep it in the library and any other
collections. Removing the last member returns you to **All books**.

Right-click a collection in the sidebar and choose **Edit collection…**
to change its name or appearance. When creating or editing a collection,
select the icon beside its name to choose a symbol and color. Choose
**Restore default** for the neutral folder. The icon appears in the sidebar,
collection header and **Add to collection** menu.

Focus a book and press **Ctrl+I** (**⌘I** on macOS) to edit its metadata.
If several books are marked, the shortcut edits the marked books together.
You can also choose **Edit metadata** from the context menu. Open it with a
right-click or **Shift+F10**. Some Mac keyboards require **Fn+Shift+F10**.

Press **Ctrl+S** (**⌘S** on macOS) to save from any field. Press **Esc** once
in the editor to discard the draft and return to the previous screen.
When editing several books, the first press opens **Review changes**. Check
the proposed edits, then press the shortcut again to save or **Esc** to go back.

Use comma-separated names for tags and collections. A book can belong to
several collections. Reading status is your own label, independent of the
position stored by the reader. Without one, a book you have opened shows as
**Reading**. Choose one to five stars or clear the rating.
Use the heart next to the stars to add or remove a favorite before saving.
ISBN-10 is checked and stored as ISBN-13. A volume needs a series.

To change several books at once, focus a book and press **Space** to mark it.
Move with the arrow keys and press **Space** to add or remove individual books.
**Shift+Space** selects the range from the last book you toggled to the focused book.

With the mouse, hold **Ctrl** and
click each book, or right-click one and choose **Select**. **Shift** and a click selects every book up to
that one, and **Ctrl+A** all the ones shown. From then on a click adds a book or
takes it out. A bar above the books says how many are selected and has
**Edit…**, **Convert…** and **Remove…**; its **⋯** button and the right-click menu
also set the reading status, favorites and collections. Searching or choosing
another view keeps the selection, and **Esc** clears it.

When editing several books, add, take out or replace tags and collections.
Blank fields are ignored; **Clear** removes a value. Review what changes in
each book before saving. When removing several, Hanni names the books whose
original file it cannot find and lets you keep those.

Right-click a series, a tag or a collection in the sidebar to rename it,
combine it with an existing name or remove it from every book. Removing a
series clears its volume numbers. Book files stay in place.

To take a book out of the library, right-click it and choose **Remove from
library…**. Hanni deletes its own copy, the converted copies, your notes and
your reading position. The file you added the book from stays where it is, and
so do copies on a Kindle or in another folder. If Hanni cannot find that file,
it warns you before you confirm, because its copy may be the only one left.
Removing a book cannot be undone.

To keep a search, type it in the search bar and choose **Save search…**. It
becomes a smart shelf in the sidebar, which updates when books are added or
edited. Right-click a smart shelf to change or remove it.
Renaming or combining collections, tags or series in the sidebar updates
matching `collection:`, `tag:` and `series:` filters in saved searches.
Undo restores the previous queries. Free text and title filters stay as typed.
For a shelf that still uses a name changed in an earlier version, edit its
search once to use the current name.

After you save a change to your books or collections, the message that
confirms it has an **Undo** button. It goes away with the message; later on,
edit the book again.

**Library tools** (**Ctrl+O**) has the rest:

- **Find duplicates** compares recorded file hashes and sizes, checked
  ISBNs and normalized titles with the same primary author. Review a group,
  organize its members together, mark related editions or keep them
  distinct. Change an answer under **Reviewed**. A match never merges
  or deletes files. Use **Library check** to verify current file bytes.
- **Missing details** lists the books without an author, year, publisher,
  language, ISBN or description. **Look in … books** reads the details that
  EPUB, KEPUB, FB2, FB2.ZIP, DOCX and CBZ files up to 64 MiB carry inside, and
  shows what it finds before saving. Nothing is fetched online. For the rest,
  choose a detail to see which books lack it, and a book to fill it in.
- **Smart shelves** builds a search from your tags, reading status, rating and
  more, and shows the books it finds before you save it.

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
See [organization validation](../reports/organization-validation.md).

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

Opening a comic verifies the library copy once. Pages and thumbnails share
that copy for the reading session. CBZ pages load on demand, so returning
to a bookmark skips decoding earlier images. In some CBR files each page needs
the ones before it, so the first jump to a late page can take a second.

- **View** (Ctrl+J) sets left-to-right or right-to-left reading. Manga mode
  reverses the page order within spreads, clicks and left/right page turns.
  Page Down always goes forward.
- **Ctrl+D** switches between single and double pages. The cover stands
  alone. **Continuous** under the page, or **Ctrl+P**, joins the pages in a strip
  with no gaps.
- **Ctrl++ / Ctrl+−** zoom relative to width. Pan with the arrow keys when
  zoomed in. **Ctrl+0** returns to fitted pages.
- **Pages** (Ctrl+T) offers thumbnails and page numbers. **Ctrl+B** saves
  a bookmark and **Ctrl+N** attaches a note. **Ctrl+L** opens the notebook.
  The reader remembers direction, layout, zoom and position per edition.
- **Recognize text** (Ctrl+R while reading) reads the pages in view with the
  [optional OCR add-on](#optional-ocr-add-on) and briefly outlines what it
  found, with a hint on how to select it. Click a bubble to take all its text, or drag over some of the words, to
  highlight, annotate, copy (Ctrl+C) or look them up. Clicks elsewhere still turn the page.
  Choose the language of the comic in **Tools → OCR languages**; the default is
  used for every comic.
  Recognizing text is not available on macOS yet.
- Select misread words or a whole bubble and choose **Fix text** to correct them.
  Leave the field empty to remove text that is not on the page. For a bubble that
  recognition missed, hold **Ctrl**, drag over it and choose **Add text**. Search
  finds the corrected text and highlights over it are updated. Reading the page
  again keeps what you wrote, but text you removed may return.
- **Tools → Recognize whole book** reads every page in the background, starting
  at the current one, while you keep reading. Stop it or close the book at any
  time: finished pages are kept, and pressing the button again continues with the
  rest. After changing the OCR language, it reads the pages again in that one.
- **Find** (Ctrl+F) searches the pages already read and says how many are not.
  Open a result to go to its bubble, or highlight and annotate it from the list.
  Case, accents, hyphens and punctuation are ignored.
- Hold **Ctrl** and drag to mark an area of the page with a color and a note.
  This works without OCR, for art, sound effects and missed text.

Recognized text is stored in the `text` folder of the library, never in the
archive. Highlights are tied to their place on the page, so reading a page again
does not move them. Expect mistakes in stylized or hand-drawn lettering.
Vertical Japanese is not supported yet.

CBZ archives can be up to 1 GiB. CBR archives can be up
to 256 MiB (512 MiB unpacked). Both formats support up to 10,000 image pages.
Each image may use up to 64 MiB, 40 megapixels and 32,000 pixels per side.
Supported images: JPEG, PNG, WebP and GIF (first frame). A picture with the
wrong extension opens too. CBR archives with a password or in several parts do not.

Keep the matching `hanni-comic` executable next to `hanni-desktop`. Cargo builds
both, and reading comics needs no other library or archive application.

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

- **Contents** (Ctrl+T) lists the chapters of a PDF that has them and marks
  the one you are reading. Select one to go there; Backspace returns.
- Press a link to go to another part of the PDF; Backspace returns. A link to
  the web shows where it goes and asks before opening your browser. Shift+Tab
  from the page reaches its links.
- **Pages**, in the same panel, shows six thumbnails at a time and a page number field.
  Use Page Up / Down to move between pages, or enter full screen with
  ⌃⌘F on macOS (F11 elsewhere).
- **View** (Ctrl+J) offers Fit page (Ctrl+0) and Fit width with continuous
  scrolling. Ctrl+P switches modes. Zoom with Ctrl++ / Ctrl+− or the toolbar.
  100% means page width. Use the wheel or Up / Down to scroll and Left /
  Right to pan when zoomed past the viewport width.
- Ctrl+F searches extracted words. Drag to select text within one page, or
  right-click a word to select it. Pick a color, attach a note, copy it with
  Ctrl+C or open the dictionary. Ctrl+B bookmarks a page. Search, selection
  and spoken text depend on a usable text layer.
  Image-only scans can be viewed and bookmarked; use the conversion center for offline OCR.
- Positions and annotations live in the local database. Folder export
  copies the original PDF, without flattening notes into it.

Keep the matching `hanni-pdf` executable next to `hanni-desktop`. Cargo builds
both, and reading PDFs needs no other library.

### Read an EPUB inside Hanni

Select **Read in Hanni** or press **Ctrl+R**. TXT editions use their
generated EPUB when available and otherwise open directly. The reader displays the book in
the library window. Switch between **Publisher** and **Personal** under
**Aa Style** or with **Ctrl+D**. Both designs share the same text position.
The original EPUB is never rewritten.

New reflowable books start in **Personal** with **Page theme → Auto**.
Auto follows Hanni's appearance, using Paper in light mode and Night in
dark mode. Choose **Paper**, **Sepia** or **Night** under **Aa Style** to keep
that page color for this file. Choosing a page theme switches to Personal.
**Publisher** uses the book's own styling, which may include a white page.
Saved choices are preserved. PDF and comic pages keep their original colors.

When an edition has multiple files, the reader toolbar shows the active
format. Open that list to choose another file without returning to the library.
The menu identifies the original and numbered copies by size. Each distinct
file keeps its own reading position and notes.

- The toolbar has **Find**, **Contents**, **Bookmark**, **Tools**, **Aa Style** and
  **Full screen**. Rest the pointer on a button to see what it does and its
  shortcut. An open panel stays marked; press its button again, the ×
  or Escape to close it. Narrow windows show only the icons.
- In windows at least 900 pixels wide, panels slide in beside the book and
  the page moves over to make room. Set `HANNI_REDUCE_MOTION=1` to change it at once. Style
  changes show at once, and you can keep turning pages, selecting and copying.
  While you write a note, the page does not respond to clicks. Narrower windows
  show the panel in place of the book.
- **Aa Style** (Ctrl+J) opens reading settings. Pick pages or continuous scrolling,
  margins, size, typeface, page theme, line height and letter spacing.
  Text adjustments switch to Personal. Ctrl++ and Ctrl+- change text size.
- **Pages** and **Continuous** under the page, or **Ctrl+P**, switch between pages and
  scrolling. New books open the way you last chose; books already opened keep
  their own. Narrow windows leave the buttons out. Use Left/Right or Page
  Up/Down to turn pages, or scroll with the wheel or Up/Down. In a paged
  view click the left or right side to turn. In pages, each chapter
  file starts on a new page. In Continuous, chapters follow each other on the same
  screen; a selection stays in the chapter where it starts. Chapter page counts depend on
  layout, and the book percentage is an estimate based on sections.
- Move the pointer near the left or right edge of a paged view to show an arrow
  that turns the page. In right-to-left comics the left one goes forward.
- Click or drag the **progress bar** under the page to go to another part of the
  book. The label shows where it leads; **Back** or Backspace returns.
- **Contents** (Ctrl+T) jumps to a section. Ctrl+[ and Ctrl+] step through
  the contents, Home and End reach the book boundaries.
- From the page, use Shift+Tab to reach EPUB links and Return to follow one.
  On macOS, enable Keyboard Navigation before starting Hanni. Back or Backspace
  returns from an internal link. Hanni asks before opening a web or email link.
- Choose **Page text** or press F7 to read and copy the current text in a
  read-only field. Use the arrows to move, Shift with arrows to select, and
  Ctrl+C (⌘C on macOS) to copy. Screen readers can request text ranges here.
  Use **Next** (F8) or **Previous** (Shift+F8) to change pages. Escape or F7
  returns to the illustrated page at the current location. Some keyboards
  require Fn with function keys.
  For EPUB and TXT the field follows the current view, which can overlap
  the previous one in continuous mode. For PDF it uses the current page's
  text layer even when zoomed. Scans without text need OCR. Comics and the
  simplified fallback reader do not have this view.
- Press **⌃⌘F** on macOS or **F11** elsewhere to hide the controls and enter
  full screen. Escape or a center tap exits full screen. Escape closes a panel, then returns to the library.
  `HANNI_REDUCE_MOTION=1` suppresses page transitions.
- Progress is saved locally per edition and file hash. On first opening a
  book read in earlier previews, Hanni tries the former publisher position
  first, otherwise the adjustable reader's passage. An old pixel offset
  can be approximate after reflow. Both legacy records remain intact.

Cargo builds the `hanni-layout` helper, which shows books with Minji. Keep it
beside `hanni-desktop` for distribution. Without it Hanni falls back to the
basic passage reader.

A page with a fixed design shows whole, fitted and centered, but not in
spreads. A chapter that cannot be opened is blank, with a notice, and the rest
of the book can still be read. Continuous reading goes on to the next chapter.
Unsupported fonts and proprietary styles can differ. Scripts, frames and
anything outside of the book are ignored. The input limits are 64 MiB, 256 MiB
unpacked and 10,000 ZIP entries. To test the layout engine run
`python3 apps/desktop/tests/publisher.py target/debug/hanni-layout`.

#### Reading tools (unified layout)

Open **Tools** (Ctrl+L) for the notebook, dictionary, search and reading
estimates. All are local to this edition and available offline.

- Ctrl+B toggles a bookmark. Ctrl+N adds a note at the current position.
  Select a notebook entry to return to it, or use Edit, Remove and Undo
  removal. Undo is available for the last removal until the book closes.
- Drag across text to select up to 4,096 UTF-16 units. The blue preview
  follows the selected words. Release or right-click a word to open the
  floating toolbar. Choose a color to save immediately, Note to review
  the excerpt and annotate it, or Look up for a short selection.
- **Ctrl+C** or **Copy** in that toolbar copies the selected text, or the
  highlight you clicked, to paste it in any other application.
- Hover over a highlight to see its underline. Click it to change color,
  edit its note or delete it. Shift+F10 cycles through visible highlights.
  Delete removes the active highlight, Ctrl+Z restores the last removal,
  and Escape or a click elsewhere on the page dismisses the toolbar.
- Ctrl+F searches the book. Enter a word or phrase, press Enter and Tab
  through results. Activate a result to jump to it or choose Highlight
  or annotate. Backspace returns to the previous location. Search ignores
  case and accents, shows up to 200 matches and reports skipped documents.
  It targets UTF-8 XHTML and PDF text layers, not text inside illustrations.
  On macOS with VoiceOver, focus moves to the match count after a search.
  Activate a result to focus its page. Press ⌘F to return to the search
  field or Escape to close the panel.
- Ctrl+K opens the offline English dictionary. You can also look up a
  selection directly. Install WordNet 3.0 separately. Put the unmodified
  [WordNet archive](https://raw.githubusercontent.com/nltk/nltk_data/gh-pages/packages/corpora/wordnet.zip)
  beside the executable as `wordnet.zip`. SHA-256:
  `cbda5ea6eef7f36a97a43d4a75f85e07fccbb4f23657d27b4ccbc93e2646ab59`.
  The app never downloads it.
- Remaining time estimates use 220 words per minute to the end of the
  current spine document. Reading time counts intervals between reader
  actions up to two minutes each, excluding tool panels. Page turns are
  navigation actions, not a count of distinct printed pages.

### Conversion center (Ctrl+G)

Select a book and choose **Convert → Convert books** in the toolbar or press
**Ctrl+G**. The queue icon next to **Add books** opens the queue even when
no book is selected. Its ring advances as jobs finish, and a pause symbol
appears when all remaining jobs are paused.

![Convert menu and queue button beside Add books](../apps/desktop/assets/conversion-toolbar.webp)

Choose **Formats** to read, export or
reconvert a specific copy, review its history, send an AZW3 to Kindle on
Linux or Windows, or remove a derivative. New conversions add copies to the edition.

![Conversion settings alongside a PDF preview](../apps/desktop/assets/conversion-workspace.webp)

1. Choose **One book** or **Multiple books**, then select an **Output format**
   or a **Device profile**. Profiles suggest dimensions,
   color and a destination. Adjust the settings and save a named preset.
2. Select a section below the format to expand it. Each row summarizes
   its current settings. Select it again or press **Esc** to collapse it.
   **Reset** restores just that section. In a wide batch window, open
   **Customize conversion** to adjust settings alongside the book list.
   Sections follow the input, output and PDF mode. Changing formats keeps
   your edits, but only applicable settings are checked and sent to each book.
   - For reflowable EPUB or AZW3, choose **Appearance → Custom** for fonts,
     spacing and colors. **Page layout** sets paper size, font size and
     margins for printed PDF, DOCX and RTF.
   - **Text cleanup** includes find and replace. Encoding is for TXT input.
     For reflowable EPUB or AZW3, use **Contents → Edit chapter entries**
     to rename headings.
   - **Images** controls covers, dimensions and compression where supported.
     Use **Page processing** for cropping or splitting fixed pages, and
     **Volumes** to divide a CBZ into smaller archives.
   - **Use library details** copies supported fields from each library record
     to its output. Edit metadata in the library before converting. In a mixed batch,
     counts indicate which settings apply to only some books. Before you
     select any books, counts refer to all compatible titles.
3. For one book, wide windows show a preview that updates after you stop
   editing. The first page can appear while Hanni counts the remaining pages.
   Once the count is ready, use **Previous** and **Next**. For faster page
   turns, Hanni can keep the layout engine open for up to 12 seconds after
   rendering a page. Closing the preview releases it. If rendering is
   unavailable, Hanni shows a text sample when possible. **Compare**
   (**Preview** in narrow windows) opens the full comparison. Switch between
   **Text** and **Rendered pages**; device pagination may differ. Review
   warnings and expand **Conversion details** for change counts when available.
   Save the reviewed copy or press **Esc** to discard it. **Convert to…**
   sends the job straight to the queue instead.
4. In **Multiple books**, choose compatible titles from the current library
   view and queue them together. Each uses its original file. Changing the
   output keeps compatible selections. Existing outputs are skipped by default.
   Pausing stops the current attempt; resuming starts it again.

For future imports of a given type, open **One book → Automatic conversions** and enable a rule.

Prose outputs: EPUB, AZW3, TXT, HTML, KEPUB, DOCX, FB2, RTF, MOBI and PDF.
EPUB is the working format. Export to a different format can simplify
tables, fonts, links and CSS. Use **Convert → Images to CBZ** to assemble a comic
from a folder. CBZ/CBR can produce CBZ volumes, PDF, fixed EPUB and
illustrated AZW3. PDF can become images (CBZ, fixed EPUB, PDF) or reflowable
text. Rasterizing a PDF removes the selectable text layer.

For scans choose a reflowable target and turn on OCR under **Text extraction**.
OCR runs on pages with fewer than 30 digital text characters. Check names,
columns and line breaks before saving.

### Optional OCR add-on

Not available on macOS, where Hanni cannot install it yet.

1. Open **Convert → Add-ons** in the library, or **Manage OCR and languages**
   under **Text extraction** while converting a PDF.
2. If Tesseract is missing, choose **Install Tesseract**. This starts a system
   installation using WinGet on Windows or `pkexec` with APT, DNF, Pacman or
   Zypper on Linux. You may need administrator approval. With APT, Hanni first
   refreshes the package lists and waits up to 10 minutes for other updates to
   finish. On Arch, update the system first if its package lists are old. WinGet
   comes with App Installer, which some Windows editions lack; get it from the
   Microsoft Store. Alternatively install Tesseract yourself and choose
   **Refresh**. Set `TESSDATA_PREFIX` before starting Hanni for a custom system
   model directory.
3. Select up to four languages, primary language first. **Download** fetches
   only missing [tessdata_fast](https://github.com/tesseract-ocr/tessdata_fast)
   models (Apache-2.0) using curl. Hanni checks the size and SHA-256 of each
   file before installing it. After a failed download, retry to resume with
   the remaining languages.
4. Choose **Use for OCR** to enable OCR for the current conversion, or
   **Set as default** from the library to remember languages for new
   conversions. OCR stays off by default. Recognition works offline.

Downloaded models live in `$XDG_DATA_HOME/hanni/ocr/tessdata` (normally
`~/.local/share/hanni/ocr/tessdata`) or `%LOCALAPPDATA%\hanni\ocr\tessdata`.
**Remove** deletes only a downloaded model. Use your system package manager
to update or uninstall the engine and system languages.

Keep the matching helpers beside Hanni, including `hanni-print`, which creates PDFs with the fonts of your system.
See the [CLI guide](conversion-cli.md) and [validation report](../reports/conversion-validation.md).

### Convert a text book to EPUB 3

1. Add a non-empty UTF-8 `.txt` file up to 8 MiB. Hanni uses its filename
   without the extension as the title. Use **Edit metadata** before converting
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
   to discard the conversion. Switch between TXT and EPUB in the reader
   toolbar. Both files belong to one library entry.

This shortcut creates one EPUB per TXT edition. It never overwrites a
destination. Catalog edits after conversion do not rewrite the EPUB.
Back up both files: restoring a generated EPUB requires its exact bytes.
See [conversion validation](../reports/conversion-validation.md).

### Convert EPUB to Kindle AZW3

1. Select an imported, unprotected EPUB. Choose **Convert to AZW3…**.
   Review the number of contents entries and the first few labels.
2. Choose **Create AZW3**. Hanni uses [Boko 0.6.0](https://github.com/zacharydenton/boko)
   locally to write KF8. Cancel before publication to discard the result.
   The EPUB and AZW3 share one library entry. The original stays intact.
3. Select **AZW3** in the reader toolbar, choose **Export to
   folder…** → **Use AZW3 instead**, or **Send to Kindle…** on Linux or Windows.

Hanni reads the embedded EPUB metadata. Styling, fonts and page layout can
change. An EPUB without navigation may not have chapter links on Kindle.
The converter accepts up to 64 MiB per EPUB, entry and output, 256 MiB
total declared unpacked size and 10,000 entries. The shortcut creates one derivative;
Ctrl+G supports multiple copies. Back up both files. See [conversion checks](../reports/conversion-validation.md).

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

On macOS, some volumes such as exFAT require space for both the temporary
and final copies. The final name can appear before verification finishes.
Wait for **Folder copy verified** before using the file. An interruption
can leave an incomplete copy under the final name. If in doubt, retry
with a different name.

Export copies the selected file as-is. Catalog edits do not change the
embedded metadata. Protected or unsupported inputs cannot be exported.
See the [folder export checks](../reports/export-validation.md).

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
A [separate USB MTP test](../reports/export-validation.md#kindle-paperwhite-usb-probe--2026-12-15)
confirmed offline TXT reading on a 12th-generation Kindle Paperwhite.

### Send a batch or manage the Kindle library (Linux and Windows)

Hanni checks for a Kindle at startup and when USB devices change. The
**Devices** section and Kindle send actions appear for USB ID `1949:9981`,
tested with a 12th-generation Paperwhite. **Kindle · USB** means detected,
not necessarily unlocked or ready to transfer. Connect only one at a time.

Use **Ctrl+K** even without a connected Kindle to select books, or choose
**On Kindle** there to check manually if detection is unavailable.
With a Kindle connected, use **Devices → Send books…**. On narrow windows, open the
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
4. **On Kindle** or **Devices → Device library** lists top-level TXT and AZW3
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

### Send TXT or AZW3 to Kindle over USB (Linux and Windows)

1. Connect one unlocked Kindle with a USB data cable. Enable file transfer
   if prompted and close any file manager using the reader.
2. Choose **Send to Kindle…**. For an imported EPUB, first create the AZW3
   copy. Hanni prefers AZW3, then the original UTF-8 TXT.
3. Review free space and the filename under `documents/`. Choose **Send
   and verify** and keep USB connected until Hanni reports the result.
4. Disconnect after verification and check the Kindle library. A verified
   copy confirms file contents, not indexing by the reader.

This experimental route targets USB ID `1949:9981`, shared by multiple
models. Transfers use Windows Portable Devices (WPD) on Windows and libmtp
on Linux. No Amazon service is involved. TXT transfer and readback were tested on a Paperwhite 12 with
firmware `5.18.5.0.1`. Review the filename within five minutes; if the
session expires, check the connection again.

If GNOME Files has mounted the Kindle, finish any transfers and choose
**Connect to Kindle**. Hanni unmounts only that reader. **Cancel** leaves
the mount in place. If KDE's MTP service already has the reader open,
Hanni uses that connection automatically. Wait for Dolphin to finish copying
files before sending or removing books in Hanni.

The tested reader rejected renaming. Hanni creates the final file directly,
so interruption may leave an incomplete file. Reconnect, choose **Check
again** and retry the same name. Hanni verifies identical files without
uploading twice. Windows and KDE’s MTP service keep incomplete copies as conflicts. Verify them before removing
them or choose a different filename. With direct libmtp access on Linux, for a retry within 24 hours on the same computer, Hanni
checks the reader, destination, object handle, source hash and every
byte of a nonempty partial against the source. If they match its pending
upload, it deletes that partial and sends the entire book again. Otherwise
it preserves the conflict; choose another name. A physical Paperwhite retry succeeded after a cable pull left no visible
partial. Replacement of retained partial files was tested in simulation. Cancel before sending; an active upload
cannot be canceled safely.

On Windows, keep `hanni-mtp.exe` beside Hanni (see [Windows setup](windows.md)).
On Linux, keep `hanni-mtp` and `hanni-gvfs` beside the packaged executable.
Native Linux builds compile the helpers when a C compiler, pkg-config, libmtp and GLib/GIO
development files are installed. On Arch, install `base-devel libmtp glib2`
before building. Both shared libraries are required at runtime for Kindle
transfer only.


### Back up, restore and repair

1. Close Hanni. Copy the **entire library folder**, including `library.db`,
   `books/` and hidden files, to a separate location. Keep original files
   separately if you need their original paths or other unimported data.
2. To restore, copy the backup into an **empty directory**. Open that
   directory, not its `books/` subfolder. Do not merge two catalogs.
3. Choose **Library check** at the bottom right of the library. It retries pending imports and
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

See the [Linux validation record](../reports/library-validation.md) for fixture
generation, tested workflows and limits.

### Evaluating usability

Ask a newcomer to add a sample book, restart Hanni, and find and open
the book without button hints. Check whether they can identify the original
and the library copy. Repeat with a keyboard alone and a screen reader.
