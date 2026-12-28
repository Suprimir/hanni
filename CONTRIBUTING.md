# Contributing to Hanni

Start with the [product vision](README.md#product-vision). Tell us what you were trying
to do and where you got stuck. You can contribute without writing code.

Use English for repository content, issues, pull requests, and commits.
Our [code of conduct](CODE_OF_CONDUCT.md) explains how to take part in
discussions and report incidents privately.

## Reporting a problem

For suspected vulnerabilities, follow the [private reporting instructions](SECURITY.md)
before sharing any details publicly.

For other bugs, describe your platform, version, steps to reproduce, expected
result, and actual result. For conversions, include the input and output formats
and the target reader. Use synthetic or freely distributable examples.
Remove personal paths from screenshots. Logs are optional. Share only the
relevant excerpt after checking it for [private information](PRIVACY.md).

## Requesting a feature

Describe the task, what gets in the way, and what a good outcome would look
like. Include any workarounds you have tried. A concrete example is enough.

## Development workflow

1. Start from an up-to-date `main` and create a [topic branch](#branch-names).
2. Keep each change focused. For decisions that are expensive to reverse,
   explain the alternatives and trade-offs in the pull request.
3. Follow the [coding style](CODE_STYLE.md) and cover relevant behavior with tests.
4. Document the change and [update the changelog](#maintaining-the-changelog)
   if it affects users. Stage only the intended files with `git add <path>`.
5. Inspect `git diff --cached` and run `git diff --cached --check`.
6. Follow the [commit guidelines](#commit-guidelines) and open a
   [pull request](#pull-requests-and-review) against `main`.

### Branch names

Use short-lived branches based on `main`. Follow `type/short-description`
with lowercase English words separated by hyphens:

```sh
git switch -c feat/library-search
```

## Commit guidelines

Follow [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/).
Write in English. Use the imperative mood without a trailing period and aim
for a first line of 72 characters or fewer.

```text
type(scope): summary

Why this change matters and any relevant consequences.
```

The scope and body are optional. Prefer short, consistent scopes such as
`library`, `conversion`, or `reader`. Each commit should stand on its own.

| Type | Use for |
| --- | --- |
| `feat` | New functionality |
| `fix` | Bug fixes |
| `docs` | Documentation |
| `style` | Formatting without behavior changes |
| `refactor` | Internal changes without behavior changes |
| `perf` | Performance improvements |
| `test` | Tests |
| `build` | Build system and dependencies |
| `ci` | Continuous integration |
| `chore` | Repository maintenance |

### Examples

```text
chore: initialize the repository and contribution guidelines
feat(library): support searching by author
fix(conversion): preserve the original on cancellation
docs: explain how to prepare a book for an e-reader
```

For breaking changes, add `!` before the colon and explain migration in the
commit footer:

```text
feat(library)!: change the catalog export format

BREAKING CHANGE: New catalogs require version 2 of the importer.
```

To use the optional commit template, run `git config --local commit.template .gitmessage`
from the repository root.

## Pull requests and review

- The problem, the proposed solution, and steps to verify it.
- Tests performed and any known limitations.
- For visual changes, a screenshot and the results of keyboard-only navigation.
- For conversions, how you checked the output and preserved the original.

## GitHub Actions

| Workflow | What it does | When it runs |
| --- | --- | --- |
| [CI](.github/workflows/ci.yml) | Checks and tests on Linux, Windows and macOS. Drafts the release of a new version | PRs and pushes to `main` |
| [Packages](.github/workflows/packages.yml) | Builds and tests the AppImage, the Windows installer and ZIP, and the macOS disk image | Called by CI on `main`, and in PRs that change how they are made or prepare a version. By hand on any branch |
| [Prepare version](.github/workflows/version.yml) | Opens the PR of a new version | By hand |

CI has one job for each system:

- **Linux** checks formatting, licenses, examples and Clippy, runs the workspace tests
  and exercises the EPUB layout and simulated Kindle transfers.
- **Windows** builds the [portable bundle](docs/windows.md) and tests the core,
  catalog, conversion, export, library view, organizer, PDF and book writers.
- **macOS** builds the app, tests the core, comics, PDFs and book writers, and opens the main screens.
  This does not validate VoiceOver.

**CI passed** gathers their results and is the only check required to merge into
`main`. It includes the packages when CI builds them.

Changes that only touch documentation skip these jobs: Markdown in the repository
root, `docs/` and `reports/`, images in `docs/images/`, the desktop asset README and
the PR template.

Builds start from a cache that only `main` saves. After each push, **Remove old
caches** deletes the replaced ones and any left by PRs, since GitHub keeps 10 GB.
Without a cache, the macOS disk image takes about 30 minutes instead of 4.

To try the packages of a branch, open **Actions → Packages → Run workflow** and
select it. The files stay for seven days. Extract the entire Windows ZIP before
starting Hanni. No package includes OCR models or WordNet.

Once a month, [Dependabot](.github/dependabot.yml) opens one PR with the new versions
of the actions that these workflows use. Review it like any other; it builds the packages
too. A maintainer decides when to merge it.

## Local checks

Use stable Rust with rustfmt and Clippy. The initial headless workspace was
tested with Rust 1.99.1 on Linux. From the repository root, run:

```sh
cargo fmt --all -- --check
cargo build --workspace --examples --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo tree --locked -p hanni-core
```

Keep the core free of UI and parser dependencies. For documentation changes,
check relative links, examples, and whitespace.

## Versioning and releases

Hanni follows [Semantic Versioning 2.0.0](https://semver.org/) and
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Version numbers
identify published software, not milestones in repository setup.

### Choosing a version

Start development releases at `0.1.0`. During `0.y.z`, increment the minor
number for new features or incompatible changes and the patch number for
compatible fixes. Document migration steps even during early development.
Prereleases use suffixes such as `0.1.0-alpha.1`, `0.1.0-beta.1`, or `0.1.0-rc.1`.

Before `1.0.0`, document the public compatibility contract, including supported
library and export formats and any public command-line or extension interfaces.
After that, use `MAJOR.MINOR.PATCH`:

| Change | Example from 1.2.3 | Typical commit |
| --- | --- | --- |
| Break a documented compatibility guarantee | `2.0.0` | `feat!` or `BREAKING CHANGE:` |
| Add compatible functionality or deprecate a public interface | `1.3.0` | `feat` |
| Fix a bug without breaking compatibility | `1.2.4` | `fix` |

Choose the highest required increment across all changes. Review the actual
impact rather than relying on commit types alone. Documentation and maintenance
work do not require a software release by themselves.

### Maintaining the changelog

Summarize notable changes under `Unreleased` in the [changelog](CHANGELOG.md).
Write for readers, not as a list of commits. Use only the sections that apply:
`Added`, `Changed`, `Deprecated`, `Removed`, `Fixed`, and `Security`.
Coordinate sensitive disclosures according to the [security policy](SECURITY.md).

### Publishing a release

Release timing is a maintainer decision. Review the [release checklist](docs/releases.md)
and use **Actions → Prepare version** to open a version PR.
After the merge, CI on `main` drafts the release with its packages and the
[notes template](.github/RELEASE_TEMPLATE.md).
Only a maintainer publishes the draft. Never move a published tag or replace its assets.

## Contribution license

By contributing, you agree to license your work under the same terms as Hanni:
[GNU GPL version 3 or later](LICENSE) (`GPL-3.0-or-later`). For third-party
material, identify the source and license, preserve attribution notices, and
verify license compatibility.
