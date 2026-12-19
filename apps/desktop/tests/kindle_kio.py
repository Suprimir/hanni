"""Exercise KDE's MTP protocol on a private session bus, without real USB devices."""
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import threading

from gi.repository import Gio, GLib

exe, root = sys.argv[1:]
node = Path(root) / "sys/devices/test/uevent"
node.parent.mkdir(parents=True)
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
daemon = "/modules/kmtpd"
device = daemon + "/device0"
store = device + "/storage0"
folder = (10, 0, 3, "documents", 0, 0, "inode/directory")
content = None
writes = 0
short_read = False
variant = GLib.Variant


def register(path, name, xml, props=None):
    info = Gio.DBusNodeInfo.new_for_xml(
        f'<node><interface name="org.kde.kmtp.{name}">{xml}</interface></node>'
    )
    bus.register_object(path, info.interfaces[0], method,
                        lambda *args: props[args[4]], None)


def method(conn, sender, path, interface, op, params, invocation):
    global content, writes
    args = params.unpack()
    file = (20, 10, 3, "Test.txt", len(content or b""), 0, "text/plain")
    if op in ("listDevices", "listStorages"):
        value = variant("(ao)", ([device if op == "listDevices" else store],))
    elif op == "getFileMetadata":
        entry = folder if args[0] == "/documents" else file if content else (0, 0, 0, "", 0, 0, "")
        value = variant("((uuustxs))", (entry,))
    elif op == "getFilesAndFolders":
        files = [folder] if args[0] == "/" else [file] if content else []
        value = variant("(a(uuustxs)i)", (files, 0))
    else:
        assert args[1] == "/documents/Test.txt"
        fd = invocation.get_message().get_unix_fd_list().get(args[0])
        if op == "sendFileFromFileDescriptor":
            writes += 1
            content = os.read(fd, 4096)
        else:
            os.write(fd, content[:-1] if short_read else content)
        os.close(fd)
        invocation.return_value(variant("(i)", (0,)))
        conn.emit_signal(None, store, interface, "copyFinished", variant("(i)", (0,)))
        return
    invocation.return_value(value)


register(daemon, "Daemon", '<method name="listDevices"><arg direction="out" type="ao"/></method>')
register(device, "Device", """
    <method name="listStorages"><arg direction="out" type="ao"/></method>
    <property name="udi" type="s" access="read"/>""",
    {"udi": variant("s", "/org/kde/solid/udev/sys/devices/test")})
register(store, "Storage", """
    <property name="maxCapacity" type="t" access="read"/>
    <property name="freeSpaceInBytes" type="t" access="read"/>
    <method name="getFileMetadata"><arg type="s"/><arg direction="out" type="(uuustxs)"/></method>
    <method name="getFilesAndFolders"><arg type="s"/><arg direction="out" type="a(uuustxs)"/>
        <arg direction="out" type="i"/></method>
    <method name="sendFileFromFileDescriptor"><arg type="h"/><arg type="s"/>
        <arg direction="out" type="i"/></method>
    <method name="getFileToFileDescriptor"><arg type="h"/><arg type="s"/>
        <arg direction="out" type="i"/></method>""",
    {"maxCapacity": variant("t", 20000000), "freeSpaceInBytes": variant("t", 10000000)})


def run(op, status, data=b""):
    r = subprocess.run([exe, op], input=data, capture_output=True, timeout=8,
                       env=dict(os.environ, SCENARIO="kio"))
    assert r.returncode == status, (op, status, r)
    return r.stdout.splitlines()


run("probe", 3)  # No service. Never activate one.
bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
              "RequestName", variant("(su)", ("org.kde.kmtpd5", 0)), None, 0, 3000)
loop = GLib.MainLoop()
threading.Thread(target=loop.run, daemon=True).start()
try:
    node.write_text("DEVTYPE=usb_device\nDEVNAME=bus/usb/001/004\nPRODUCT=1949/9981/1\n")
    run("probe", 3)  # Same model, different USB address.
    node.write_text(node.read_text().replace("004", "002"))
    header, = run("probe", 0)
    token = header.split()[0]
    body = b"sample"
    digest = hashlib.sha256(body).hexdigest().encode()
    payload = b"\n".join([token, b"Test.txt", digest, body])
    with subprocess.Popen([exe, "session"], env=dict(os.environ, SCENARIO="kio"),
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
        assert child.stdout.readline().strip() == header
        saved = node.read_text()
        node.write_text(saved.replace("002", "005"))
        child.communicate(payload, timeout=8)
        assert child.returncode == 5 and writes == 0
        node.write_text(saved)
    assert run("session", 0, payload) == [header, digest]
    assert run("session", 11, payload) == [header, digest]
    assert writes == 1 and content == body
    assert run("verify", 0)[1].split(b"\t")[2] == digest
    short_read = True
    run("verify", 9)  # Successful D-Bus signal alone isn't a receipt.
    print("KDE: USB matching, transfer, duplicate, verification and short read OK")
finally:
    loop.quit()
