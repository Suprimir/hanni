# Conversion CLI (`hanni-convert`)

An offline, headless tool for testing the M5.4 conversion pipeline without the
desktop UI. It makes no network connections.

```sh
cargo run -p hanni-desktop --bin hanni-convert -- --help
```

Build all matching helpers first with `cargo build --release --locked -p hanni-desktop`. Run `target/release/hanni-convert` from that directory tree.

## Library selection

`--library DIR`, else `$HANNI_LIBRARY`, else `./library`. Add `--json` for
machine-readable output on list-style commands.

## Commands

`import FILE` adds a book, prints its ID and queues any matching import rule. `batch run` executes pending tasks.

| Command | Purpose |
| --- | --- |
| `books` | List books (id, title, author) |
| `assets BOOK` | List a book's assets (id, format, size, original or derivative, info) |
| `routes FROM` | Target formats available from a source format |
| `profiles` | Device profiles (id, label, extension, size, gray or color) |
| `preview BOOK --target T` | Prepare only. Prints the before/after quality report and writes nothing. |
| `convert BOOK --target T` | Prepare, then publish a derivative. Prints the new asset ID. |
| `batch enqueue --target T BOOK...` | Queue one request per book |
| `batch run [--limit N]` | Recover interrupted jobs, then run pending jobs. Exits non-zero if any fail. |
| `queue list` | Show jobs |
| `queue pause\|resume\|cancel\|retry\|clear [ID]` | Control one job, or all jobs when ID is omitted |
| `rules list` | Show auto-conversion rules |
| `rules set FROM TARGET` | Set a rule |
| `rules disable FROM` | Disable a rule (empty target) |
| `remove BOOK ASSET --confirm ASSET` | Delete a derivative |
| `cbz DIR --out FILE.cbz` | Build a CBZ from an images folder with `catalog::plates::folder` |

## Options

Used by `preview`, `convert`, `batch enqueue`, `rules set` and `cbz`.

- `--source ASSET_ID`: source asset. The default is the original.
- `--profile ID`: sets `options.profile`. IDs come from `profiles`, and unknown IDs are rejected.
- `--settings FILE.json`: a JSON object of options. `{"options": {...}}` is also accepted.
- `--option KEY=VALUE`: repeatable. VALUE is parsed as JSON and falls back to a string.

Options are applied in command-line order, so later flags win.

### Common settings

For example, save this as `settings.json` and pass `--settings settings.json`:

```json
{
  "profile": "clara",
  "style": "custom", "font_size": 115, "line_height": 1.5, "margins": 1,
  "cleanup": true, "quotes": "smart", "headings": true,
  "metadata": {"title": "Harbour", "author": "A. Rivera", "language": "en"}
}
```

Font size is a percentage and margins are in em. Print writers translate
these to points and mm. For extracted PDF text use `--option ocr=true
--option ocr_language=spa+eng`; for page images use `--target epub
--option fixed=true`. For comics try `--target cbz --option split=true
--option rtl=true --option volume_pages=100`. With a multivolume output,
the returned ID identifies the first part. Use `assets` to list them all.

## Safety

- `remove` needs `--confirm` with the same asset ID. It refuses originals.
- `cbz` will not overwrite an existing output file.
- Conversions never modify the source asset. They publish a new derivative.

## Example

```sh
hanni-convert books
hanni-convert assets <BOOK>
hanni-convert routes epub
hanni-convert preview <BOOK> --target azw3 --profile paperwhite
echo '{"profile":"<PROFILE>"}' > s.json
hanni-convert convert <BOOK> --target epub --settings s.json
hanni-convert batch enqueue --target epub <BOOK1> <BOOK2>
hanni-convert batch run
hanni-convert queue list
hanni-convert remove <BOOK> <ASSET> --confirm <ASSET>
hanni-convert cbz ./pages --out out.cbz
```

Exit codes: 0 success, 1 error, 2 no arguments.