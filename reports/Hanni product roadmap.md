# Hanni should prove the copy works

Hanni should help a beginner find a book, prepare a copy offline and know
what to check before reading. Calibre already automates format selection;
the opportunity is to explain **what happened to the original, why this file
was chosen and what the reader still needs to do** ([Calibre send logic](https://github.com/kovidgoyal/calibre/blob/9c5dd33ed2e1c15de86e53ea20e24346f81a454f/src/calibre/gui2/device.py#L1746-L1832)).
Start with unprotected EPUB and PDF, a searchable local library and one
user-selected folder. A mounted Kobo is a promising first destination because
its documented USB workflow accepts both formats ([Kobo USB instructions](https://help.kobo.com/hc/en-us/articles/360024775093-Add-non-protected-PDF-and-ePub-files-to-your-Kobo-eReader-using-your-computer)).
Without hardware, validate folder export and leave reader compatibility open.
These are design recommendations based on documentation, source code and
individual user reports; no Hanni usability, conversion or device results
are available.

## A visible receipt answers questions that import automation leaves open

A reader rebuilding a library after drive failure kept opening subfolders
until Calibre's creator explained how to reach folder import from **Add books**
([MobileRead, 2022](https://www.mobileread.com/forums/showthread.php?p=4218818#post4218818)).
Another reader who already used transfers wanted to know whether deleting
the downloaded files would also lose the books
([MobileRead, 2014](https://www.mobileread.com/forums/showthread.php?p=2963359#post2963359)).
Both questions have documented answers: Calibre can interpret each folder
as one book in multiple formats, and ordinary imports create managed copies
([import options](https://manual.calibre-ebook.com/gui.html#add-books),
[storage FAQ](https://manual.calibre-ebook.com/faq.html#where-are-the-book-files-stored)).
These self-selected reports identify questions to test, not their frequency
or the usability of current releases.

Hanni should first make **one file's journey** easy to explain. Show the
source and proposed library location before copying, then offer **Show in
folder** for each. Identify missing titles with a filename fallback and let
readers correct the catalog without rewriting the book. Test the receipt by
asking a newcomer which file they could move out of Downloads and then
reopening the library copy with the source unavailable. Before adding folder
import, try two unrelated titles beside a third in two formats. Can the
reader predict three records and four files without knowing a grouping rule?

## Separate book identity from file ownership

Calibre allows multiple formats per record. Its GUI auto-merge helper
compares authors, normalized titles and, when available, languages; that
match does not establish byte identity ([format management](https://manual.calibre-ebook.com/metadata.html#managing-book-formats),
[matching code](https://github.com/kovidgoyal/calibre/blob/9c5dd33ed2e1c15de86e53ea20e24346f81a454f/src/calibre/db/utils.py#L83-L122)).
Even source retention depends on the entry point: the watched-folder
implementation caches flagged duplicates and attempts to remove incoming
files before review ([watcher code](https://github.com/kovidgoyal/calibre/blob/9c5dd33ed2e1c15de86e53ea20e24346f81a454f/src/calibre/gui2/auto_add.py#L297-L316)).
Hanni should make source preservation invariant. Give each record a stable
ID and track each file's location, format and digest separately. Offer to
skip identical content; keep same-title files separate unless the reader
explicitly groups them. That protects distinct editions and leaves room for
a later conversion to point back to its source.

Calibre's SQLite catalog has an in-memory metadata cache. Its FAQ warns
about concurrent access on network drives, and rebuilding from individual
metadata files loses saved searches and conversion settings
([cache implementation](https://github.com/kovidgoyal/calibre/blob/9c5dd33ed2e1c15de86e53ea20e24346f81a454f/src/calibre/db/cache.py#L216-L226),
[network storage](https://manual.calibre-ebook.com/faq.html#i-am-getting-errors-with-my-calibre-library-on-a-networked-drive-nas),
[restore limitations](https://manual.calibre-ebook.com/generated/en/calibredb.html#restore-database)).
Start with one local writer and a documented backup unit containing catalog
and files. Stage and verify bytes before publishing a record; reconcile
interrupted writes at startup. A restore into an empty location should
recover edits as well as books. Measure search on representative libraries
before adding a second metadata cache or full-text index.

## Readers offer useful shortcuts without defining Hanni's scope

KOReader can link folders to collections and rescan them. That avoids a
second copy, a real advantage for large collections. But KOReader also
documents how copying a highlighted PDF without its companion data can leave
visible marks that the reader can no longer manage
([KOReader guide](https://koreader.rocks/user_guide/)).
A managed copy costs space but makes offline retrieval independent of the
Downloads folder. Show that cost up front. If participants routinely decline
the copy, test linked folders with missing-file recovery before committing
to a second storage model.

Foliate offers typography controls and navigation history and stores progress
and annotations in JSON ([Foliate features](https://johnfactotum.github.io/foliate/)).
Librum's 2024 architecture description distinguishes local downloads from a
larger server library and describes reconciling offline changes on reconnect
([Librum library design](https://github.com/Librum-Reader/Librum/wiki/Library-system)).
For Hanni, offer **Open with your reader** so users can check a book early.
A launch tells Hanni nothing about reading position. Label the export as the
book file alone, and postpone progress, annotation exchange and synchronization
until a round trip can preserve those separate data reliably.

## A successful write stops short of reader import

A Paperwhite owner reported failed emails but opened an AZW3 via USB; the
attachment and failure cause were unclear ([initial report](https://www.mobileread.com/forums/showthread.php?p=4574758#post4574758),
[follow-up](https://www.mobileread.com/forums/showthread.php?p=4574770#post4574770)).
Amazon describes a separate [Send to Kindle service](https://www.amazon.com/sendtokindle).
A service accepting a file does not establish native USB support. A Kobo
Libra 2 owner saw files on disk and green checks but almost none of roughly
150 books in the reader library ([MobileRead, 2022](https://www.mobileread.com/forums/showthread.php?p=4270735#post4270735)).
Neither account isolates a software defect. Together they show why a
recommendation needs **a model and a delivery route**, and why a copy
confirmation must say what was verified.

Calibre separates device preferences, conversion profiles and outgoing
metadata rules ([send controls](https://manual.calibre-ebook.com/gui.html#send-to-device),
[page setup](https://manual.calibre-ebook.com/conversion.html#page-setup),
[metadata rules](https://manual.calibre-ebook.com/template_lang.html#templates-and-plugboards)).
Keep those decisions separate internally but present one preview: the chosen
file, reason, output name and path, with a way to change the choice.
For a generic folder, promise only a verified copy. On a mounted Kobo, say
**Copied. Eject and check My Books.** Make the instruction audible to a
screen reader and keep it available after progress ends. Test what a beginner
does if a title is missing before offering a batch retry.

The Kobo Clara BW is a candidate, not a verified target. Kobo lists older
models without EPUB 3 support and
directs Adobe-protected content to a different workflow
([Kobo format matrix](https://help.kobo.com/hc/en-us/articles/360017763713-File-formats-your-Kobo-eReader-and-Kobo-Books-app-support)).
Record the actual host, model and firmware. Check EPUB 2, EPUB 3 and PDF
hashes before eject, then confirm discovery, opening and reopening after
restart with Wi-Fi off. A folder simulation cannot answer those questions.

## Conversion needs a demonstrated reading benefit

Calibre transforms an intermediate XHTML representation, with options for
chapter detection, typography and navigation. PDF extraction can misread
columns and paragraph boundaries ([conversion pipeline](https://manual.calibre-ebook.com/conversion.html#introduction),
[PDF limitations](https://manual.calibre-ebook.com/conversion.html#convert-pdf-documents)).
Keep PDF unchanged. If users want better navigation for plain prose, compare
native TXT against an optional UTF-8 TXT to EPUB 3 prototype. Kobo already
lists TXT, so require evidence of easier reading before shipping the extra step.

Preserve the source hash, converter version and settings. Compare paragraphs
after documented newline normalization, including non-Latin text and literal
markup characters. Reject invalid input without substitution. Check packaging
and navigation against [EPUB 3.3](https://www.w3.org/TR/epub-33/); font
obfuscation means an encryption manifest alone cannot prove DRM. Require
zero [EPUBCheck](https://www.w3.org/publishing/epubcheck/) errors, review
warnings and [Ace](https://daisy.github.io/ace/) findings locally, then check
reading order, navigation, speech and text enlargement manually. Publication
accessibility and keyboard access to Hanni itself need separate evidence
([EPUB Accessibility 1.1](https://www.w3.org/TR/epub-a11y-11/)).

## Conclusion

Use the first failed step to choose the next investment. If a reader cannot
find the original, improve the receipt. If the exported bytes match but the
title never appears, investigate device import before introducing another
converter. If a screen reader announces progress but misses recovery
instructions, fix the interaction before expanding the device list.
This makes the next milestone depend on what prevented someone from reading,
even when every file operation succeeded.
