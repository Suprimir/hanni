"""Collect dependency notices for desktop targets without shipping local paths.

Usage: notices.py TARGET... OUTPUT_DIR
"""
import json
from pathlib import Path
import shutil
import subprocess
import sys
from zipfile import ZIP_DEFLATED, ZipFile


def collect(targets, out):
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1",
        *(f"--filter-platform={target}" for target in targets),
    ]))
    packages = sorted(metadata["packages"], key=lambda p: (p["name"], p["version"]))
    rune = next(p for p in packages if p["name"] == "rune")
    root = Path(rune["manifest_path"]).parents[2]
    revision = rune["source"].split("#")[-1]
    index = ["Package\tVersion\tLicense expression\tSource"]
    shutil.copyfile("THIRD_PARTY.md", out / "THIRD_PARTY.md")
    # Some published crates use the Unix epoch for reproducible timestamps.
    with ZipFile(out / "rust-notices.zip", "w", ZIP_DEFLATED, strict_timestamps=False) as archive:
        for name in ("LICENSE", "THIRD_PARTY_NOTICES.md", "crates/rune/assets/Inter-LICENSE.txt",
                     "crates/rune/assets/IBMPlexMono-LICENSE.txt"):
            archive.write(root / name, f"rune/{name}")

        for package in packages:
            if package["source"] is None:
                continue  # Hanni's own workspace packages.
            name, version = package["name"], package["version"]
            folder = Path(package["manifest_path"]).parent
            if package["source"] == rune["source"]:
                source = f"https://github.com/anomalyco/rune/tree/{revision}/{folder.relative_to(root).as_posix()}"
            elif package["source"].startswith("registry+https://github.com/rust-lang/crates.io-index"):
                source = f"https://crates.io/crates/{name}/{version}"
            elif package["source"].startswith("git+https://github.com/Suprimir/minji?"):
                source = f"https://github.com/Suprimir/minji/tree/{package['source'].split('#')[-1]}"
            else:
                raise ValueError(f"Review the new dependency source for {name}")
            license_id = package["license"]
            index.append(f"{name}\t{version}\t{license_id}\t{source}")
            texts = [p for p in sorted(folder.iterdir()) if p.is_file() and
                     p.name.lower().startswith(("license", "licence", "copying", "notice", "unlicense", "copyright"))]
            if not texts:
                own = Path(f"licenses/{name}-{version}.txt")
                if own.is_file():
                    texts = [own]
                elif package["repository"] == "https://github.com/madsmtm/objc2":
                    texts = [Path("licenses/objc2.txt")]
                elif license_id in ("Apache-2.0", "MIT OR Apache-2.0", "MIT OR Apache-2.0 OR MPL-2.0"):
                    # Some published crates omit their repository's license file.
                    texts = [Path("licenses/Apache-2.0.txt")]
                elif license_id == "MPL-2.0":
                    texts = [Path("licenses/MPL-2.0.txt")]
                elif package["source"] == rune["source"] and license_id == "MIT":
                    continue  # Covered by rune/LICENSE above.
                else:
                    raise ValueError(f"Missing license text for {name} {version}")
            # Fonts and tables inside a crate can have their own license.
            texts += sorted(p for p in folder.glob("assets/*") if "license" in p.name.lower())
            for path in texts:
                archive.write(path, f"{name}-{version}/{path.relative_to(folder) if path.is_relative_to(folder) else path.name}")
        archive.writestr("packages.tsv", "\n".join(index) + "\n")
    print(f"Collected notices for {len(index) - 1} dependencies on {', '.join(targets)}")


if __name__ == "__main__":
    collect(sys.argv[1:-1], Path(sys.argv[-1]))
