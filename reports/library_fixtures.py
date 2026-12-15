"""Generate deterministic, public-domain test inputs for the offline library workflow."""
import hashlib
import json
import sys
from pathlib import Path
from zipfile import ZipFile, ZipInfo

CONTAINER = """<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
<rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"""


def edition(version, title, number):
    meta = f"<dc:title>{title}</dc:title><dc:creator>Ana López</dc:creator>" if title else ""
    uid = f"urn:example:hanni:{number}"
    if version == 3:
        meta += '<meta property="dcterms:modified">2026-01-01T00:00:00Z</meta>'
        nav = 'href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"'
        toc = ""
    else:
        nav = 'href="toc.ncx" media-type="application/x-dtbncx+xml"'
        toc = ' toc="nav"'
    with ZipFile(out / f"{number}.epub", "x") as z:
        def add(name, data):
            z.writestr(ZipInfo(name), data.encode("utf-8"))
        add("mimetype", "application/epub+zip")
        add("META-INF/container.xml", CONTAINER)
        add("package.opf", f"""<package xmlns="http://www.idpf.org/2007/opf" version="{version}.0" unique-identifier="id">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">{uid}</dc:identifier>
<dc:language>en</dc:language>{meta}<dc:date>2026-01-01</dc:date></metadata>
<manifest><item id="chapter" href="text.xhtml" media-type="application/xhtml+xml"/>
<item id="nav" {nav}/></manifest><spine{toc}><itemref idref="chapter"/></spine></package>""")
        add("text.xhtml", f"""<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Chapter</title></head>
<body><h1>Offline reading</h1><p>Hanni sample {number}.</p></body></html>""")
        if version == 3:
            add("nav.xhtml", """<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<head><title>Contents</title></head><body><nav epub:type="toc"><ol><li><a href="text.xhtml">Chapter</a></li></ol></nav></body></html>""")
        else:
            add("toc.ncx", f"""<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">
<head><meta name="dtb:uid" content="{uid}"/><meta name="dtb:depth" content="1"/>
<meta name="dtb:totalPageCount" content="0"/><meta name="dtb:maxPageNumber" content="0"/></head>
<docTitle><text>{title}</text></docTitle><navMap><navPoint id="p1" playOrder="1">
<navLabel><text>Chapter</text></navLabel><content src="text.xhtml"/></navPoint></navMap></ncx>""")


def blank_pdf():
    data = bytearray(b"%PDF-1.4\n")
    offsets = []
    for index, obj in enumerate(("Type /Catalog /Pages 2 0 R", "Type /Pages /Kids [3 0 R] /Count 1",
                                 "Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources <<>>"), 1):
        offsets.append(len(data))
        data.extend(f"{index} 0 obj\n<< /{obj} >>\nendobj\n".encode())
    start = len(data)
    data.extend(b"xref\n0 4\n0000000000 65535 f \n")
    for offset in offsets:
        data.extend(f"{offset:010} 00000 n \n".encode())
    data.extend(f"trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n".encode())
    return data


if __name__ == "__main__":
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=False)
    edition(2, "Mountain paths", "edition-two")
    edition(3, "Mountain paths", "edition-three")
    edition(3, "", "no-title")
    (out / "duplicate.epub").write_bytes((out / "edition-three.epub").read_bytes())
    (out / "broken.epub").write_bytes(b"PK\x03\x04unfinished")
    (out / "blank.pdf").write_bytes(blank_pdf())
    expected = {
        "edition-two.epub": "import separately", "edition-three.epub": "import separately",
        "no-title.epub": "filename fallback", "duplicate.epub": "skip after edition-three",
        "broken.epub": "reject", "blank.pdf": "reject in EPUB-only M1",
    }
    manifest = {name: {"sha256": hashlib.sha256((out / name).read_bytes()).hexdigest(),
                       "expected": result} for name, result in expected.items()}
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    (out / "read-only").mkdir(mode=0o555)
