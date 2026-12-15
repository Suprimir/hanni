# Coding style

This guide sets the baseline for Hanni across languages. Use it when writing
code and reviewing changes. The [contribution guide](CONTRIBUTING.md) covers
the pull request workflow.

## 1. General principles

Choose the simplest design that solves the current problem. Prefer readable
control flow over clever shortcuts. Share logic when it represents the same
rule, not just because two pieces of code look similar. Add abstractions when
a concrete use case justifies them.

When reviewing a change, start with correctness, data safety, and clarity.
Explain the impact of a requested change and distinguish required fixes from
personal preferences.

## 2. Formatting

[EditorConfig](.editorconfig) defines the defaults for editors.
[Git attributes](.gitattributes) control line endings on checkout.

- Save text as UTF-8 with a final newline and no trailing whitespace.
- Use LF except for `.bat` and `.cmd` files, which use CRLF in the working tree.
- Indent with four spaces by default and two for Markdown, YAML, and JSON.
- Use literal tabs for recipes in `Makefile`, `makefile`, `GNUmakefile`, and `*.mk`.

Keep unrelated reformatting out of functional changes.

## 3. Naming conventions

Use English for identifiers, filenames, comments, and documentation. Follow
the language's casing conventions. Choose names that describe the domain:
a `Book` represents a work, while a `BookFile` represents one file. Converting
a book can add a file without creating a second library entry.

Use verbs for actions and predicates for booleans. In a language that uses
camelCase, prefer `convertBook` to `process` and `isCompatible` to `flag`.
Use familiar abbreviations such as EPUB and PDF consistently.

## 4. Code organization

Group code that changes for the same reason. Keep format compatibility rules
independent of the UI, storage, and conversion tools. A test should be able to
ask whether a device supports a format without opening a window or a file.

Keep public interfaces small and make dependencies between modules explicit.

## 5. Functions and responsibilities

Give each function a clear purpose. Make inputs, outputs, and side effects
apparent to callers. For example, checking whether conversion is needed
should never create an output file. Separate the decision from the operation.

Split a function when its responsibilities become hard to follow, rather
than enforcing a fixed line count or parameter limit.

## 6. Comments and documentation

Document public interfaces, including units, ownership, side effects, failure
cases, and cancellation behavior where relevant. Explain why a constraint
exists or why a workaround is necessary. Avoid restating the code.

Update documentation with behavior changes. Remove obsolete code rather
than leaving commented-out implementations in the source.

## 7. Error handling

Distinguish cancellation, recoverable errors, and failures that make it
unsafe to continue. Stop before risking data loss. Handle errors where the
caller can act on them; otherwise propagate them with useful context.

Never silently discard an error. Use the language's normal mechanisms for
expected outcomes. Keep technical details in local diagnostics and give
users an actionable message, such as “The destination is full. Choose
another folder.” Do not expose raw errors in public reports.

## 8. Dependency management

Prefer the standard library when it meets the requirements. Before adding a
dependency, explain what it provides and assess maintenance, security, license
compatibility with [GPL-3.0-or-later](LICENSE), supported platforms, and impact
on startup time and package size. Consider transitive dependencies as well.

Use the ecosystem's reproducible installation mechanism and keep dependency
updates separate from unrelated changes.

## 9. Security and privacy

Follow the [privacy policy](PRIVACY.md). Support offline library use. Opening
a document must not automatically fetch external resources. Isolate conversion
processes, limit resource use, and grant only the permissions they need.
Verify the authenticity and integrity of updates before installation.

Do not collect usage statistics, integrate telemetry services, or send
automatic crash reports. Keep logs on the device. Using Hanni must require
neither a diagnostics server nor a GitHub account.

### Planned “Report a problem” workflow

1. Generate a local summary on request using only approved fields: Hanni
   version, platform, operation, and error code. Never attach files or full logs.
2. Exclude paths, usernames, credentials, book titles and contents, searches,
   and reading history. Avoid raw error messages.
3. Let the user edit, copy, discard, or skip the summary.
4. Open GitHub only on request. Keep diagnostics out of URLs and API calls.
   Let the user choose what to paste and publish. Explain that issues are
   public and offer the [private channel](SECURITY.md) for vulnerabilities.

Before contacting external services, such as a cover search provider,
explain what information will leave the device.

## 10. File and data handling

Treat imported documents and their metadata as untrusted.

- Preserve the original. Never silently overwrite an existing destination.
- Write to a temporary file, validate the result, then move it into place.
  Use an atomic operation where supported and check for destination conflicts
  at the point of writing.
- Clean up temporary files on failure or cancellation. Never delete files
  the operation did not create.

## 11. User interface and accessibility

Apply the [accessibility criteria](README.md#accessibility-and-usability)
to every step. Keep advanced controls discoverable and return focus to a
useful control after a dialog closes.

Use short transitions to help people follow changes in selection, layout,
and panel visibility. Respond to input immediately and let new input
interrupt a transition. Respect reduced-motion preferences and keep focus
and state changes clear when animations are disabled.

## 12. Internationalization

Keep user-facing text separate from application logic. Use complete messages
with named placeholders and locale-aware pluralization instead of joining
translated fragments. Format dates, numbers, and sizes for the user's locale.
Allow labels to grow and preserve the original spelling of book metadata.

## 13. Performance

Keep file I/O, conversion, and large library scans off the UI thread.
Bound concurrent work and memory use. Stream large files when practical.
Provide progress and cancellation for long operations where possible.

Measure before optimizing. For performance changes, report the dataset,
environment, and before-and-after results. Include large libraries when
evaluating search or import performance.

## 14. Testing

Name tests after observable behavior. Keep them independent and reproducible.
Use synthetic or redistributable fixtures and temporary directories, never a
personal library. Unit tests should run offline.

- Unit-test decisions such as whether a file can be copied without conversion.
- Test file and converter integration with valid and malformed input, name
  collisions, cancellation, and interrupted writes. Verify that originals
  remain intact and incomplete copies are not published.
- Add a regression test for a bug when practical. Check that it fails before
  the fix and passes afterward.

### Verifying privacy

Trigger an error with a synthetic library. Confirm that the error, preview,
and copy actions generate no diagnostic traffic. Check that the summary
excludes private data, the GitHub link contains no diagnostics, and cancelling
leaves no pending upload.

## 15. Language-specific guidelines

Use Rust for the desktop application. Follow the
[Rust Style Guide](https://doc.rust-lang.org/style-guide/) and use rustfmt.
Keep Rune types and Rune Kit components in the UI layer so library logic
can be tested without a window.

When introducing a language, adopt its official style guide and formatter
where available. Document the selected tools, versions, commands, and any
exceptions here or in a linked language guide. Align `.editorconfig` with
those choices. For language-specific formatting, the project's configured
formatter takes precedence over the general defaults above.

## 16. Automated quality checks

Before committing, inspect `git diff --cached` and run `git diff --cached --check`
to catch whitespace errors. For documentation, verify relative links and examples.
EditorConfig applies defaults in compatible editors; it does not enforce them
in Git.

When adding the Cargo workspace, document
commands for formatting checks, linting, static analysis, and tests in
[CONTRIBUTING.md](CONTRIBUTING.md). Run the same checks locally and in CI.
Keep formatting checks read-only in CI and explain any narrow suppressions.
