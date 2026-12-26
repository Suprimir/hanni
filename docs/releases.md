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

1. Make sure `main` has at least one bullet under `## [Unreleased]`.
   Open **Actions → Prepare version → Run workflow** on `main`.
2. Choose an increment. Leave the custom field empty unless selecting `custom`.
   Check **Preview only** to inspect the notes and file diff without opening a PR.

   | Choice | From `0.11.0-alpha.1` |
   | --- | --- |
   | `alpha` | `0.11.0-alpha.2` |
   | `beta` | `0.11.0-beta.1` |
   | `rc` | `0.11.0-rc.1` |
   | `stable` | `0.11.0` |
   | `patch` | `0.11.1` |
   | `minor` | `0.12.0` |
   | `major` | `1.0.0` |
   | `custom` | A higher version without `v`, e.g. `0.12.0-alpha.1` |

   Repeating the current pre-release stage increments its counter. Moving
   forward starts at 1. From a stable version, choosing a pre-release stage
   starts the next patch series. Use `custom` to start the next minor alpha.
3. Run with **Preview only** unchecked to open a PR from `chore/release-<version>`.
   The workflow updates `Cargo.toml`, both workspace packages in `Cargo.lock`,
   `README.md` and `CHANGELOG.md`. Review the UTC date, migration notes and
   known limitations. Adjust the date in the PR if publication is delayed.
4. Select **Approve workflows to run** on the bot PR when prompted. Merge
   after all required checks pass, then wait for CI on `main`. This step
   does not create a tag or a release.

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
   the Linux AppImage and tarball, Windows installer, portable ZIP and
   `SHA256SUMS`. All packages are checked against GitHub's artifact digests
   before upload. macOS is built and opened in CI, not packaged.
4. Check the verified draft ID, tag and commit in the workflow summary.
   A draft URL may contain `untagged-…`. Check the **tag field** in the
   release editor: it must be `v` followed by the exact workspace version.
   If verification fails, do not publish. Review the existing draft first.
   Open **Releases** and review the draft, target commit, compatibility notes,
   files and pre-release checkbox. Alpha, beta and RC versions are marked as
   pre-releases. Test the downloads. On Linux, put all four packages and
   `SHA256SUMS` in one directory and
   run `sha256sum -c SHA256SUMS`.
5. Check all packages against the [distribution notices](../THIRD_PARTY.md).
   Verify the shipped library versions, Qt WebEngine/Chromium attributions
   and availability of the corresponding sources, including downstream patches
   and build scripts. Supply missing notices or sources before publishing.
6. Click **Publish release** to publish the tag (for example `v0.11.0-alpha.2`)
   and files together. Confirm that the published release points to the
   verified tag and commit. Do not push a tag first. If a draft is incomplete,
   delete the unpublished draft and prepare it again. Once published, use a
   new version for corrections.
