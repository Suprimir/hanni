"""Show a book through the framed transport of hanni-layout. Usage: publisher.py COMMAND..."""
import json
import re
import signal
import struct
import subprocess
import sys


def limit(seconds):
    if hasattr(signal, "alarm"):  # Windows does not have it.
        signal.alarm(seconds)


def frame(data):
    return struct.pack(">I", len(data)) + data


# Exercise the real framed transport, including a chapter with two TOC targets.
def viewport(process, op="layout", anchor=0, pages=1, original=0, delta=0,
             shift=0, width=540, height=370, fragment="", quote="", theme=0, marks=None, pick=None):
    request = dict(op=op, anchor=anchor, shift=shift, w=width, h=height, path="book.xhtml",
                   fragment=fragment, quote=quote, delta=delta, marks=marks, pick=pick,
                   style=[original, pages, 20, 0, 1, theme, 1, 0])
    process.stdin.write(json.dumps(request).encode() + b"\n")
    process.stdin.flush()
    length, = struct.unpack(">I", process.stdout.read(4))
    report = json.loads(process.stdout.read(length))
    if op == "preview":
        return report, None  # Geometry only, no RGBA transfer during a drag.
    image = process.stdout.read(4 * width * height)
    assert len(image) == 4 * width * height
    assert len(set(image[::4])) > 2, "Blank page"
    return report, image


def check_links(command):
    limit(30)
    header = dict(count=2, sections=[["book.xhtml", "", "First"], ["next.xhtml", "", "Next"]])
    doc = ('<html xmlns="http://www.w3.org/1999/xhtml"><body>'
           '<p><a href="next.xhtml">Go to B</a> <a href="https://example.org">Example</a></p>'
           '<p><a href="file:///tmp/private">Local file</a></p></body></html>')
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
        proc.stdin.write(frame(json.dumps(header).encode()))
        for name, _, _ in header["sections"]:
            proc.stdin.write(frame(name.encode()) + frame(doc.encode()))
        for pages in (0, 1):
            for original in (0, 1):
                page, _ = viewport(proc, pages=pages, original=original)
                internal, external = page["links"]
                assert internal["target"] == {"chapter": "next.xhtml", "part": ""}
                assert internal["text"] == "Go to B", internal
                assert external["target"] == "https://example.org"
                assert external["text"] == "Example", external
        proc.stdin.close()
        assert proc.wait(timeout=5) == 0
    limit(0)


def check_layout(command):
    limit(30)
    paragraphs = "".join(
        f'<p id="s{i}">Line{i:03} another line of text for reflow.</p>'
        for i in range(80))
    doc = ('<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Test</title>'
           '<style>p{color:green;font-size:16px}</style></head>'
           '<body><a href="#s40">Go to second half</a>' + paragraphs + '</body></html>')
    header = dict(count=1, sections=[["book.xhtml", "", "First"],
                                     ["book.xhtml", "s40", "Second"]])
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
        proc.stdin.write(frame(json.dumps(header).encode()) + frame(b"book.xhtml") +
                         frame(doc.encode()))
        first, pixels = viewport(proc)
        assert pixels[:3] == bytes.fromhex("fffefa")
        for theme, rgb in [(2, "202522"), (1, "f6ead1"), (0, "fffefa")]:
            page, recolored = viewport(proc, theme=theme)
            assert recolored[:3] == bytes.fromhex(rgb)
            assert page["text"] == first["text"]
        link = first["links"][0]
        assert link["target"] == {"chapter": "book.xhtml", "part": "s40"}, link
        assert link["text"] == "Go to second half", link
        assert first["page"] == 1 and first["count"] > 2
        offsets = [word[0] for word in first["words"]]
        assert len(offsets) > 20 and offsets == sorted(set(offsets))
        assert all(w > 0 and h > 0 for _, _, _, w, h in first["words"])
        x, y, w, h = link["boxes"][0]
        right, bottom = x + w, y + h
        points = [x+1, y+4, right-1, bottom-4]
        short, _ = viewport(proc, "preview", pick=[x+1, y+4, x+12, y+4])
        preview, _ = viewport(proc, "preview", pick=points)
        reverse, _ = viewport(proc, "preview", pick=points[2:] + points[:2])
        assert preview == reverse and preview["boxes"]
        assert short["boxes"][0][2] < preview["boxes"][0][2]
        multiline, _ = viewport(proc, "preview", pick=[x+1, y+4, right, bottom+60])
        assert len(multiline["boxes"]) > 1
        selected, _ = viewport(proc, "select", pick=points)
        assert preview["selection"] == selected["selection"]
        assert preview["boxes"] == selected["boxes"]
        def shown(report, picked):
            return next(c[2] for c in report["copies"] if c[:2] == picked[:2])
        assert shown(selected, selected["selection"]) == "Go to second half"
        across, _ = viewport(proc, "select", pick=[x+1, y+4, right, bottom+60])
        raw = across["selection"]
        assert "halfLine000" in raw[2]  # Stored quotes keep the original offsets.
        copied = shown(across, raw)
        assert "Go to second half\n" in copied and "reflow.\n" in copied, copied
        saved, _ = viewport(proc, marks=[[raw[0], raw[1], 1]])
        assert shown(saved, raw) == copied
        # Letting go between two paragraphs, or beside them, does not cut a word.
        lines = sorted({(word[2], word[4]) for word in first["words"]})
        gap = (lines[1][0] + lines[1][1] + lines[2][0]) / 2
        for end in range(int(x) + 20, int(x) + 200, 7):
            for y_end in (gap - 1, gap, gap + 1):
                cut, _ = viewport(proc, "preview", pick=[x+1, y+4, end, y_end])
                chosen = cut["selection"][2]
                # The words of the first two paragraphs, which follow each other without a space.
                assert re.fullmatch(r"Go to second half(Line\d{3}( another| line| of| text| for|"
                                    r" reflow\.?(?=Line|$))*)*", chosen), chosen
        print("Drag preview: expanding, reverse, multiline and release ranges passed")
        a, b, quote = selected["selection"]
        assert quote == "Go to second half", selected
        for color, rgb in enumerate(["ffe184", "9fe1b6", "a5d5ff", "ffb7ce"], 1):
            marked, image = viewport(proc, original=color % 2, pages=color // 3,
                                     marks=[[a, b, color]])
            assert bytes.fromhex(rgb + "ff") in image, color
            assert quote in marked["text"]
            box = marked["links"][0]["boxes"][0]
            assert marked["visible"] == [[a, b, [box]]]
        transient, _ = viewport(proc, marks=[[a, b, 5]])
        assert not transient["visible"]
        # A highlight whose offsets are off is found again by its text, and one that is not in the
        # chapter stays where it was.
        found, _ = viewport(proc, marks=[[a + 3, b + 3, 1, 0, quote], [a, b, 2, 0, "Elsewhere"]])
        assert found["moved"] == [[0, a + 3, b + 3, a, b]]
        assert [mark[:2] for mark in found["visible"]] == [[a, b], [a, b]]
        away, _ = viewport(proc, "turn", delta=1, marks=[[a, b, 1]])
        assert not away["visible"]
        _, clear = viewport(proc)
        assert bytes.fromhex("ffb7ceff") not in clear
        print("Selection, four persistent highlight colors and removal passed")
        second, next_pixels = viewport(proc, "turn", delta=1)
        assert second["page"] == 2 and pixels != next_pixels
        # Back-to-back proof requests must never capture the prior viewport.
        for index in [0, 1] * 6:
            proof, frame_pixels = viewport(proc, "proof", delta=index)
            assert proof["page"] == index + 1 and proof["count"] == first["count"]
            assert frame_pixels == (pixels if index == 0 else next_pixels), index
        print("Proof: 12 absolute turns matched reader pixels")
        target = second["text"].split()[0]
        for pages, original, width in [(0, 1, 600), (1, 1, 500), (1, 0, 540)]:
            result, _ = viewport(proc, anchor=second["anchor"], pages=pages,
                                 original=original, width=width)
            assert target in result["text"], (target, result)
        assert result["page"] == 2
        for width in [1100, 540, 900]:
            resized = viewport(proc, width=width)
            assert resized == viewport(proc, width=width), f"Stale layout at {width}"
        # Every answer shows its own request at once, without the mark that proves it.
        for theme, rgb in [(1, "f6ead1"), (2, "202522"), (0, "fffefa")] * 5:
            _, image = viewport(proc, width=900 + 60 * theme, theme=theme)
            row = 4 * (900 + 60 * theme)
            assert image[:16] == image[row:row + 16] == bytes.fromhex(rgb + "ff") * 4
        print("Resize: the first frame already uses the new size")
        jumped, _ = viewport(proc, "link", quote="s40")
        assert "Line040" in jumped["text"]
        last, _ = viewport(proc, "last")
        assert last["page"] == last["count"] and "Line079" in last["text"], last
        # The progress bar and the page it opens agree.
        for page in (1, 2, last["count"]):
            there, _ = viewport(proc, "jump", delta=round(page / last["count"] * 10000 - .5))
            assert there["page"] == page, (page, there["page"])
        # The last page lines up like the others, and going back does not skip any.
        for margin_width in (540, 900):
            here, _ = viewport(proc, "start", width=margin_width)
            edges, order = [], []
            while True:
                edges.append(min(word[1] for word in here["words"]))
                order.append(here["page"])
                if here["bottom"]:
                    break
                here, _ = viewport(proc, "turn", delta=1, width=margin_width)
            assert max(edges) - min(edges) < 1, edges
            assert order == list(range(1, here["count"] + 1)), order
            for page in reversed(order[:-1]):
                here, _ = viewport(proc, "turn", delta=-1, width=margin_width)
                assert here["page"] == page, (here["page"], page)
        start, _ = viewport(proc, "start", pages=0)
        scrolled, dark = viewport(proc, "scroll", pages=0, delta=320, theme=2)
        assert scrolled["anchor"] > start["anchor"]
        assert dark[:3] == bytes.fromhex("202522")
        proc.stdin.close()
        assert proc.wait(timeout=5) == 0
        print("Layout: links, page turns, anchors, resize, style, scroll and final page passed")
    limit(0)


def check_place(command):
    """Closing and opening a book shows the same screen, also on a picture without text."""
    limit(60)
    art = (b'<svg xmlns="http://www.w3.org/2000/svg" width="600" height="900">'
           b'<rect width="600" height="900" fill="teal"/>'
           b'<circle cx="300" cy="450" r="250" fill="#a0b0c0"/></svg>')
    text = "".join(f"<p>Line{i:03} {'some words to wrap ' * 9}</p>" for i in range(12))
    doc = ('<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Test</title></head><body>'
           f'{text}<div><img src="art.svg"/></div>{text}</body></html>')
    header = dict(count=2, sections=[["book.xhtml", "", "First"]])

    def opened():
        proc = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        proc.stdin.write(frame(json.dumps(header).encode()) + frame(b"book.xhtml") +
                         frame(doc.encode()) + frame(b"art.svg") + frame(art))
        return proc

    def picture(report):
        return next((word[1:] for word in report["words"] if word[0] == -1), None)

    held = set()
    with opened() as reading, opened() as again:
        for pages in (0, 1):
            here, image = viewport(reading, pages=pages)
            # A quarter of a screen lands on every place where the page number changes.
            while not here["bottom"]:
                here, image = viewport(reading, "turn" if pages else "scroll", pages=pages,
                                       delta=1 if pages else 82)
                place = dict(anchor=here["anchor"], shift=here["shift"], pages=pages)
                viewport(again, "start", pages=pages)
                back, same = viewport(again, **place)
                assert back["page"] == here["page"], (place, here["page"], back["page"])
                assert (back["anchor"], back["shift"]) == (here["anchor"], here["shift"])
                moved = [abs(a[2] - b[2]) for a, b in zip(here["words"], back["words"])]
                assert moved and max(moved) <= 1, (place, max(moved, default=None))
                if pages:
                    assert same == image, place
                if here["anchor"] >= 1_500_000_000:
                    held.add(pages)
                    # Another way to read, another text size or width: still the picture.
                    for change in (dict(pages=1 - pages), dict(width=700), dict(original=1)):
                        other, _ = viewport(again, **{**place, **change})
                        assert picture(other), (place, change)
        assert held == {0, 1}, held
        for proc in (reading, again):
            proc.stdin.close()
    print("Place: every screen of both ways to read comes back, with and without text")
    limit(0)


check_links(sys.argv[1:])
check_layout(sys.argv[1:])
check_place(sys.argv[1:])
