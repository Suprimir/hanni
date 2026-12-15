# Local library validation — 0.1.0

Tested 2026-12-15 on CachyOS Linux x86_64, kernel 7.3.8, Rust 1.99.1,
Rune and Rune Kit `1cb1da99`. The GUI ran on a private Weston 15 Wayland
compositor nested in Xvfb, using the GTK desktop portal and Okular. The
session used a temporary home and test libraries. This is a functional
check, not a GPU benchmark or a Windows/macOS support claim.

## Storage decision

M1 uses managed copies. Linking saves the file bytes but requires a second
backup of each source tree and a way to relink moved files. For the three
distinct test books, managed storage added 5,341 bytes of EPUB payload
plus SQLite, sidecars and filesystem overhead. Moving all sources left
all three copies usable. The advisory original path is local to SQLite;
the managed names are relative. Book UUIDs, asset UUIDs and content hashes
serve different purposes. Linked storage remains a future option.

## Reproduce the input set

Run `python3 reports/library_fixtures.py ./local/m1-fixtures` with a new
directory. It creates deterministic samples and a `manifest.json` containing
the full SHA-256 and expected result for each input. Run as a normal user
on a filesystem honoring Unix permissions for the read-only case.

| Input | SHA-256 prefix | Expected and observed |
| --- | --- | --- |
| `edition-two.epub` | `74a756d411d8` | Import EPUB 2; open in Okular |
| `edition-three.epub` | `df442f116723` | Same title, distinct edition; open in Okular |
| `duplicate.epub` | `df442f116723` | Skip after edition three, no extra record |
| `no-title.epub` | `bb87572b9c29` | Filename and unknown author; open in Okular |
| `broken.epub` | `a63029f5541c` | Reject, offer retry or cancellation |
| `blank.pdf` | `95e42f1a1cff` | Reject; PDF import is outside M1 |
| `read-only/` | directory, mode `0555` | Explain failure and offer another folder |

The samples exercise Hanni's reader, not full EPUB conformance. The
missing-title input deliberately lacks normally required metadata.

## Acceptance checks

- **Import and restart:** selected the missing-title EPUB through the
  Wayland file chooser in dark mode, confirmed with the keyboard, restarted
  and searched by the fallback name. Okular displayed the expected text.
- **Recovery:** imported both editions and the missing-title sample, renamed
  one edition, moved the sources, copied the closed library to a new root and
  reopened it. `PRAGMA integrity_check` returned `ok`; all three file hashes
  and sidecar titles matched. Both editions opened from the restored root.
  Replacing a managed file with unrelated bytes produced one issue. Selecting
  its original in **Restore from file** preserved the changed bytes in a
  `.bak` and returned the check to zero issues.
- **Permissions:** a read-only root created no files. Choosing a writable
  directory in the same session created its own `library.db`.
- **Accessibility:** checked keyboard search, row focus, both themes, compact
  details at 480 px and return focus. Used Orca 51.2, AT-SPI 2.62.2 and
  Speech Dispatcher with audio routed to a null device. Orca's speech log
  included “Add books file chooser”, “Checking EPUB”, the malformed-file
  explanation, “Try again button”, “Copying and verifying book” and the
  completion count. Tested with `HANNI_REDUCE_MOTION=1`. These checks assess
  generated speech and navigation, not intelligibility or user comfort.
- **Optimized build:** launched the packaged executable in Weston at
  1420 × 900 with 18 synthetic EPUBs containing sample covers. Switched
  from the light list to dark covers, searched for Austen and navigated
  the three results with the keyboard. In a separate restart check, an
  edited title, primary author and favorite survived while the source
  and managed EPUB hashes stayed identical.
- **Automated checks:** run `cargo test --workspace --locked`, `cargo fmt
  --all -- --check`, `cargo clippy --workspace --all-targets --locked --
  -D warnings` and `cargo build --workspace --examples --locked`. Tests
  cover migrations, path limits, space boundaries, shared credits,
  interrupted publication, sidecar conflicts and safe repair.
