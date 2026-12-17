"""Prepare a Hanni version change in a disposable checkout."""
from datetime import datetime, timezone
from pathlib import Path
import re
import sys
import tomllib

from release import version_key


def next_version(current, increment, custom=""):
    major, minor, patch, stage, number = version_key(current)
    if increment == "custom":
        target = custom.strip()
    elif custom.strip():
        sys.exit("Select custom to supply a version, or clear the custom version field.")
    elif increment == "major":
        target = f"{major + 1}.0.0"
    elif increment == "minor":
        target = f"{major}.{minor + 1}.0"
    elif increment == "patch":
        target = f"{major}.{minor}.{patch + 1}"
    elif increment == "stable":
        target = f"{major}.{minor}.{patch}"
    else:
        stages = ("alpha", "beta", "rc")
        if increment not in stages:
            sys.exit("Unknown version increment.")
        if stage == len(stages):
            patch += 1
        sequence = number + 1 if stage == stages.index(increment) else 1
        target = f"{major}.{minor}.{patch}-{increment}.{sequence}"

    if version_key(target) <= version_key(current):
        sys.exit(f"Choose a version higher than {current}. Use custom for a new series.")
    return target


def replace_once(text, old, new, filename):
    if text.count(old) != 1:
        sys.exit(f"Expected exactly one {old!r} in {filename}. Check version metadata.")
    return text.replace(old, new)


def prepare(increment, custom):
    files = {name: Path(name).read_text() for name in (
        "Cargo.toml", "Cargo.lock", "README.md", "CHANGELOG.md"
    )}
    current = tomllib.loads(files["Cargo.toml"])["workspace"]["package"]["version"]
    target = next_version(current, increment, custom)
    for filename, prefix in (
        ("Cargo.toml", "[workspace.package]"),
        ("Cargo.lock", 'name = "hanni-core"'),
        ("Cargo.lock", 'name = "hanni-desktop"'),
    ):
        files[filename] = replace_once(
            files[filename], f'{prefix}\nversion = "{current}"',
            f'{prefix}\nversion = "{target}"', filename,
        )
    files["README.md"] = replace_once(
        files["README.md"], f"**{current}**", f"**{target}**", "README.md"
    )

    changelog = files["CHANGELOG.md"]
    sections = re.split(r"^## ", changelog, flags=re.M)
    if len(sections) < 3 or not sections[1].startswith("[Unreleased]\n"):
        sys.exit("Expected ## [Unreleased] above the previous version.")
    if not re.search(r"^[-*] \S", sections[1], re.M):
        sys.exit("Add release notes under ## [Unreleased] before preparing a version.")
    if f"## [{target}]" in changelog:
        sys.exit(f"Changelog already contains {target}.")
    today = datetime.now(timezone.utc).date()
    files["CHANGELOG.md"] = replace_once(
        changelog, "## [Unreleased]\n",
        f"## [Unreleased]\n\n## [{target}] - {today}\n", "CHANGELOG.md",
    )
    for name, text in files.items():
        Path(name).write_text(text)
    return target


if __name__ == "__main__":
    print(prepare(*sys.argv[1:]))
