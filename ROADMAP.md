# Hanni roadmap

**Planning only.** The [product vision](README.md#product-vision) sets the
commitments: preserve originals, work offline without telemetry and make the
whole workflow accessible. The milestones, managed storage, formats and
pilot device below are proposals. The platform and stack remain open.
See the [research and evidence](reports/Hanni%20product%20roadmap.md).

**Proposed MVP: M0–M3.** Add one unprotected EPUB or PDF, find it again,
choose a destination and verify an unchanged copy. A folder is a valid
destination. Claim reader support only for a tested model and route.

## M0 — Choose the first target (no dependencies)

- [ ] Check which physical reader is available. Prefer a configured Kobo
  Clara BW over mounted USB if available. Otherwise check the available
  model's documented USB formats. With no suitable hardware, select a local
  folder and mark device validation pending.
- [ ] Pick one host OS and screen reader. Compare candidate UI toolkits
  with an accessible file chooser, progress message and retry dialog.
  Record the choice and trade-offs in the implementation pull request.
- [ ] Create synthetic EPUB 2, EPUB 3 and PDF samples with SHA-256 hashes,
  plus duplicate, same-title, missing-metadata and unsupported inputs.
  Prepare a read-only destination and a conflicting filename.

**Exit:** Record one target, route, host and assistive setup, a fixture
manifest with expected outcomes and a keyboard and screen reader walkthrough
of the chooser and retry dialog. Record hardware gaps explicitly.

## M1 — Add and find a book (requires M0)

- [ ] Preview source, library path and space needed. Copy safely into a
  local library. Separate stable book IDs from file paths and hashes.
- [ ] Show cover, title and author with text fallbacks. Allow local edits,
  title and author search, opening in an external reader and locating files.
- [ ] Offer to skip exact duplicates. Keep distinct editions separate.
  Document backup and restore of the catalog and files together.

**Exit:** After restart with the source moved, find and open each supported
sample offline. Restore into an empty location and verify all hashes and
edits. Skipping a duplicate adds zero records; two distinct same-title
files remain available. Interrupted import leaves no broken entry.

## M2 — Prepare a safe copy (requires M1)

- [ ] Show destination, format, reason and editable filename. Prefer a
  compatible existing file; offer another destination for a mismatch.
  Explain protected, unknown or unsupported inputs without modifying them.
- [ ] Stage and verify the copy, recheck conflicts at publication and offer
  a new name. Provide progress, cancel and retry. Distinguish **Copied**
  from reader import; show eject and verification steps for mounted readers.

**Exit:** All valid exports match source hashes. Exercise cancellation,
name collision, permission denial, full storage and interrupted writes.
Require zero overwritten files or partial final copies. After recovery,
retry successfully without reimporting. Clean up owned temporary files
when the destination is available again.

## M3 — Validate the MVP (requires M2)

- [ ] Ask a newcomer to prepare a book without button hints, identify the
  original and exported copy, and recover from an incompatible file and
  a read-only folder. Record completions, prompts and mistakes per task.
- [ ] Repeat keyboard-only and with the selected screen reader. Check
  visible focus, labels, focus return and announced non-color status.
- [ ] Block and monitor outbound traffic, including child processes.
  Inspect local diagnostics against the [privacy policy](PRIVACY.md).
- [ ] For a device claim, record OS, model, firmware and route. Verify
  each claimed sample on hardware offline: hash, eject, import, open and
  reopen after restart. Without hardware, publish folder-only scope.

**Exit:** Demonstrate each task without coaching in each interaction mode,
with zero lost originals, network attempts, queued uploads or private book
data in diagnostics. Record failures and retest fixes. Require every claimed
device case to pass; folder results never count as hardware results.

## M4 — Test one conversion (optional, requires M3)

- [ ] Collect a concrete unmet reading need. For prose navigation, compare
  native UTF-8 TXT with EPUB 3 on hardware. Preview changes, allow overrides
  and retain source hash, settings and converter version.

**Exit:** Proceed only if readers demonstrate a benefit over direct copy.
Require unchanged sources, matching normalized paragraphs, zero EPUBCheck
errors, reviewed warnings and Ace findings, and successful manual navigation,
speech and resizing checks. Otherwise keep direct copy.

## Deferred work and releases

Defer PDF reflow, OCR, bulk and watched imports, online metadata, sync,
Kindle delivery, built-in reading, annotations, plugins and servers until
a validated need justifies them. DRM removal is out of scope.

Milestone IDs are not versions. Follow the [release policy](CONTRIBUTING.md#versioning-and-releases):
start development releases at `0.1.0`; during `0.y.z`, use minor bumps for
features or incompatible changes and patches for compatible fixes. Document
migrations and the compatibility contract before `1.0.0`.
