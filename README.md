# Hanni

Hanni is an open-source desktop app for organizing, reading and converting ebooks offline. Keep the original book, read it on your computer and make a separate copy for your e-reader. No account, telemetry or cloud service required.

**0.11.0-alpha.1** · [User guide](docs/user-guide.md) · [Windows build](docs/windows.md) · [Changelog](CHANGELOG.md) · [Roadmap](ROADMAP.md)

![Hanni comparing an illustrated page in the original DOCX with a grayscale AZW3 conversion](docs/images/compare.png)

## What you can do

- **Organize your library.** Edit metadata in batches, group books by series or collection, and review possible duplicates without merging editions. Save a search like `tag:history rating:>=4 -status:finished` as a smart shelf.
- **Read in one window.** Switch between publisher styling and your own settings, highlight passages and add notes. The same reader offers page zoom for PDFs and right-to-left spreads for manga.
- **Convert and compare.** Preview the result, choose a device profile or queue a batch. Each copy stays with its edition. For scanned pages, you can run OCR locally with Tesseract.
- **Take books with you.** Export a verified copy to a folder or mounted drive. On Linux, you can also [send compatible books to a Kindle over USB](docs/user-guide.md#send-a-batch-or-manage-the-kindle-library-linux).

Hanni works with DRM-free books. Available tools and conversion targets depend on the source format.

| Books and documents | Supported inputs |
| --- | --- |
| Ebooks | EPUB 2 and 3, KEPUB, FB2, FB2.ZIP, MOBI, AZW3 |
| Comics and fixed pages | CBZ, CBR, PDF |
| Text and documents | TXT, HTML, HTM, RTF, DOCX |

## Get started

Hanni is in **alpha**. Linux is the primary platform. The [Windows test build](docs/windows.md) has been tested in a Windows 10 VM. macOS has not been tested. See [platform validation](reports/platform-validation.md) for coverage and limitations.

### Build on Linux

Use stable Rust, a C/C++20 toolchain, `pkg-config` and a desktop session with a file chooser portal. Install the development packages for the features you need before building:

| Feature | Native dependencies |
| --- | --- |
| EPUB layout and illustrated documents | Qt 6 WebEngine Widgets |
| PDF reading and creation | Poppler Qt 6 and Qt 6 GUI |
| Comics | libarchive, Qt 6 GUI and image codecs |
| Kindle USB transfer | libmtp and GLib |

```sh
git clone https://github.com/Suprimir/hanni.git
cd hanni
cargo build --release --locked -p hanni-desktop
./target/release/hanni-desktop ./local/demo-library
```

The first build downloads dependencies. Once built, Hanni works offline. Omit `./local/demo-library` to use `~/Hanni Library`.

**Upgrading an existing library?** Close Hanni and [back up the entire library folder](docs/user-guide.md#back-up-restore-and-repair) first. Hanni upgrades older catalogs to schema 10 automatically. Older versions cannot open the upgraded catalog.

### Your first book

Choose **Add books**, select a file and review where Hanni will store its copy. Choose **Add to library**, then select the book.

| Shortcut | Action |
| --- | --- |
| `Ctrl+F` | Search the library or the open book |
| `Ctrl+R` | Read the selected book |
| `Ctrl+O` | Organize editions, tags and collections |
| `Ctrl+G` | Compare, convert or manage formats |
| `Esc` | Close a panel or return to the library |

## Product vision

You should be able to change readers, move your library or try a new format without losing your original files. Hanni stores books and their metadata locally, verifies copies with SHA-256 and keeps converted files separate from the originals. [How the library is stored](docs/catalog.md#managed-library-layout) · [Privacy](PRIVACY.md)

### Accessibility and usability

Use visible labels, predictable keyboard navigation and screen reader announcements. Communicate errors without relying on color alone. To reduce motion, set `HANNI_REDUCE_MOTION=1`. See the [desktop design reference](apps/desktop/assets/README.md) and [usability checks](docs/user-guide.md#evaluating-usability).

## Documentation and development

- [Releases](https://github.com/Suprimir/hanni/releases) · [Versioning and release checklist](docs/releases.md)

- [User guide](docs/user-guide.md) · [Conversion CLI](docs/conversion-cli.md) · [Backup and recovery](docs/user-guide.md#back-up-restore-and-repair)
- [Architecture](reports/Hanni%20modular%20architecture.md) · [Catalog examples](docs/catalog.md) · [Validation reports](reports/)
- [Contributing](CONTRIBUTING.md) · [Code of conduct](CODE_OF_CONDUCT.md) · [Coding style](CODE_STYLE.md) · [Security](SECURITY.md) · [Authors](AUTHORS.md)

The desktop uses Rust, [Rune and Rune Kit](https://github.com/anomalyco/rune). The library catalog uses SQLite.

## License

Copyright © 2026 Suprimir

Hanni is free software. You can redistribute it and/or modify it under the
terms of the GNU General Public License as published by the Free Software
Foundation, either version 3 of the License, or (at your option) any later version.

Hanni is distributed without any warranty, including the implied warranties
of merchantability or fitness for a particular purpose. See the [license](LICENSE)
for details.

SPDX-License-Identifier: `GPL-3.0-or-later`
