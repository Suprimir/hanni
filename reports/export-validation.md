# Folder export validation — 0.3.0

Scope: Linux x86_64 on CachyOS, nested Weston Wayland, GTK desktop
portal, Orca and a local folder. No physical reader was mounted.
A device import, safe eject and offline restart on an e-reader remain
unverified.

## Reproduce

Use the [TXT conversion sample](conversion-validation.md) to create one
edition with TXT and EPUB. Select **Export to folder…**. Confirm the EPUB
recommendation, pick a new folder and change the stem to `Travel`. Run
`sha256sum` on the managed EPUB and `Travel.epub`. Repeat with TXT selected.
An independently generated EPUB has a different UUID and timestamp; compare
each export to its own source.

Run `cargo test --locked -p hanni-desktop --test export`. The tests exercise
both assets, protected content, unsafe and equivalent names, a collision
immediately before publication, changed staging bytes, cancellation during
copy and verification, permission denial and reconnection after interruption.

## Results

- The folder chooser, filename edit and receipt worked in the native UI.
  A 1,706-byte EPUB and its renamed copy both hashed to
  `b44900b1b9b5f4bed2aab5503518824ecffb828fb78a24e0b63c6e74cdead811`.
- From a TXT-only edition, conversion returned to the export screen with
  EPUB selected. Switching back to TXT exported the original 162 bytes
  with the same SHA-256 as the conversion sample.
- In a keyboard-only run, an existing `Viaje.epub` containing `keep`
  triggered a conflict. Orca announced the reason and focused Retry.
  Shift+Tab returned to the filename. Changing it to `Retry` and submitting
  produced the matching EPUB and left the existing bytes intact. The
  receipt distinguished the verified file from device import. Speech
  evidence is from Orca's output log, not human listening.
- An unprivileged process received permission denied for a mode `0555`
  folder. A 512 KiB tmpfs rejected a 400,000-byte file at preflight
  (1 MiB reserve). Filling a separate 2 MiB tmpfs after the first chunk
  produced `ENOSPC`. Neither case published a partial file.
- Forcing the process to exit after writing 65,536 bytes left a hidden
  staging file. Retrying in a new process removed it and exported the
  full 400,000 bytes without another import. The original and final file
  both hashed to `673081de3f8848b63716825729fc6ee01f396cbba2449779b26f4e2082a79a4d`.
  An initial simulated disconnect lost the cleanup record. The fix retains
  it while the folder is unavailable and checks folder and file identity
  on retry. Replaced staging files are left alone.
- A separate catalog import and export ran under `unshare -Urn` with
  `strace -f -e trace=network`. No IPv4 or IPv6 socket events were recorded.
  This probe covers the local file workflow and its children.
