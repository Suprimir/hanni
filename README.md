# <img src="apps/desktop/assets/hanni.svg" width="38" alt=""> Hanni

[![CI and builds](https://github.com/Suprimir/hanni/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/Suprimir/hanni/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-15594f)](LICENSE)
[![Development: alpha](https://img.shields.io/badge/development-alpha-c67534)](CHANGELOG.md)

**Organize, read and convert ebooks offline.** Hanni keeps the original book in your library and makes a separate copy for your e-reader. Compare the two side by side before you export. No account, telemetry or cloud service required.

**0.13.0-alpha.5** · [Get started](#get-started) · [User guide](docs/user-guide.md) · [Releases](https://github.com/Suprimir/hanni/releases) · [Changelog](CHANGELOG.md) · [Roadmap](ROADMAP.md)

![Hanni comparing an illustrated page in the original DOCX with a grayscale AZW3 conversion](docs/images/compare.png)

## What you can do

- **Organize your library.** Edit metadata in batches, group books by series or collection, and review possible duplicates without merging editions. Save a search like `tag:history rating:>=4 -status:finished` as a smart shelf.
- **Read in one window.** Switch between publisher styling and your own settings, highlight passages and add notes. The same reader offers page zoom for PDFs and right-to-left spreads for manga.
- **Convert and compare.** Preview the result, choose a device profile or queue a batch. Each copy stays with its edition. For scanned pages, add offline OCR and the languages you need from **Convert → Add-ons**.
- **Take books with you.** Export a verified copy to a folder or mounted drive. On Linux and Windows, you can also [send compatible books to a Kindle over USB](docs/user-guide.md#send-a-batch-or-manage-the-kindle-library-linux-and-windows).

Hanni works with DRM-free books. Available tools and conversion targets depend on the source format.

| Books and documents | Supported inputs |
| --- | --- |
| Ebooks | EPUB 2 and 3, KEPUB, FB2, FB2.ZIP, MOBI, AZW3 |
| Comics and fixed pages | CBZ, CBR, PDF |
| Text and documents | TXT, HTML, HTM, RTF, DOCX |

## Get started

Hanni is in **alpha**. Try it with a separate library and a few DRM-free books first.

| Platform | How to try Hanni |
| --- | --- |
| Linux x86-64 | Run the [AppImage](docs/appimage.md) with Qt included, or [build from source](#build-on-linux). |
| Windows x86-64 | Use the per-user setup `.exe` when available, or extract the entire portable ZIP. [Windows instructions](docs/windows.md). |
| macOS 13 or later | Experimental. Open the universal `.dmg` when available and drag Hanni to Applications. macOS blocks it the first time: [macOS instructions](docs/macos.md). Comics and PDF output are not supported yet. |

See [platform validation](reports/platform-validation.md) for the tested configurations. The Windows desktop was tested in a Windows 10 VM.

> **Upgrading an existing library?** Close Hanni and [back up the entire library folder](docs/user-guide.md#back-up-restore-and-repair) first. Hanni upgrades older catalogs to schema 10 automatically. Older versions cannot open the upgraded catalog.

### Build on Linux

Use stable Rust, a C/C++20 toolchain, `pkg-config` and a desktop session with a file chooser portal. Reading PDFs needs nothing else. For other features, install their development packages before building:

| Feature | Native dependencies |
| --- | --- |
| EPUB layout and illustrated documents | Qt 6 WebEngine Widgets |
| PDF creation | Qt 6 GUI |
| Comics | libarchive, Qt 6 GUI and image codecs |
| Kindle USB transfer | libmtp and GLib |

```sh
git clone https://github.com/Suprimir/hanni.git
cd hanni
cargo build --release --locked -p hanni-desktop
./target/release/hanni-desktop ./local/demo-library
```

The first build downloads dependencies. Once built, Hanni works offline. Omit `./local/demo-library` to use `~/Hanni Library`.

To add Hanni to the Linux application menu, run these commands from the extracted release folder in its permanent location. For a source build, use the repository root and set `bin="$PWD/target/release/hanni-desktop"` and `assets=apps/desktop/assets` instead of the first two lines.

```sh
bin="$PWD/hanni-desktop"
assets=.
data="${XDG_DATA_HOME:-$HOME/.local/share}"
id=io.github.Suprimir.Hanni
install -Dm644 "$assets/hanni.svg" "$data/icons/hicolor/scalable/apps/$id.svg"
desktop-file-install --dir="$data/applications" --set-key=Exec --set-value="\"$bin\"" "$assets/$id.desktop"
```

### Build the macOS app for local testing

With Rust, Xcode command line tools and Python 3.9+, run these commands from the repository root:

```sh
cargo build --locked --release --workspace --bins
python3 apps/desktop/macos.py target/release
open target/release/Hanni.app
```

Launch the bundle so Finder and the Dock use Hanni's identifier. This local build is ad-hoc signed and does not include the native Qt helpers.

### Your first book

Choose **Add books**, select a file and review where Hanni will store its copy. Choose **Add to library**, then select the book.

![Hanni library showing three editions of a sample book and the selected edition's details](docs/images/library.png)

| Shortcut | Action |
| --- | --- |
| `Ctrl+F` | Search the library or the open book |
| `Ctrl+R` | Read the selected book |
| `Ctrl+O` | Open the library tools |
| `Ctrl+G` | Compare, convert or manage formats |
| `Esc` | Close a panel or return to the library |

On macOS, use `⌘` instead of `Ctrl`.

## Product vision

You should be able to change readers, move your library or try a new format without losing your original files. Hanni stores books and their metadata locally, verifies copies with SHA-256 and keeps converted files separate from the originals. [How the library is stored](docs/catalog.md#managed-library-layout) · [Privacy](PRIVACY.md)

### Accessibility and usability

Use visible labels, predictable keyboard navigation and screen reader announcements. Communicate errors without relying on color alone. To reduce motion, set `HANNI_REDUCE_MOTION=1`. See the [desktop design reference](apps/desktop/assets/README.md) and [usability checks](docs/user-guide.md#evaluating-usability).

## Documentation and development

Found a problem? [Report a bug or request a feature](https://github.com/Suprimir/hanni/issues/new/choose). Use a sample book and remove private paths from screenshots. [Report security issues privately](SECURITY.md).

- [Versioning and release checklist](docs/releases.md) · [Third-party notices](THIRD_PARTY.md)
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
