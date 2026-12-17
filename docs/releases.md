# Preparing a Hanni release

A green `main` build is available for testing. It does not publish a release.
Decide when the changes are useful enough to ship. The commit count is
informational; a single important fix can justify a release.

## 1. Collect changes

For each user-facing PR, update `CHANGELOG.md` under `Unreleased`. Describe the
effect on readers and any required action. Omit empty sections. For example:

```markdown
## [Unreleased]

### Added
- Describe the new capability and where to find it.

### Changed
- State the impact on existing libraries and any migration steps.

### Deprecated
- Name the replacement and when to switch.

### Removed
- Describe what stopped working and the alternative.

### Fixed
- Describe the symptom and who was affected.

### Security
- Link the published advisory when appropriate.
```

To review the candidate on an up-to-date `main`:

```sh
git fetch origin --tags
previous=$(git describe --tags --first-parent --abbrev=0 --match 'v[0-9]*' 2>/dev/null || true)
git log --no-merges --oneline "${previous:+$previous..}HEAD"
git rev-list --no-merges --count "${previous:+$previous..}HEAD"
```

Before the first tag, the history covers the whole repository. For the first
public release, include an overview of the existing features in the notes.

## 2. Merge a version PR

Use `0.11.0-alpha.2` for another alpha of `0.11.0`, `0.11.0-beta.1` when the
feature set settles, `0.11.0-rc.1` for a release candidate and `0.11.0` for
the final version. These are examples, not scheduled releases. Use the
[version policy](../CONTRIBUTING.md#choosing-a-version) when the scope changes.

1. Create a branch such as `chore/release-0-11-0-alpha-2`. Update
   `workspace.package.version` in `Cargo.toml`, both workspace packages in
   `Cargo.lock` and the version in `README.md`.
2. Leave `## [Unreleased]` empty. Immediately below it, add a heading like
   `## [0.11.0-alpha.2] - YYYY-MM-DD` with the actual date and the reviewed
   entries. Include migration risks and known limitations.
3. Preview with `python3 .github/scripts/release.py 0.11.0-alpha.2` (Python
   3.11+). Merge the PR and wait for all three jobs on `main` to pass.

## 3. Verify, draft and publish

1. Open **Actions → Prepare release → Run workflow**, select `main`, enter the
   exact version **without** `v` and leave the draft box unchecked for a preview.
   The summary shows the [rendered template](../.github/RELEASE_TEMPLATE.md),
   non-merge commit count, history link and checksums.
2. The workflow reuses the successful **CI and builds** push run for that exact
   commit. If the push changed only documentation, it skipped compilation.
   Select **Re-run all jobs** on the original `main` push run to build that SHA.
   Use the same procedure for artifacts that expired after seven days.
   A different commit or a separate manual test build cannot substitute.
3. Run again with **Create an unpublished GitHub release** checked. This stages
   the Linux tarball, Windows ZIP and `SHA256SUMS`. Both packages are checked
   against GitHub's artifact digests before upload. macOS is build-tested only.
4. Open **Releases** and review the draft, target commit, compatibility notes,
   files and pre-release checkbox. Alpha, beta and RC versions are marked as
   pre-releases. Test the downloads. On Linux, put the three files together and
   run `sha256sum -c SHA256SUMS`.
5. Click **Publish release** to publish the tag (for example `v0.11.0-alpha.2`)
   and files together. Do not push a tag first. If a draft is incomplete,
   delete the unpublished draft and prepare it again. Once published, use a
   new version for corrections.
