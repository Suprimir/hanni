"""Render embedded EPUB resources through the production Qt archive handler."""
import json
import os
from pathlib import Path
import shlex
import struct
import subprocess
from tempfile import TemporaryDirectory

files = {
    "text/book.xhtml": b'''<html xmlns="http://www.w3.org/1999/xhtml">
    <head><title>Original</title>
    <link rel="stylesheet" href="../styles/main.css"/>
    <script>document.title='Unexpected'</script></head>
    <body><section><p style="font-weight:700">Test</p>
    <img src="../art/figure%201.svg"/>
    <img src="https://example.invalid/external.svg"/>
    <img src="file:///etc/hostname"/></section></body></html>''',
    "styles/main.css": b'''@import "base.css";
    @font-face {font-family: Embedded; src:url("../fonts/sample.ttf")}
    @media screen {section {display:grid} p {font-family:Embedded; font-style:italic}}
    p::before{content:"A"}''',
    "styles/base.css": b'p {color:#112233; text-indent:23px}',
    "art/figure 1.svg": b'<svg xmlns="http://www.w3.org/2000/svg" width="19" height="15"/>',
    "fonts/sample.ttf": Path(subprocess.check_output(
        ["fc-match", "-f", "%{file}", "DejaVu Serif"], text=True)).read_bytes(),
}


def frame(data):
    return struct.pack(">I", len(data)) + data


header = {"count": len(files), "sections": [["text/book.xhtml", "", "Fixture"]]}
payload = frame(json.dumps(header).encode()) + b"".join(
    frame(name.encode()) + frame(data) for name, data in files.items())
with TemporaryDirectory() as tmp:
    binary = str(Path(tmp) / "styles")
    flags = subprocess.check_output(
        ["pkg-config", "--cflags", "--libs", "Qt6WebEngineWidgets"], text=True)
    subprocess.run(["c++", "-std=c++20", "-fPIC", "-Wall", "-Wextra", "-Werror",
                    str(Path(__file__).with_suffix(".cpp")), "-o", binary,
                    *shlex.split(flags)], check=True)
    subprocess.run([binary], input=payload, check=True, timeout=25,
                   env=dict(os.environ, QT_QPA_PLATFORM="offscreen",
                            QTWEBENGINE_CHROMIUM_FLAGS="--disable-gpu"))