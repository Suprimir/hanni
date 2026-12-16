"""Exercise every advertised destination for each supplied source in a fresh library."""

import argparse
import hashlib
import json
import sqlite3
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory


def verify(executable, sources, library):
    def cli(*args):
        result = subprocess.run(
            [executable, "--library", library, "--json", *args],
            capture_output=True, text=True, timeout=300, check=False,
        )
        if result.returncode:
            raise RuntimeError(f"{args}: {result.stderr}")
        return json.loads(result.stdout)

    routes = 0
    expected = {}
    for source in sources:
        with source.open("rb") as stream:
            original = hashlib.file_digest(stream, "sha256").hexdigest()
        book = cli("import", source)
        if not book["added"]:
            raise ValueError(f"Duplicate input: {source}")
        key = book["id"]
        asset, = cli("assets", key)
        expected[asset["id"]] = original
        kind = asset["format"]
        targets = cli("routes", kind)
        assert targets and len(set(targets)) == len(targets)
        for target in targets:
            report = cli("convert", key, "--target", target)
            result = cli("assets", key)[-1]
            assert result["id"] == report["asset"] and not result["original"]
            assert result["format"] == target
            assert result["size"] == report["after"]["size"] > 0
            assert result["info"]["source_sha256"] == original
            routes += 1
        print(f"{kind}: {len(targets)} routes")
    with sqlite3.connect(library / "library.db") as db:
        assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
        assert not db.execute("PRAGMA foreign_key_check").fetchall()
        files = db.execute(
            "SELECT a.id,b.folder,a.filename,a.sha256 FROM asset a JOIN book b ON b.id=a.book_id"
        ).fetchall()
        assert len(files) == routes + len(sources)
        for key, folder, filename, digest in files:
            with (library / "books" / folder / filename).open("rb") as stream:
                assert hashlib.file_digest(stream, "sha256").hexdigest() == digest
            if key in expected:
                assert expected.pop(key) == digest
        assert not expected
    print(f"{routes} conversions, {len(files)} files verified, SQLite OK")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("sources", type=Path, nargs="+")
    args = parser.parse_args()
    with TemporaryDirectory() as folder:
        verify(args.executable.resolve(), args.sources, Path(folder))