"""Render the reviewed changelog entry for the current workspace."""
from datetime import date
from pathlib import Path
import re
import subprocess
import sys
import tomllib

VERSION = r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-(alpha|beta|rc)\.([1-9]\d*))?"


def version_key(version):
    match = re.fullmatch(VERSION, version, re.ASCII)
    if not match:
        sys.exit(f"Invalid Hanni version: {version}")
    major, minor, patch, stage, number = match.groups()
    return (int(major), int(minor), int(patch),
            ("alpha", "beta", "rc", None).index(stage), int(number or 0))


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def changes(version):
    sections = re.split(r"^## ", Path("CHANGELOG.md").read_text(), flags=re.M)
    if len(sections) < 3 or sections[1].strip() != "[Unreleased]":
        sys.exit("Move Unreleased changes into the new dated release section first.")
    heading, _, body = sections[2].partition("\n")
    prefix = f"[{version}] - "
    if not heading.startswith(prefix) or not body.strip():
        sys.exit(f"Expected a nonempty first release section: ## {prefix}YYYY-MM-DD")
    date.fromisoformat(heading.removeprefix(prefix))
    return body.strip()


def main(version):
    key = version_key(version)
    workspace = tomllib.loads(Path("Cargo.toml").read_text())["workspace"]["package"]
    if workspace["version"] != version:
        sys.exit(f"Workspace version is {workspace['version']}, not {version}.")
    if git("tag", "--list", f"v{version}"):
        sys.exit("Tag already exists. Choose a new version.")

    previous = git("describe", "--tags", "--first-parent", "--abbrev=0",
                   "--match", "v[0-9]*", "--always")
    sha = git("rev-parse", "HEAD")
    repo = "https://github.com/Suprimir/hanni"
    if previous.startswith("v"):
        if key <= version_key(previous[1:]):
            sys.exit(f"Version must follow {previous}.")
        revision = f"{previous}..HEAD"
        history = f"{repo}/compare/{previous}...{sha}"
        since = f"since {previous}"
    else:
        revision = "HEAD"
        history = f"{repo}/commits/{sha}"
        since = "since the first commit (no previous tag)"
    count = int(git("rev-list", "--no-merges", "--count", revision))
    summary = f"{count} non-merge commit{'s' if count != 1 else ''} {since}"
    print(summary, file=sys.stderr)
    template = Path(".github/RELEASE_TEMPLATE.md").read_text()
    print(template.format(
        version=version, channel="Release" if key[3] == 3 else "Pre-release",
        changes=changes(version), summary=summary, history=history,
        source=f"{repo}/tree/{sha}", readme=f"{repo}/blob/{sha}/README.md", commit=sha[:12],
        notices=f"{repo}/blob/{sha}/THIRD_PARTY.md",
        macos=f"{repo}/blob/{sha}/docs/macos.md",
    ))


if __name__ == "__main__":
    main(sys.argv[1])
