"""Stage Windows Qt helpers from an MSYS2 UCRT64 tree beside the Rust executables."""

import argparse
from pathlib import Path
import re
import shutil
import subprocess


def build(prefix, out, compiler):
    src = Path(__file__).resolve().parent / "src"
    include = prefix / "include"
    qt = include / "qt6"
    flags = [
        "-std=c++20", "-O1", "-DNOMINMAX", "-D_WIN32_WINNT=0x0A00",
        f"-I{include / 'poppler' / 'qt6'}", f"-I{include / 'poppler'}", f"-I{qt}",
        *(f"-I{qt / ('Qt' + module)}" for module in (
            "Core", "Gui", "Network", "Widgets", "WebEngineCore",
            "WebEngineWidgets", "PrintSupport",
        )),
    ]
    for source, name, libraries in [
        ("publisher", "layout", ["Qt6WebEngineWidgets", "Qt6WebEngineCore", "Qt6Widgets", "Qt6Network"]),
        ("pdf", "pdf", ["poppler-qt6"]),
        ("comic", "comic", ["archive"]),
        ("print", "print", []),
    ]:
        subprocess.run([
            compiler, *flags, src / f"{source}.cpp", "-o", out / f"hanni-{name}.exe",
            f"-L{prefix / 'lib'}", *(f"-l{lib}" for lib in libraries), "-lQt6Gui", "-lQt6Core",
        ], check=True)


def stage(prefix, out):
    qt = prefix / "share" / "qt6"
    shutil.copy2(qt / "bin" / "QtWebEngineProcess.exe", out)
    (out / "qt.conf").write_text(
        "[Paths]\nPrefix=.\nPlugins=plugins\nLibraryExecutables=.\n"
        "Data=.\nTranslations=translations\n", encoding="ascii",
    )
    for folder in ("resources", "translations/qtwebengine_locales", "plugins/platforms", "plugins/imageformats"):
        shutil.copytree(qt / folder, out / folder, dirs_exist_ok=True)

    # Follow PE imports including transitive dependencies of Poppler, image
    # codecs and libarchive. Never copy system DLLs from the Windows directory.
    available = {p.name.lower(): p for p in (prefix / "bin").glob("*.dll")}
    todo = list(out.glob("*.exe")) + list((out / "plugins").rglob("*.dll"))
    copied = set()
    while todo:
        image = todo.pop()
        imports = subprocess.check_output(["objdump", "-p", image], text=True, errors="replace")
        for name in re.findall(r"DLL Name: (\S+)", imports):
            dll = available.get(name.lower())
            if dll and dll not in copied:
                copied.add(dll)
                shutil.copy2(dll, out)
                todo.append(dll)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("prefix", type=Path, help="MSYS2 ucrt64 directory")
    parser.add_argument("out", type=Path, help="fresh staging directory with Hanni binaries")
    parser.add_argument("--compiler", default="g++")
    parser.add_argument("--stage-only", action="store_true", help="use prebuilt C++ helpers")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    if not args.stage_only:
        build(args.prefix.resolve(), args.out.resolve(), args.compiler)
    stage(args.prefix.resolve(), args.out.resolve())
