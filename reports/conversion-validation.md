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
