"""Run with python3 apps/desktop/tests/kindle.py on Linux with libmtp headers."""
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile

here = Path(__file__).resolve().parent
with tempfile.TemporaryDirectory() as tmp:
    exe = Path(tmp) / "hanni-mtp"
    flags = subprocess.check_output(
        ["pkg-config", "--cflags", "--libs", "libmtp", "glib-2.0"], text=True
    ).split()
    subprocess.run(["cc", here.parent / "src/kindle.c", here / "fake_mtp.c",
                    "-o", exe, *flags], check=True)
    token, free = subprocess.check_output([exe, "probe"]).split()
    assert free == b"9999999"

    def check(case, expected, content=b"abc", connection=token, name=b"Viaje.txt"):
        digest = hashlib.sha256(content).hexdigest().encode()
        payload = b"\n".join([connection, name, digest, content])
        result = subprocess.run([exe, "session"], input=payload, capture_output=True,
                                env=dict(os.environ, SCENARIO=case))
        assert result.returncode == expected, (case, result)
        if expected in (0, 11):
            assert result.stdout.splitlines() == [token + b" " + free, digest]
        print(case, "OK")

    check("copy", 0, "﻿Estación\r\n".encode())
    check("fixed", 0)
    check("binary", 0, bytes(60) + b"BOOKMOBI" + bytes(32), name=b"Book.azw3")
    check("wrong-type", 10, b"wrong", name=b"Book.azw3")
    check("existing", 11)
    check("existing", 7, b"xyz")
    check("existing", 7, b"abc123")
    check("changed", 6, connection=b"1:4:3:99999999")
    check("multiple", 2)
    check("locked", 4)
    check("full", 8)
    check("invalid", 10, name=b"../other.txt")
    for failure in ("short", "corrupt", "disconnect"):
        check(failure, 9)

    # A failed thumbnail must not invalidate an already verified book.
    book = bytes(60) + b"BOOKMOBI" + bytes(32)
    jpeg = b"\xff\xd8test\xff\xd9"
    digest = hashlib.sha256(book).hexdigest().encode()
    for case in ("cover", "cover-conflict", "missing-cache"):
        payload = b"\n".join([token, b"Book.azw3", b"cover 123456ABCD 8", digest, jpeg + book])
        result = subprocess.run([exe, "session"], input=payload, capture_output=True,
                                env=dict(os.environ, SCENARIO=case))
        assert result.returncode == 0, result
        expected = [token + b" " + free, digest]
        if case == "cover":
            expected.append(hashlib.sha256(jpeg).hexdigest().encode())
        assert result.stdout.splitlines() == expected, result
        print(case, "OK")
