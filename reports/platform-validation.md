# Platform validation after M6

2026-12-16 · Hanni 0.11.0-alpha.1 · x86-64 · schema 10

The feature set remains at M6. This pass covers the existing application
before reorganizing its interface. All inputs were local test books.

| Evidence | CachyOS Linux | Windows 10 VM |
| --- | --- | --- |
| Automated Rust tests | 193 workspace tests passed | 40 selected integration tests passed |
| Conversion matrix | 129 conversions, 143 files verified | 129 conversions, 143 files verified |
| Library | SQLite integrity, foreign keys, migration and recovery | Unicode paths, restart, locks, relocation, import, search, organizer and export |
| Desktop | Wayland and Orca, see [M6 validation](organization-validation.md) | Native picker, PDF, CBZ, EPUB and DOCX, search and organizer |
| Hardware | Simulated Kindle regression; earlier physical validation under M3 | No USB passthrough |

## Linux

Host kernel `7.3.8-1-cachyos-eac`. Built with Rust 1.99.1. Formatting,
Clippy with warnings denied, Qt publisher rendering, selection, highlights,
anchors and pagination passed. The simulated Kindle suite included recovery
from interrupted transfers. The conversion matrix ran under `unshare -Urn`
with socket tracing following child processes; zero IPv4 or IPv6 socket
events. This is not a test of independent desktop services.

```sh
cargo fmt --all --check
cargo clippy --workspace --locked --offline --all-targets -- -D warnings
HANNI_REQUIRE_PRINT=1 cargo test --workspace --locked --offline
cargo build --workspace --release --bins --locked --offline
python3 apps/desktop/tests/publisher.py
python3 apps/desktop/tests/kindle.py
unshare -Urn python3 apps/desktop/tests/routes.py target/release/hanni-convert samples/*
```

Use local English and Spanish OCR models and one distinct sample for each
source: EPUB, KEPUB, FB2, FB2.ZIP, DOCX, HTML, HTM, RTF, PDF, CBZ, CBR,
MOBI, AZW3 and TXT.

## Windows

Windows 10 IoT Enterprise LTSC 2021, build 19044.1288, QEMU/KVM, four
virtual CPUs, 3 GiB RAM, basic display, NTFS, no network adapter. The VM
used its own disposable disk. Shut down and removed after validation.

Cross-built the Rust executables for `x86_64-pc-windows-msvc` with a
static CRT, Clang and LLD. Used MSYS2 UCRT64 libraries for separate C++20
helpers (Qt 6.12.1, WebEngine 6.140.0, Poppler 26.12.0, libarchive 3.8.11).
Used `windows.py --stage-only` with cross-built helpers. The alternate
[native build instructions](../docs/windows.md) were not independently
tested. Linking reported missing vendor debug symbols, not missing runtime
libraries. No Rust, MSYS2 or Qt installation was needed in the guest.

- Executed catalog (11), conversion (7), export (7), library view (9) and
  organizer (6) integration tests in Windows. This is a subset of the Linux suite.
- Ran `apps/desktop/tests/routes.ps1 -AllTargets` with all 14 inputs.
  The PowerShell test compares original bytes, managed copies, output
  hashes, provenance and counts using CLI results and recovery JSON.
- Reopened the library, searched `format:epub` and found one of three
  books. Used Ctrl+R, turned pages, toggled personal and publisher styling
  with Ctrl+D, and verified artwork and a table. Opened Ctrl+O. Used the
  Windows file picker to add a DOCX and read its illustrated content.
  Also opened a PDF and a nine-page CBZ with the fixed-layout reader.
- The first export run exposed two real identity problems: creation time
  alone did not distinguish replacements of a folder or a staging file.
  Windows now uses the volume serial and file index from the open handle.
  Tests also compare canonical paths and simulate disconnection after
  closing the stream on Windows, where renaming the open parent failed.
- The first EPUB run fell back to basic text. A pipe probe isolated the
  lost first byte of the next JSON command when switching from buffered
  to descriptor input. Using the same descriptor API throughout restored
  full layout. The final native run displayed both styles.

## Scope

Windows is a local test bundle, not a signed installer. Windows 11, physical
GPU performance, Windows assistive technology, OCR on Windows, external
file associations and physical USB were not validated here. Direct libmtp
Kindle transfer is Linux-only. macOS remains untested.
