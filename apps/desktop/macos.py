"""Wrap Cargo builds in Hanni.app and, for a release, in a disk image."""

import argparse
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
import time

NAMES = ("hanni-desktop", "hanni-comic", "hanni-convert", "hanni-document", "hanni-kindle-book",
         "hanni-layout", "hanni-pdf", "hanni-print")
HELP = """Drag Hanni to Applications and open it from there.

macOS will say that it could not verify Hanni, because this alpha is not
registered with Apple. To open it:

1. Close the message with Done, not with the blue button: Move to Trash
   removes Hanni.
2. Open System Settings > Privacy & Security and scroll down to Security.
3. Press Open Anyway beside the message about Hanni, Open Anyway again in
   the next message, and type your password.

macOS only asks the first time, and again after each update.

Download Hanni only from https://github.com/Suprimir/hanni/releases
"""


def sign(path):
    if sys.platform == "darwin":
        subprocess.run(["codesign", "--force", "--sign", "-", path], check=True)


def bundle(profiles, notices=None):
    app = profiles[0] / "Hanni.app"
    shutil.rmtree(app, ignore_errors=True)
    contents = app / "Contents"
    binaries = contents / "MacOS"
    binaries.mkdir(parents=True)
    for name in NAMES:
        if len(profiles) == 1:
            shutil.copy2(profiles[0] / name, binaries / name)
        else:
            builds = [profile / name for profile in profiles]
            subprocess.run(["lipo", "-create", *builds, "-output", binaries / name], check=True)
        if name != "hanni-desktop":
            sign(binaries / name)

    resources = contents / "Resources"
    resources.mkdir()
    shutil.copy2(Path(__file__).parent / "assets" / "hanni.icns", resources)
    if notices:
        shutil.copytree(notices, resources / "licenses")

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
            # The oldest one that Rune supports with its own renderer.
            "LSMinimumSystemVersion": "13.0",
            "NSHighResolutionCapable": True,
        }, file)
    sign(app)
    return app


def disk_image(app, output):
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        subprocess.run(["ditto", app, folder / "Hanni.app"], check=True)
        (folder / "Applications").symlink_to("/Applications")
        (folder / "How to open Hanni.txt").write_text(HELP, encoding="utf-8")
        command = ["hdiutil", "create", "-volname", "Hanni", "-srcfolder", folder,
                   "-fs", "HFS+", "-format", "UDZO", "-ov", output]
        # Spotlight can keep the new volume busy for a moment.
        for wait in (5, 15, None):
            if subprocess.run(command).returncode == 0:
                return
            if wait is None:
                sys.exit("hdiutil could not create the disk image")
            time.sleep(wait)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", type=Path, nargs="+",
                        help="Cargo output directory, e.g. target/release. Several are joined "
                             "in one app for all their processors, inside the first directory")
    parser.add_argument("--notices", type=Path, help="folder of licenses to include")
    parser.add_argument("--dmg", type=Path, help="also create this disk image")
    args = parser.parse_args()
    built = bundle([profile.resolve() for profile in args.profile], args.notices)
    if args.dmg:
        disk_image(built, args.dmg)
