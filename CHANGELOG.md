# Changelog

Notable changes to Hanni are recorded here. This file follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project's
[Semantic Versioning policy](CONTRIBUTING.md#versioning-and-releases).

## [Unreleased]

### Added

- Open the metadata editor with Ctrl+I and save with Ctrl+S (⌘I and ⌘S on macOS). For multiple books, review the changes before pressing the save shortcut again.
- Select individual library books with Space or a range with Shift+Space. Screen readers can identify each book’s position and selection state in List and Covers.
- Open **Page text** with F7 to read, select and copy text from the reader with the keyboard.

### Fixed

- Reading time pauses while tools are open, including in a side panel. Returning to the page or switching formats no longer adds the time spent in those panels.
- DOCX and MOBI conversions keep a single opening title when the source already supplies it. MOBI opens with the first chapter on the same page as the title.

- Smart shelves follow collections, tags and series when you rename or combine them in the sidebar. Undo restores the original searches.
- Export books to exFAT drives on macOS without a false file conflict. Retrying leaves unrecognized temporary files untouched.

- PDF text extraction keeps numbered prose near page edges. Printed books that already start with the title skip a redundant title-only page.
- Plain text without chapter headings uses the library title in the reader. AZW3 chapter links now follow the same destinations as the table of contents when a generated anchor is missing.
- Reader search focuses the match count for VoiceOver on macOS. Screen readers receive the new page position after a jump with the search or contents panel open.
- Escape cancels metadata edits directly from a field. Screen readers receive save results after focus moves and the save button includes its shortcut in its accessible name.
- Reach EPUB links with the keyboard. Hanni asks before opening web and email links.
- The reader draws the keyboard focus outline over the page.
- On macOS, select .fb2.zip books in Add books and use ⌃⌘F for full screen.
- The library search field and its hint stay readable in narrow windows.
- Empty EPUB anchors at the end of a chapter now open at its last line.
- PDF exports keep internal text links and place bookmarks at the correct headings after self-closing XHTML elements.

## [0.13.0-alpha.9] - 2026-12-28

### Added

- Creating PDFs on macOS.
- The PDFs that Hanni creates have the table of contents of the book.

### Changed

- Hanni creates PDFs by itself instead of with Qt, about twice as fast. Qt is no longer part of
  Hanni, so the downloads for Linux and Windows are smaller.
- Headings in a new PDF stay with the text that follows them, and long books use fewer pages.

### Fixed

- New PDFs added 2 cm to the margins that you chose, and cut wide pictures and long lines of code.
- Arabic and Hebrew were aligned to the left in new PDFs, and Hindi and emojis could not be copied.

## [0.13.0-alpha.8] - 2026-12-28

### Added

- CBZ and CBR comics on macOS. Recognizing their text is not available there yet.

### Changed

- Comics open with [Minji](https://github.com/Suprimir/minji) instead of Qt and libarchive.
  Turning pages is faster, and the dots of a manga no longer draw squares when a page is made
  smaller.
- Adding a CBR that is already in the library does not read its pages again, as with CBZ.

### Fixed

- Many CBR files that did not open, and pictures with the wrong extension.

## [0.13.0-alpha.7] - 2026-12-28

### Added

- Books on macOS show with their own design, in pages or continuous, with highlights,
  search and links. Before, only a basic view was available.

### Changed

- Books open with [Minji](https://github.com/Suprimir/minji) instead of Qt WebEngine. Pages can
  end in other places than before; your position, highlights and notes stay.
- Downloads for Linux and Windows are smaller and no longer include Qt WebEngine. Updating on
  Windows removes its files.
- Pages with a fixed design show whole, fitted to the window and centered.
- Copying Japanese text leaves out the small readings over the characters.

### Fixed

- A chapter that cannot be opened is blank, with a notice, and the rest of the book keeps its
  design.

## [0.13.0-alpha.6] - 2026-12-27

### Added

- Install Hanni on macOS 13 or later from a disk image, for Apple silicon and Intel. It is experimental
  and not registered with Apple, so macOS asks you to allow it in System Settings the first time.
- Read, search and highlight PDFs on macOS, and convert them to other formats.
- PDFs with a table of contents show it in the reading panel, beside the pages. It marks the
  chapter you are reading.
- Links in PDFs work. Those to another page go there, and Back returns. Those to the web show
  their address and ask before opening the browser.

### Changed

- Selecting text in a PDF starts and ends at any letter instead of taking whole words. Right-click
  selects a word. Search results mark only what you searched for.
- PDFs open with [Minji](https://github.com/Suprimir/minji) instead of Poppler. Pages usually
  appear sooner, and highlights no longer leave gaps between the words of some scans.
- Highlights in a PDF that you did not open with 0.13.0-alpha.5 are found by their text the next
  time you open it. If the text is not found, the note stays in the notebook with its page.
- Building Hanni no longer needs Poppler.

### Removed

- The Linux tarball. Use the AppImage, which already includes the libraries that Hanni needs.

### Fixed

- Updating on Windows removes the libraries that Hanni no longer uses, about 14 MB with this version.
- A PDF page that cannot be drawn is now blank, with a notice, and the book stays open.

## [0.13.0-alpha.5] - 2026-12-27

### Changed

- PDF highlights also keep their place on the page, so they stay on the same words if a later
  version reads the text of the PDF differently. Highlights made before get it the next time you
  open the book; none is removed.

### Fixed

- On macOS, keep the window buttons clear of the wordmark and the back buttons, and move the
  window by dragging the header.
- Show shortcuts with **⌘** on macOS, where they already worked with that key.
- Give the local macOS app Hanni's icon in Finder and the Dock.
- Hide **Add-ons** on macOS. It offered to install Tesseract, which could not be installed from
  there and only reads PDFs and comics, not supported on macOS yet.
- On macOS, stop offering PDFs and comics in **Add books**, and PDF as an output format, until Hanni
  supports them there. Opening one another way now says so plainly.

## [0.13.0-alpha.4] - 2026-12-26

### Added

- Pick up a book from **Continue reading** at the top of the library, or list every book in
  progress under **Reading**. A book you open counts as being read until you give it another
  status, now also in its right-click menu. Books opened in earlier versions appear once you
  open them again.
- Sort from a button beside **List** and **Covers**, also by when you last read each book.
- Browse series and tags from the sidebar, and fold the sections you do not use.
- Rename, combine or remove a series, tag or collection by right-clicking it in the sidebar,
  and save the current search as a smart shelf with **Save search…**.
- Select several books in the library with **Ctrl** or **Shift** and a click, **Ctrl+A** or
  **Select** in their right-click menu, and edit, convert or remove them together, or set their reading
  status, favorites and collections. This replaces the separate page to edit several books.
- Undo a change of reading status.
- Remove a book from the library from its menu. Hanni deletes its copies, notes and reading
  position, never the file you added, and warns you when its copy may be the only one.

### Changed

- Replace **Organize library** with **Library tools**, a page that says what each tool is for.
- Turn **Library check** at the bottom right into **Review issues** when a file needs attention.
- Show covers in every library tool: compare possible duplicates side by side, see what each change does before saving it, and build a smart shelf by choosing
  tags, status or rating instead of writing a search. In a wide window, the shelf appears
  beside your choices as you make them.
- Say in **Missing details** which files Hanni can read details from, and list the books that
  lack each one to fill them in by hand.
- Undo an edit from the message that confirms it, instead of from a separate page.
- Start the library in **Covers**, and remember the view, the order, the details pane and
  the folded sections.
- Line up covers of any shape with their titles in **Covers**, fit more of them in a row and
  mark favorites with a heart.
- Show the series and reading status under each title in **List**, sort by **Year** from its
  column name and place the column names over their columns.
- Outline the focused book, button or text field in green instead of orange or blue.
- Scroll a whole book in **Continuous** without a jump between chapters: the end of one
  and the start of the next share the screen.

### Fixed

- Center the last page of each chapter like the others in **Pages**. It was shifted to the
  right, and going back from it skipped a page.
- Use a serif typeface for **Serif** on Windows. It showed Arial.

## [0.13.0-alpha.3] - 2026-12-24

### Added

- Copy selected text or an open highlight with **Ctrl+C** or **Copy**, in books,
  PDFs and recognized comics, and paste it in any other application.
- Turn pages with arrows that appear when the pointer nears the left or right edge,
  also in full screen.
- Click or drag the progress bar to go to another part of the book. A label shows
  where it leads and **Back** returns.
- Show how to select text over the comic page right after recognizing it.
- Switch a book between **Pages** and **Continuous** with two buttons under the page. New
  books open the way you last chose.

### Changed

- Find your way in the reader with icons, tooltips with shortcuts and a visible
  **Find** button. The toolbar stays in place while a panel is open and marks it.
- Slide Find, Contents, Tools, notes and Style in beside the book instead of over it,
  with the page still usable. Narrow windows keep using the whole space.
- Carry the page to its new place when a panel opens or closes or a reading setting
  changes: text travels line by line, and comic and PDF pages scale smoothly.
- Show book pages sooner after a resize, a page turn or a style change, by checking
  that the page is drawn instead of waiting a fixed time.
- See both page modes of a PDF or comic, with the current one marked, instead of
  a button that only named the other one.
- Call scrolling **Continuous** in comics too, as in books, instead of **Vertical**.
  **Next** and **Previous** point down and up in both.
- Remove **Find** and **Bookmark** from **Tools**; both are always in the toolbar.
- Choose **Personal** or **Publisher** under **Aa Style** or with **Ctrl+D**; the
  separate toolbar button is gone.

### Fixed

- Return to the exact place in a book. Closing it on an illustration opened it at the
  start of the chapter, or past the picture when scrolling. Bookmarks on illustrations
  also return to them.
- Name the book design correctly in reading settings. **Personal** and
  **Publisher** were swapped.
- Lay out the page for its new size right after the window is resized. The text
  could keep the margins of the old one.
- Leave Find, Dictionary and Pages with a single **Escape** from a text field.

## [0.13.0-alpha.2] - 2026-12-22

### Added

- Install OCR only when you want it from **Convert → Add-ons**. Hanni detects
  Tesseract, can start its installation through the system package manager,
  and downloads or removes verified models for 20 languages.
- Recognize the text on comic pages with local OCR, then select, highlight,
  annotate and look it up as in other books. The CBZ or CBR is never modified.
- Mark any area of a comic page with **Ctrl** and a drag to add a color or a
  note, with or without OCR.
- Recognize a whole comic in the background while reading, stop and continue
  later, and search its text with **Ctrl+F** to jump to the bubble.
- Correct misread text in a comic with **Fix text**, or write the text of a
  missed bubble with **Add text**. Changes survive a new recognition and
  update the quotes of your highlights.
- Open the OCR manager from the conversion settings without losing changes,
  and remember default OCR languages for new conversions.

## [0.13.0-alpha.1] - 2026-12-20

### Added

- Personalize collections with 16 offline icons and eight theme-aware colors.
- Remove a book from the current collection using its context menu.
- Browse and search within a collection without changing the search text
  to a collection query. Clear the search to see the whole collection.
- Add books to existing or new collections from the book context menu,
  and rename collections from the sidebar.
- Preview, replace, restore and undo library covers in the metadata editor.
- Right-click a book in List or Covers to access its details actions.
- Double-click a book in List or Covers to open it in Hanni’s reader.

### Changed

- Edit metadata in a responsive layout with paired fields, a cover sidebar,
  a multiline description and one-click saving for individual books.
- Open the full metadata editor from book options. Conversion now uses
  **Use library details** instead of per-field overrides in the desktop app.
- Import and read CBZ files up to 1 GiB (2 GiB unpacked). Hanni skips
  page processing for duplicate CBZ files and reuses the cover from import.
- Open CBZ and CBR books faster by sharing one verified copy between pages
  and thumbnails. CBZ images load on demand when resuming a book.

### Fixed

- Allow undoing a collection icon change after marking a book as a favorite.
- Retire collection icons when metadata edits remove the final member and
  restore them when those edits are undone.
- Remove the invalid Clear action for favorites in bulk metadata edits.
- Avoid decoding the next comic page when it starts at the viewport edge.
- Prevent rapid page turns in large comics from exhausting the reader's
  memory. If a page fails to render, keep the last visible page and allow
  navigation to another one.

## [0.12.0-alpha.2] - 2026-12-20

### Added

- Run Hanni on Linux x86-64 from a single AppImage with Qt WebEngine included.
- Install Hanni on Windows x86-64 for the current user, with a Start menu
  entry and optional desktop shortcut. The portable ZIP is still available.

### Changed

- Connect to a Kindle already opened by KDE’s MTP service, or release its
  GNOME Files mount from Hanni after confirmation.
- Keep one opening screen until the first page is ready to read.
- Find book conversions and Images to CBZ in the toolbar’s Convert menu.
  The queue button beside Add books shows progress and opens even when no
  book is selected.
- Switch between one book and multiple books in the conversion workspace.
  Preview pages beside the settings for one book, or open a side panel
  beside a batch. Narrow windows show expandable sections inline.
- Show the first conversion preview page while the remaining chapters are
  counted. Reuse the layout engine for page turns within the same book
  and revisit recent pages without rendering them again.
- Show only applicable settings for the source, output and PDF mode. Mixed
  batches show how many books an option affects and apply it per book.
- Navigate conversion settings by category, compare text or rendered pages
  before saving, and see queue controls that apply to the current jobs.

## [0.12.0-alpha.1] - 2026-12-17

This first public preview brings the library, reader and converter together.
Try importing a DRM-free book, opening it with Ctrl+R and using Ctrl+G to
compare the original with an e-reader copy. Start with a separate library:
older builds cannot open a catalog upgraded to schema 10.

### Changed

- Use Windows Portable Devices to send and verify Kindle books, inspect
  device storage and remove reviewed documents on supported readers.
- Show Kindle actions on Linux when a supported USB reader is detected.
  Ctrl+K still opens batch selection without a connected device.

- Follow the system theme by default and remember a light or dark override
  across libraries.
- Keep reader controls in the app theme. New reflowable books use Personal
  with automatic page colors; previously saved reading choices still apply.
- Check Linux, Windows and macOS changes in CI. Linux and Windows test
  builds include the matching reader and conversion helpers.
- Use one **Read in Hanni** button and switch between available files
  in the reader toolbar. Use **Show original** to open a file elsewhere.

### Fixed

- Give Hanni its own desktop identity so window managers can group its windows separately from OpenCode Rune.
- Resolve packaged Windows reader and print helpers, preserve binary pipe
  framing and verify export folder and staging identities by handle.
- Open the library lock for reading and writing on Windows.
- Find the document and Kindle decoders when running tests with Cargo 1.100.

### Security

- Update the bundled SQLite library and ZIP reader. Only open library
  folders you trust, and back up your library before upgrading.

## [0.11.0-alpha.1] - 2026-12-16

### Added

- Native organizer (Ctrl+O), extended edition metadata, tags, collections,
  reading status, ratings, compound library queries and smart shelves.
- Batch previews with persistent undo, duplicate review and offline
  suggestions for missing metadata. Existing editions remain independent.

### Changed

- Schema 10 adds edition details and organizer history. Back up the library
  before opening it in this release; older builds cannot open schema 10.
- Use library details can supply series, volume, language, publisher, year,
  description, ISBN and tags when preparing conversions.

## [0.10.0-alpha.1] - 2026-12-16

### Added

- Conversion center (Ctrl+G), named device presets, multiple verified copies,
  format-specific reading and export, conversion history and removal.
- Offline text reconstruction, chapter editing, appearance, covers, metadata,
  image processing, PDF extraction and local OCR, comic volumes and print output.
- Text and page comparisons, quality warnings, persistent batch jobs,
  opt-in import rules and the hanni-convert command-line interface.
- Direct reading of plain text and support for legacy encodings.

## [0.9.0-alpha.5] - 2026-12-16

### Added

- Local HTML, HTM, RTF and DOCX import, reflowable reading and optional
  EPUB 3 conversion through a separate offline document helper.
- Heading navigation, embedded raster images, simple tables and text
  formatting with the existing search, notebook and resume tools.
- Schema 9 and verified export of original documents.

## [0.9.0-alpha.4] - 2026-12-15

### Added

- Linux CBZ and CBR support, first-page covers, natural page ordering,
  ComicInfo.xml metadata and verified original export.
- Comic view with single pages, two-page spreads, manga direction,
  continuous strips, zoom, thumbnails, page notes and resume.
- Schema 8 preserves existing assets while adding comic archives.

## [0.9.0-alpha.3] - 2026-12-15

### Added

- Read DRM-free FictionBook (FB2 and FB2.ZIP) and Kobo (KEPUB and
  KEPUB.EPUB) in the integrated reader. Import covers and metadata,
  create a separate EPUB, and export either format.
- Schema 7 adds the three source formats to existing libraries.

## [0.9.0-alpha.2] - 2026-12-15

### Added

- Import and read DRM-free MOBI and AZW3 with covers, navigation, search,
  notes and resume. Convert locally to EPUB and export either copy.
- Migrate existing libraries to schema 6, preserving asset identities,
  conversion history and reading data.

## [0.9.0-alpha.1] - 2026-12-15

### Added

- Linux PDF import, title and author extraction, first-page covers and
  verified folder export. Read fixed-layout pages in the integrated reader
  with zoom, continuous scrolling, thumbnails, page jumps and local resume.
- Search, word selection, highlights and annotations for PDF text layers.
  Bookmarks also work on image-only pages.

## [0.8.0-alpha.6] - 2026-12-15

### Added

- A floating toolbar for selections and saved highlights. Click a color to
  save, or open notes and definitions. Use Shift+F10 to cycle through
  visible highlights, Delete to remove and Ctrl+Z to restore.

## [0.8.0-alpha.5] - 2026-12-15

### Fixed

- Show a live selection overlay while dragging across words and lines.
  Review the complete excerpt in the note editor before saving.

## [0.8.0-alpha.4] - 2026-12-15

### Added

- Bookmarks, highlights, notes and full-book XHTML search in the unified
  Linux reader. Look up English words locally with WordNet 3.0 and see
  estimated time remaining, reading time and page turns in Tools.

## [0.8.0-alpha.3] - 2026-12-15

### Changed

- Unified Linux EPUB reading in the main window. Publisher and Personal
  share a content anchor, contents, appearance panel and reading progress.
- Replace the publisher window with an offscreen layout helper. Add
  viewport pagination, continuous scrolling, full screen, spacing controls
  and optional page transitions. Catalog schema 5 remains compatible.

## [0.8.0-alpha.2] - 2026-12-15

### Added

- Optional Linux publisher layout with original EPUB styles, embedded
  resources, internal links, zoom and independent progress in Qt WebEngine.

## [0.8.0-alpha.1] - 2026-12-15

### Added

- Read original and generated EPUBs inside Hanni. Navigate through sections
  and passages, change size, typeface, margins and theme, and resume locally.
  Catalog schema 5 remains compatible.

## [0.7.0-rc.1] - 2026-12-15

Catalog schema 5 is unchanged from 0.6.0.

### Added

- Select and convert books, review filenames and space, and send a queue to Kindle on Linux.
- Search and verify TXT and AZW3 documents and remove confirmed device copies.
- Recover matching interrupted Kindle book uploads when retrying the same
  filename within 24 hours on Linux.
- Use a stable per-source Kindle key for new AZW3 conversions and send a
  verified library thumbnail alongside the book when available.

## [0.6.0] - 2026-12-15

Catalog schema 5 adds AZW3. Back up the library before migration.

### Added

- Local EPUB to Kindle KF8 conversion using Boko, with contents preview,
  cancellation, source verification and recovery metadata.
- Open or export the AZW3 separately. Linux Kindle USB transfer selects
  the converted AZW3 for EPUB originals. Hardware AZW3 testing is pending.

### Fixed

- Avoid requesting a USB reset on release for Kindle ID 1949:9981.

## [0.5.1] - 2026-12-15

### Fixed

- Keep the USB session open through filename review and verification.
  Closing it after detection disconnected the tested Paperwhite before
  the transfer could start.

## [0.5.0] - 2026-12-15

Uses catalog schema 4, unchanged from 0.4.0.

### Added

- Experimental Linux USB transfer for Kindle TXT books. Review the name
  and free space, verify the downloaded bytes and recognize identical
  files on retry. Interrupted direct writes may leave incomplete files.

## [0.4.0] - 2026-12-15

Uses catalog schema 4, unchanged from 0.3.0.

### Added

- Find mounted removable drives on Linux and preview available space
  and file size. Offer a volume unmount after a verified root-folder copy.

### Fixed

- Stop an export if the selected volume disappears or another folder
  takes its place. A disconnected mount point can no longer silently
  redirect the copy to the underlying directory on Linux.

## [0.3.0] - 2026-12-15

Uses the same schema 4 as 0.2.0. Back up the closed library before
upgrading from earlier schemas.

### Added

- Export a managed EPUB or TXT to a folder with a suggested filename and
  a format choice. TXT-only books can be converted before export.
- Verify staged copies against the catalog SHA-256, prevent overwrites and
  show a receipt. Retry failed copies and recover interrupted staging files
  when the same destination is available again.

## [0.2.0] - 2026-12-15

Back up the entire closed library before upgrading. Schema versions 1–3
migrate automatically to 4. Older Hanni builds need the pre-upgrade backup.

### Added

- Import UTF-8 TXT and create a local EPUB 3 with a linked table of contents.
  Preview the opening passage, select a language and adjust chapter and line
  handling before conversion.
- Open and repair the TXT and EPUB independently in one library entry.
  Conversion settings, source hash and converter version accompany the EPUB
  in the catalog and recovery metadata.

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
