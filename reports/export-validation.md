# Folder export validation — 0.3.0

Scope: Linux x86_64 on CachyOS, nested Weston Wayland, GTK desktop
portal, Orca and a local folder. No physical reader was mounted.
This folder test did not cover a physical reader. See the separate
[Kindle USB probe](#kindle-paperwhite-usb-probe--2026-12-15) below.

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

## Mounted destination checks — 0.4.0

On CachyOS Linux x86_64, used a private mount and network namespace with
a 32 MiB tmpfs at `/mnt/My Reader`. A private view of `/sys/dev/block`
supplied the removable flag. The test volume contained an empty `.kobo`
directory. This is a simulated destination, not a physical Kobo.

- In Weston, keyboard navigation selected the discovered volume and copied
  `Viaje.epub`. The destination displayed 32 MiB free and 1,706 bytes to
  copy. Its SHA-256 matched the source recorded above. `strace -f` recorded
  zero Internet socket events for the isolated application and children.
- A test double for `gio mount --unmount` checked the exact argument list,
  hashed the exported file and unmounted only the private tmpfs. Hanni
  checked the mount table before reporting success. Real GIO integration
  with removable hardware, physical eject and device import remain untested.
- With no drives present, Orca initially missed the result. Moving focus
  to the folder action with the result as its description fixed this.
  A keyboard-only retest announced the missing drive, selected a regular
  folder and read out size, free space and the verified copy receipt.
- A separate probe changed the mount to read-only, removed it, then mounted
  another tmpfs over the same directory. Export rejected all three stale
  or read-only selections. The underlying directory and replacement volume
  remained empty until a fresh selection. `cargo test -p hanni-desktop
  --test export` also covers path replacement during copying and publication.

For physical validation, record the host OS, model, firmware and USB route.
Compare the exported hash before ejecting, check the title in the reader's
library, open it, restart offline and reopen it. Do not count a successful
copy or unmount as a device import.

## Kindle Paperwhite USB probe — 2026-12-15

Host: CachyOS Linux x86_64, kernel 7.3.8-1-cachyos-eac. The owner identified
the reader as a 12th-generation Paperwhite. USB reported Paperwhite and
`1949:9981`; libmtp 1.1.23 mapped that ID to a Scribe. Do not infer model
or capacity from this identifier. The owner reported firmware
`5.18.5.0.1` from the Kindle settings; MTP returned no firmware version.

Hanni 0.4.0 imported and exported a synthetic UTF-8 TXT in a disposable
library. A separate libmtp probe copied it over USB to
`documents/Hanni - Prueba PW12.txt`. Reading the staged bytes succeeded,
but the MTP rename failed. After checking the final name was still free,
the probe uploaded the TXT directly, verified the final download byte for
byte, and removed only its verified staging object. The 318-byte source
and final readback shared SHA-256
`83712e916a7dd696c1668d2bb3e2b94a7f56bab5743fe33786e16f7d5e283aec`.

The owner confirmed that the Kindle listed and opened the document,
displayed the accents and ñ correctly, and showed the final code
`LUNA 42`. The owner then enabled airplane mode, restarted the Kindle
and successfully reopened the same TXT while still offline.
This probe does not establish atomic MTP publication or desktop MTP support.

## Desktop Kindle integration — 0.5.0

`python3 apps/desktop/tests/kindle.py` compiles the production helper
against a simulated transport. Twelve cases passed: exact copy with BOM
and CRLF, identical retry, two different-content conflicts, changed USB
address, multiple readers, read-only storage, low capacity, invalid path,
short read, changed bytes and interrupted upload.

In a Wayland keyboard-only session with Orca, the desktop selected the
original TXT from a TXT + EPUB edition and sent `documents/Viaje.txt`
through the simulated transport. Orca announced the destination and
verified result. With the real helper and no reader connected, Orca read
the connection guidance and Escape returned focus to Send to Kindle.

The hardware probe above used a different program. Direct writes cannot
guarantee atomic publication. A failed transfer may leave a partial
file; retry checks existing bytes and never attempts automatic deletion.

## Physical desktop transfer — 0.5.1 fix

On the same Paperwhite, closing the initial MTP session coincided with
USB disconnects before sending. With the single-session release build,
keyboard navigation in Wayland selected Viaje (TXT + EPUB), edited the
name to `Hanni - Viaje` and sent `documents/Hanni - Viaje.txt`. The helper
read back all 162 bytes before closing the session. Orca announced the
verified copy. The displayed SHA-256 matched the original TXT:
`f98deed35f2f73a731eff99f895ce1f8d3196c3471c41876d20013617f20c925`.
The owner confirmed that the second document appeared correctly in the
Kindle library. Linux recorded a USB disconnect in the same second as
the successful readback. The cause remains under investigation.

### Rear motherboard USB port, read-only control

On 2026-12-15 the same Paperwhite used Linux port `5-1` rather than
front port `1-3`. After enumeration, the reader stayed present for a
15-second passive interval and another 15 seconds after the 0.5.1 helper
read storage information. At 15:38:33 the test closed the helper's input
without sending a filename or book. The kernel logged a USB disconnect
at 15:38:34.002209 during session teardown. The device remained absent
for the next ten seconds. No upload was requested.

This reproduces the disconnect without a write or the front port. The
timing implicates session teardown but does not distinguish libmtp's
release behavior from the reader firmware or host USB stack.

### Kindle connection strategy — Linux investigation

Calibre's [Unix MTP driver](https://github.com/kovidgoyal/calibre/blob/36ba4b5c276d8ff5135a7081d3e06ec6bfea6732/src/calibre/devices/mtp/unix/driver.py#L215-L266)
retains a device across operations and drops the reference on eject,
removal or shutdown. Its [native binding](https://github.com/kovidgoyal/calibre/blob/36ba4b5c276d8ff5135a7081d3e06ec6bfea6732/src/calibre/devices/mtp/unix/libmtp.c#L185-L255)
opens an uncached libmtp device and releases it during cleanup. Keeping
the handle reduces how often teardown runs; it does not change teardown.

In libmtp 1.1.23 the [device table](https://github.com/libmtp/libmtp/blob/v1.1.23/src/music-players.h#L3719-L3720)
assigns generic [Android flags](https://github.com/libmtp/libmtp/blob/v1.1.23/src/device-flags.h#L320-L326)
to 1949:9981. [USB cleanup](https://github.com/libmtp/libmtp/blob/v1.1.23/src/libusb1-glue.c#L2103-L2113)
can therefore request a USB reset after a normal MTP close. A [Linux
report](https://github.com/libmtp/libmtp/issues/436) and [upstream proposal
with macOS tests](https://github.com/libmtp/libmtp/pull/473) describe the
same symptom. Neither proves what the installed library did on this host.

**Hanni experiment:** use one short-lived helper per user operation.
Clear only the reset-on-close bit on the selected raw descriptor before
opening. Preserve the remaining quirks, normal release and timeout. No
system-wide changes, permanent USB claim or serial-number cache. A later
batch could share one handle until the user finishes. Releasing MTP does
not guarantee that the Kindle leaves USB mode; unplug after verification.

The bit is internal to libmtp. Recheck it when upgrading. The library
can also [add flags dynamically](https://github.com/libmtp/libmtp/blob/v1.1.23/src/libmtp.c#L2065-L2069).
The mock checks the pre-open flags with and without an upstream fix.
Physical acceptance requires consecutive read-only probes with the same
USB address, no USB reset or removal, then a verified copy and reopen.

### Physical read-only retest — 2026-12-15

On rear port `5-1`, the release helper built with the change in
`6831dba` completed three separate probe processes at 15:49:29–30.
Each returned success, with one `USBDEVFS_CLAIMINTERFACE` and zero
`USBDEVFS_RESET` calls in the ioctl trace. All three retained bus 005,
device 006. The reader was still present on the same port and address
afterward, with no kernel reset, removal or re-enumeration during the
test. No book was written. The earlier control lost the device on close.

### Consecutive physical writes and retries — 2026-12-15

Using the same release helper directly (not a desktop batch action),
three independent sessions each uploaded a new UTF-8 TXT to documents
and compared the downloaded bytes. Three further sessions retried the
same names and contents. Each returned SAME (11) without another upload.
All six sessions retained bus 005, device 006, with one interface claim
and zero USB resets each. The kernel recorded no disconnect during the
test. These results cover small files and device readback, not Kindle
indexing or large-file performance.

| TXT | Bytes | SHA-256 |
| --- | ---: | --- |
| Hanni 01 - El faro | 206 | `4797e0675a4a20a2686388e2fc184205a1f86b351d3285df3e106968e24cf9f0` |
| Hanni 02 - La carta | 197 | `2e945485ef0d768b59bb1b97efd3ef7269d7c0cdab4664eca965258f0c16f907` |
| Hanni 03 - El jardín | 203 | `d661b308ec0813294d24770a24f9d2d74343cb525068ae427fbec528ca0c33c0` |

### Full-length text transfer

A separate local script extracted plain text in spine order from a
user-provided EPUB. The original EPUB hash was unchanged. The release
helper uploaded the 874,065-byte TXT and verified every byte. A second
session returned SAME without re-uploading. Both reported zero USB
resets and retained the same address. This tests MTP transfer size, not
native EPUB support, formatting fidelity or on-device rendering.

### Repeated interruption tests — simulated MTP

Run `python3 apps/desktop/tests/kindle.py` on Linux with a C compiler,
pkg-config and the libmtp and GLib development files. Before recovery was implemented, the 18 baseline
cases and 15 persistent scenarios passed. The production helper is linked
to a fake transport whose temporary files survive helper restarts. An
openat/ioctl trace of the suite showed no USB device opens or USB ioctls.

The 4,000,000-byte synthetic payload tests transport, not book rendering.
For both MTP errors and SIGKILL of the transfer helper, the fake reader
retained the exact prefix at 10%, 25%, 50%, 75% and 99%. Mid-write
ENOSPC at 50% also retained a prefix. No interrupted operation emitted
a verified receipt. After an address change, stale reviews failed. A
fresh review blocked reusing the partial file's name. A new name allowed
a full SHA-256-verified copy, but **the incomplete file remained**.
Unrelated content was preserved. This is not automatic recovery.

Low capacity before upload and early EOF from the caller left no object.
Lost acknowledgement after writing all bytes and a readback interruption
both allowed a fresh session to verify the complete object without a
second upload. These cases do not establish how a physical reader handles
interruption or simulate termination of the entire desktop.

### Same-name recovery — simulated MTP

The updated suite uses the libmtp data callback to interrupt transfers
after creation. For all ten percentage cuts and mid-write ENOSPC, a fresh
review and same-name retry replaced the matching prefix, verified all
4,000,000 bytes and cleared the receipt. A second interruption during
recovery also recovered. A further retry recognized the complete copy.
The unrelated object stayed unchanged.

Negative checks include a missing or expired receipt, different reader,
missing serial, changed handle, changed source with the same prefix,
empty or modified partial, insufficient space, failed readback and failed
deletion. The helper did not publish a success receipt for these failures.
MTP handles can change or be reused. Recovery requires a matching handle
and prefix but cannot distinguish an identical replacement with a reused
handle.

### Paperwhite 12 cable pull — 2026-12-15

An instrumented helper paused after supplying 3,310,580 of 6,608,030
synthetic TXT bytes to libmtp. The owner unplugged and reconnected USB.
The helper exited with status 9 and no receipt. The reader exposed no
file under the test name. A fresh same-name upload verified SHA-256
`6409cb2ffef78b2a2dcc4585b342376e4103d1491d2a589698653c5eebcc3571`.
A further retry returned SAME (11) without duplicating the book. After
removing the verified test file, a separate session confirmed its absence
and unchanged hashes for both existing AZW3 books and both thumbnails.
Replacement of retained partial objects remains simulation-only.

This reader returned an empty MTP serial and changed the documents
folder handle across connections. The helper now falls back to the Linux
USB serial matched by bus, address and product, and keys the journal by
logical folder path. The book handle still has to match. A new simulated
reconnect covers both conditions. The updated helper also verified the
complete physical copy before cleanup.

### Kindle batch workspace — Linux 0.7.0-rc.1

The Linux desktop ran under a nested Wayland session with keyboard input
and Orca. A separate test executable linked the production helper against
`apps/desktop/tests/fake_mtp.c` with disposable storage, not USB hardware.

- Ctrl K, Tab and Enter selected three TXT editions and one EPUB. Preparing
  created an AZW3 and showed names, sizes and destination conflicts. The
  first run sent a new TXT, recognized an identical copy, preserved a
  different same-name file and reported a missing cover cache separately.
- A second run interrupted the first TXT at 50%. The UI retained four
  pending entries. With a changed simulated USB address and an available
  thumbnail cache, review and retry verified the first TXT, recognized the
  complete TXT and AZW3, verified a 332 × 500 JPEG and left just the
  conflict pending. The unrelated device-only document was unchanged.
- The names-only inventory showed five documents. Verification matched
  three to catalog hashes. The conflicting file and a device-only file
  had no matching catalog hash. Orca announced the selection, review and
  cancel controls. Escape returned without deleting. Confirming removal
  on the next run removed only the disposable TXT. The managed source
  matched the original and the other four device hashes were unchanged.
- In the release candidate, Escape during the first active transfer
  allowed that item to finish. Orca announced "Stopped. 1 complete ·
  3 pending" and the next transfer did not start.
- `python3 apps/desktop/tests/kindle.py` also exercises stale tokens,
  stale handles, changed same-size content, path and case mismatches,
  reserved handles, failed reads/deletes, cover retry and final counts.

**Physical feedback (2026-12-15):** The owner reported that the manual
test of 0.7.0-rc.1 worked correctly on the Paperwhite. This was an overall
result. On follow-up, the owner explicitly confirmed correct covers and
successful removal without affecting originals or other books.

**Physical test procedure:** connect an unlocked Paperwhite in MTP
mode. Use a disposable TXT and an EPUB with a cover. Check one existing
copy and one conflicting name. Confirm the review, retry after interruption,
compare the final count and inspect the covers after disconnect. Reconnect,
verify copies, cancel removal once, then remove only the disposable TXT.
Check both the original and the other device files. The earlier physical
single-book and cable-pull checks do not validate this batch UI.
