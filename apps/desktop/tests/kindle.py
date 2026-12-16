"""Run with python3 apps/desktop/tests/kindle.py on Linux with libmtp headers."""
import hashlib
import os
import signal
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

    # Persist device bytes across fresh helper processes. This is synthetic
    # binary transport data, not a book for testing Kindle rendering.
    data = bytes(60) + b"BOOKMOBI" + hashlib.shake_256(b"Hanni MTP").digest(4_000_000 - 68)
    checksum = hashlib.sha256(data).hexdigest().encode()
    print("Synthetic bytes:", len(data), "SHA-256:", checksum.decode())

    def interruption(case, cut):
        with tempfile.TemporaryDirectory(dir=tmp) as folder:
            root = Path(folder)
            original = root / "Other.azw3"
            original.write_bytes(b"unrelated")
            target = root / "Test.azw3"
            env = dict(os.environ, FAKE_READER="1", SCENARIO="normal", CUT="100")

            def send(status, fault="normal", percent=100, name=target.name,
                     reviewed=token, body=data):
                payload = b"\n".join([reviewed, name.encode(), checksum, body])
                result = subprocess.run(
                    [exe, "session"], cwd=root, input=payload, capture_output=True,
                    env=dict(env, SCENARIO=fault, CUT=str(percent)), timeout=15)
                assert result.returncode == status, (case, cut, status, result)
                lines = result.stdout.splitlines()
                assert lines[1:] == ([checksum] if status in (0, 11) else []), result
                assert original.read_bytes() == b"unrelated"

            if case == "input-eof":
                send(10, body=data[:len(data) // 2])
            else:
                status = {"kill": -signal.SIGKILL, "full": 8}.get(case, 9)
                send(status, case, cut)
            expected = len(data) * cut // 100
            assert target.exists() == bool(expected)
            if expected:
                assert target.read_bytes() == data[:expected]

            # Reconnect at a different address. A stale review cannot write.
            env["RECONNECTED"] = "1"
            send(6)
            fresh = subprocess.check_output([exe, "probe"], env=env, cwd=root).split()[0]
            assert fresh != token
            if 0 < expected < len(data):
                send(7, reviewed=fresh)
                assert target.read_bytes() == data[:expected]
                retry = root / "Retry.azw3"
                send(0, name=retry.name, reviewed=fresh)
                outcome = "same name blocked; partial retained; new name verified"
            else:
                retry = target
                send(11 if expected else 0, reviewed=fresh)
                outcome = "complete copy recognized" if expected else "clean retry verified"
            send(11, name=retry.name, reviewed=fresh)
            assert hashlib.sha256(retry.read_bytes()).hexdigest().encode() == checksum
            assert set(root.iterdir()) == {original, target, retry}
            print(f"{case} {cut}%: {expected} bytes left; {outcome}")

    for point in (10, 25, 50, 75, 99):
        interruption("disconnect", point)
        interruption("kill", point)
    interruption("full", 0)
    interruption("input-eof", 0)
    interruption("space", 50)
    interruption("disconnect", 100)
    interruption("read-loss", 100)
