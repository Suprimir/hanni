"""Wrap a Cargo build in a local Hanni.app for Finder and the Dock."""

import argparse
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys


def bundle(profile):
    app = profile / "Hanni.app"
    contents = app / "Contents"
    binaries = contents / "MacOS"
    binaries.mkdir(parents=True, exist_ok=True)
    for name in ("hanni-desktop", "hanni-convert", "hanni-document", "hanni-kindle-book", "hanni-pdf"):
        shutil.copy2(profile / name, binaries / name)
        if sys.platform == "darwin" and name != "hanni-desktop":
            subprocess.run(["codesign", "--force", "--sign", "-", binaries / name], check=True)

    resources = contents / "Resources"
    resources.mkdir(exist_ok=True)
    shutil.copy2(Path(__file__).parent / "assets" / "hanni.icns", resources)

    app_id = Path(__file__).with_name("app-id").read_text(encoding="ascii").strip()
    version = subprocess.check_output([binaries / "hanni-desktop", "--version"], text=True)
    version = version.strip().removeprefix("Hanni ").split("-")[0]
    with (contents / "Info.plist").open("wb") as file:
        plistlib.dump({
            "CFBundleIdentifier": app_id,
            "CFBundleExecutable": "hanni-desktop",
            "CFBundleName": "Hanni",
            "CFBundleIconFile": "hanni",
            "CFBundleDisplayName": "Hanni",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": version,
            "CFBundleVersion": version,
            "NSHighResolutionCapable": True,
        }, file)
    if sys.platform == "darwin":
        subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", type=Path, help="Cargo output directory, e.g. target/release")
    bundle(parser.parse_args().profile.resolve())
