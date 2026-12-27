# Privacy in Hanni

Hanni is designed to work without telemetry. It does not send usage
statistics or automatic crash reports. Diagnostic logs will stay
on your device.

The library database includes titles, credits, favorites, file hashes and
the original path for new imports when it can be stored as Unicode. Paths
can include your username. Original paths are not written to the recovery
JSON. Backups include the database. Revealing a file passes its path
to your file manager.

The library theme is saved in `prefs.json` in Hanni's per-user configuration
directory, outside the library and its backups.

Read in Hanni processes the managed book locally. The catalog stores the
reading position and display preferences per edition and file
hash. These settings are included in library backups, not in book files.
The reader does not request remote resources or send reading progress.
On Linux, a private pipe sends verified EPUB entries to an offscreen
Qt WebEngine process with an in-memory profile. Hanni's own isolated
layout code returns the visible pixels, text for accessibility, link
locations and a content offset. The book's own scripts are disabled.

For HTML, HTM, RTF and DOCX, a separate local helper receives the file
bytes, a fallback title and modification time through a pipe. It creates
a reading copy in memory. It does not request linked files, run macros
or evaluate field instructions. Only explicit conversion saves an EPUB.

The PDF helper reads document bytes through private pipes. It renders
pages and extracts text locally with Minji. Hanni never executes
PDF actions or submits forms. A web or mail address in a PDF opens in your
browser or mail app only after Hanni shows it and you accept. Page thumbnails
and extracted search text are held in memory.

On Linux, the comic helper receives archive bytes through private pipes.
It reads image entries and ComicInfo.xml in memory without extracting
files to disk. Page notes may include the image name in the archive.

Bookmarks, highlighted excerpts, notes, estimated reading seconds and
page-turn counts are kept in library.db, scoped to the edition and file
hash. A backup of this database includes them. Reader searches and
dictionary lookups are not saved. English definitions come from the
local WordNet archive.

Edition details, tags, collections, manual reading status, ratings, saved
searches and duplicate decisions stay in the local catalog. Organizer history
keeps up to ten batches of previous and new details for undo. Recovery JSON
includes edition details; keep it private along with the library database.
The organizer reads optional embedded metadata locally. Only explicitly saved
searches persist. Choosing Use library details during conversion can embed
bibliographic fields and tags in the copy. Collections, ratings and reading
status are not added to exported book metadata.

The conversion queue, import rules and saved profiles live in library.db.
They may include replacement text, chapter labels, metadata and local paths
to fonts or covers. Clear finished jobs to remove their requests from the
queue. Conversion history retains hashes and timestamps after a copy is
removed. Recovery metadata includes output settings and quality summaries,
but omits text samples, replacement rules, manual chapter edits and font
and cover paths. Preview pages are rendered locally. Optional OCR passes
page images to a local Tesseract process. Opening Add-ons checks local
installations. Only an explicit install or download contacts external services:
the system package manager uses its repositories and curl requests selected
language files from raw.githubusercontent.com. The hosts receive your IP
address and the requested package or language codes, not books or page images.
Downloaded models and default language preferences stay outside the library.

Recognize text in the comic reader passes the visible pages to the same local
process. The recognized text is kept in the `text` folder of the library, named
by the hash of the comic and separate from the original file. Highlights store
the quoted text and its position in library.db. Text you correct or add is
kept in the same folder. You can delete the `text` folder at any time;
highlights and notes remain, but your corrections are lost.

TXT conversion runs locally. The library database and recovery JSON store
the source hash, converter version, language and text layout settings.
The EPUB contains the book text, title and credited authors. Hanni does
not send the text to a conversion or speech service.

EPUB to AZW3 conversion runs locally with Boko. The generated Kindle
book contains text, embedded metadata and resources from the EPUB.
The recovery record includes the source hash, engine version, contents
count and cover availability.

Folder export writes the selected book to the destination you choose.
While a copy is pending, the local catalog records a hashed folder identifier,
a random staging name and file identity for cleanup after interruption.
It does not add your library database or recovery JSON to the export.

On Linux, drive discovery reads the local mount table and system device
attributes. Hanni checks for a .kobo directory on removable storage without
opening the reader database. A user-requested unmount passes the selected
mount path to GIO.

On Windows, Hanni listens for Windows Portable Devices events and checks
device instance IDs locally for a supported USB vendor and product. These
IDs can contain serial numbers. Hanni does not log or persist them. Detection
does not open the Kindle's storage. The Windows helper uses WPD on demand.
The connection token uses hashed device and storage identifiers in memory.

On Linux, Hanni listens for USB connection events and checks local USB
device identifiers and bus addresses in sysfs to show Kindle actions.
Discovery does not open an MTP session, read serial numbers or list books.

On Linux and Windows, Send to Kindle starts a local helper to inspect USB devices,
storage and the documents folder. The helper receives the chosen name and
verified TXT or AZW3 through a local pipe, then compares the reader's copy
with the source. Hanni does not save the device listing or serial number
in the catalog or contact Amazon. On Linux only, interrupted transfers use
a hash of the reader serial (from MTP or Linux USB device information)
and destination as a local filename under
`$XDG_STATE_HOME/hanni/mtp` (normally `~/.local/state/hanni/mtp`). The
record contains an MTP object handle and source SHA-256. It is removed
after verification. Abandoned records are ignored after 24 hours and
can be deleted to disable recovery of those transfers.

The Kindle library view keeps a snapshot of supported document names,
sizes and handles in memory. Choosing Verify copies reads eligible files
to compute hashes locally. Confirmed removal reads the target again and
deletes only the reviewed device document. The snapshot is not synced
or added to your library catalog.

For new AZW3 conversions Hanni derives the Kindle identifier from the
first ten hexadecimal characters of the source SHA-256. On USB transfer
it also checks the corresponding JPEG in `system/thumbnails` and writes
a missing thumbnail from the embedded cover. It never replaces a
different image.

## If you choose to report a bug

In a future version, **Report a problem** will prepare a technical summary
on your device. You will be able to read, edit, copy, or discard it. You can
also describe the problem without sharing any logs.

If you choose to open GitHub, the issue form will open without your diagnostic
data. You decide what to paste and when to publish it. Anyone can read a
public issue, so check your text and screenshots before posting.

If a bug could expose data or compromise your device, use the
[private security channel](SECURITY.md).
