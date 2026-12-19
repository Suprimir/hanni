"""Run with python3 apps/desktop/tests/kindle.py on Linux with libmtp/GIO headers, dbus-run-session and PyGObject."""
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
        ["pkg-config", "--cflags", "--libs", "libmtp", "gio-unix-2.0"], text=True
    ).split()
    usb = Path(tmp) / "usb"
    usb.mkdir()
    subprocess.run(["cc", f'-DHANNI_USB_ROOT="{usb}"', f'-DHANNI_SYS_ROOT="{tmp}"',
                    here.parent / "src/kindle.c", here.parent / "src/kindle_kio.c", here / "fake_mtp.c",
                    "-o", exe, *flags], check=True)
    subprocess.run(["dbus-run-session", "--", "/usr/bin/python3", here / "kindle_kio.py", exe, tmp],
                   check=True)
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
            env = dict(os.environ, XDG_STATE_HOME=str(root/"state"), FAKE_READER="1", SCENARIO="normal", CUT="100")

            def send(status, fault="normal", percent=100, name=target.name,
                     reviewed=token, body=data, digest=checksum):
                payload = b"\n".join([reviewed, name.encode(), digest, body])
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
                retry = target
                if case == "disconnect" and cut == 50:
                    state = root / "state/hanni/mtp"
                    receipt, = state.iterdir()
                    record = receipt.read_bytes()
                    assert checksum in record and b"reader" not in record
                    for fault, status in (("other-reader", 7), ("no-serial", 7),
                                          ("changed-id", 7), ("full", 8), ("read-loss", 9),
                                          ("delete-failed", 9)):
                        send(status, fault, reviewed=fresh)
                        assert target.read_bytes() == data[:expected]
                    changed = data[:-1] + bytes([data[-1] ^ 1])
                    send(7, reviewed=fresh, body=changed,
                         digest=hashlib.sha256(changed).hexdigest().encode())
                    assert target.read_bytes() == data[:expected]
                    receipt.unlink()
                    send(7, reviewed=fresh)
                    receipt.write_bytes(record)
                    os.utime(receipt, (1, 1))
                    send(7, reviewed=fresh)
                    receipt.write_bytes(record)
                    target.write_bytes(data[:expected-1] + bytes([data[expected-1] ^ 1]))
                    send(7, reviewed=fresh)
                    assert target.read_bytes() != data[:expected]
                    target.write_bytes(b"")
                    send(7, reviewed=fresh)
                    target.write_bytes(data[:expected])
                    send(9, "disconnect", 25, reviewed=fresh)
                    assert target.read_bytes() == data[:len(data)//4]
                send(0, reviewed=fresh)
                outcome = "same name recovered and verified"
            else:
                retry = target
                send(11 if expected else 0, reviewed=fresh)
                outcome = "complete copy recognized" if expected else "clean retry verified"
            send(11, name=retry.name, reviewed=fresh)
            assert hashlib.sha256(retry.read_bytes()).hexdigest().encode() == checksum
            assert set(root.iterdir()) == {original, target, root/"state"}
            assert not list((root/"state/hanni/mtp").iterdir())
            print(f"{case} {cut}%: {expected} bytes left; {outcome}")

    for point in (10, 25, 50, 75, 99):
        interruption("disconnect", point)
        interruption("kill", point)
    interruption("full", 0)
    interruption("input-eof", 0)
    interruption("space", 50)
    interruption("disconnect", 100)
    interruption("read-loss", 100)

    # Empty MTP serial: match sysfs by address across a reconnect. The
    # documents handle changes, while the partial book handle stays stable.
    for number in (2, 3):
        device = usb / str(number)
        device.mkdir()
        (device / "uevent").write_text(
            f"MAJOR=189\nDEVNAME=bus/usb/001/{number:03d}\nPRODUCT=1949/9981/223\n")
        (device / "serial").write_text("test-reader-usb\n")
    os.environ["EMPTY_MTP_SERIAL"] = "1"
    interruption("disconnect", 75)

    # Inventory and removal use the real helper, not a filesystem shortcut.
    with tempfile.TemporaryDirectory(dir=tmp) as folder:
        root = Path(folder)
        target = root / "Test.azw3"
        other = root / "Other.azw3"
        target.write_bytes(data)
        other.write_bytes(b"unrelated")
        env = dict(os.environ, FAKE_READER="1", SCENARIO="normal", XDG_STATE_HOME=str(root/"state"))

        def invoke(mode, status, payload=b"", **changes):
            result = subprocess.run([exe, mode], cwd=root, input=payload, capture_output=True,
                                    env=dict(env, **changes), timeout=10)
            assert result.returncode == status, (mode, result)
            assert other.read_bytes() == b"unrelated"
            return result.stdout.splitlines()

        listing = invoke("list", 0)
        assert len(listing) == 3 and b"100\t4000000\t-\tTest.azw3" in listing
        checked = invoke("verify", 0)
        assert b"100\t4000000\t" + checksum + b"\tTest.azw3" in checked
        invoke("verify", 9, SCENARIO="read-loss")
        print("inventory: list, SHA-256, failed readback OK")

        request = b"\n".join([token, b"100", checksum, b"Test.azw3", b""])
        invoke("remove", 6, request, RECONNECTED="1")
        invoke("remove", 6, request, SCENARIO="changed-id")
        invoke("remove", 6, request.replace(b"Test.azw3", b"../Test.azw3"))
        invoke("remove", 6, request.replace(b"Test.azw3", b"test.azw3"))
        invoke("remove", 6, request.replace(b"\n100\n", b"\n4294967295\n"))
        target.write_bytes(data[:-1] + bytes([data[-1] ^ 1]))
        invoke("remove", 6, request)
        assert target.read_bytes() != data
        target.write_bytes(data)
        invoke("remove", 9, request, SCENARIO="delete-failed")
        assert target.read_bytes() == data
        assert invoke("remove", 0, request)[1:] == [checksum]
        assert not target.exists() and len(invoke("list", 0)) == 2
        print("removal: stale review, handle, path, case, wildcard, changed bytes, failure and success OK")

        # Replay a mixed queue against storage shared by all sessions.
        def send_book(name, body, code, cover=False):
            digest = hashlib.sha256(body).hexdigest().encode()
            lines = [token, name]
            if cover:
                lines.append(b"cover 0123456789 8")
            lines.extend([digest, (jpeg if cover else b"") + body])
            reply = invoke("session", code, b"\n".join(lines), FAKE_CACHE="1")
            if code in (0, 11):
                assert reply[1] == digest
                if cover:
                    assert reply[2] == hashlib.sha256(jpeg).hexdigest().encode()

        (root / "Beta.txt").write_bytes(b"existing")
        (root / "Gamma.txt").write_bytes(b"conflict")
        send_book(b"Alpha.txt", b"new", 0)
        send_book(b"Beta.txt", b"existing", 11)
        send_book(b"Gamma.txt", b"modified", 7)
        send_book(b"Sample.azw3", book, 0, True)
        send_book(b"Sample.azw3", book, 11, True)
        assert (root / "Gamma.txt").read_bytes() == b"conflict"
        assert (root / "thumbnail_0123456789_EBOK_portrait.jpg").read_bytes() == jpeg
        assert len(invoke("verify", 0)) == 6
        print("mixed batch: new, identical, conflict, AZW3, cover, retry and count OK")
