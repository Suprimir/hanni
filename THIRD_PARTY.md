# Hanni third-party notices

Hanni is licensed under GPL-3.0-or-later. Dependencies and sample assets
retain their own licenses. See the [source repository](https://github.com/Suprimir/hanni)
for the build scripts and `Cargo.lock` at each tag.

## Rust and embedded assets

The desktop archives include `rust-notices.zip`. Its `packages.tsv` lists
the target's dependency versions, declared licenses and source links. The
inventory includes build and test packages, so not every entry is linked
into the application. For the crates.io source archive of a package, use
`https://crates.io/api/v1/crates/NAME/VERSION/download` and verify the
checksum in `Cargo.lock`.

- [Rune and Rune Kit](https://github.com/anomalyco/rune) supply the desktop
  toolkit. The archive includes Rune's MIT license, component notices and
  the Inter and IBM Plex Mono font licenses.
- [Boko](https://crates.io/crates/boko) handles ebook formats under
  GPL-3.0-or-later. Hanni uses the [bundled SQLite](https://sqlite.org/copyright.html)
  library through rusqlite.
- [Minji](https://github.com/Suprimir/minji) reads PDF and EPUB books and comics under MPL-2.0, with
  [hayro](https://github.com/LaurenzV/hayro), [Blitz](https://github.com/DioxusLabs/blitz) and
  [rars](https://crates.io/crates/rars).
  The archive includes the notices of the Foxit fonts, Adobe character maps and color
  profiles inside hayro.
- The alloc-stdlib 0.2.4 notice comes from alloc-no-stdlib, published from the
  [same repository](https://github.com/dropbox/rust-alloc-no-stdlib).
- The blake2s_simd 1.0.5 notice comes from its [upstream source revision](https://github.com/oconnor663/blake2_simd/blob/47714dc3c424e82213d7f2eb4a833e3843017be5/LICENSE).
- The [objc2](https://github.com/madsmtm/objc2) crates, only on macOS, use the MIT
  notice of their repository.
- The Taffy 0.15.1 notice comes from its [upstream source revision](https://github.com/DioxusLabs/taffy/blob/0064bd54cbe38bf1d8bcd6ec6ab0704d45fb048a/LICENSE).
  Those of [Taffy 0.17.0](https://github.com/DioxusLabs/taffy/blob/v0.17.0/LICENSE),
  [Wuff 0.2.10](https://github.com/nicoburns/wuff/blob/0bb77cb3448100b8f560abf796014c8b85d75e23/LICENSE) and
  [Void 1.0.2](https://github.com/reem/rust-void/blob/master/LICENSE-MIT) come from their repositories too.
  For crates without a packaged notice, the collector also uses the standard
  Apache 2.0 or MPL 2.0 text where applicable.

## Native components

The AppImage bundles Qt 6.10.2
and native libraries from Ubuntu 24.04, including
libmtp and XKB. It uses the [AppImage type 2 runtime](https://github.com/AppImage/type2-runtime/tree/20251108).

The macOS app only uses libraries of the system. Its notices are in
`Hanni.app/Contents/Resources/licenses`.

The Windows build uses MSYS2 UCRT64 packages
for Qt, codecs and runtime libraries.
`msys2-packages.txt` records the installed build environment, including
tools. `msys2-licenses/` contains license files supplied by those packages.
Keep these files with the binaries. The shared libraries are separate from
Hanni's executables and may be replaced with compatible builds.

- [MSYS2 packages](https://packages.msys2.org/) and [build recipes and patches](https://github.com/msys2/MINGW-packages)
- [Qt source archives](https://download.qt.io/archive/qt/)

## Documentation and optional data

The design prototypes use sample editions from [Standard Ebooks](https://standardebooks.org/).
The desktop archives do not include ebooks, WordNet or Tesseract language
models. See the user guide for separate installation instructions.
