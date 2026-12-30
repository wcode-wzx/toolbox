"""Run two GTK clients on a private, single-use X11 selection over verified SSH."""
import binascii
from contextlib import ExitStack
import os
from pathlib import Path
import select
import shlex
import struct
import subprocess
import sys
import time
import uuid
import zlib


def png():
    def chunk(kind, data):
        return (struct.pack(">I", len(data)) + kind + data +
                struct.pack(">I", binascii.crc32(kind + data)))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 3, 2, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress((b"\x00" + b"\x10\x20\x30" * 3) * 2))
            + chunk(b"IEND", b""))


def read_exact(peer, length):
    result = bytearray()
    while len(result) < length:
        if not select.select([peer.stdout], [], [], 8)[0]:
            raise TimeoutError("No response")
        data = os.read(peer.stdout.fileno(), length - len(result))
        if not data:
            raise EOFError("Unexpected disconnect")
        result.extend(data)
    return bytes(result)


def request(peer, kind=b"P", data=b""):
    frame = struct.pack(">cI", kind, len(data)) + data
    peer.stdin.write(frame[:2])
    peer.stdin.flush()
    peer.stdin.write(frame[2:])
    peer.stdin.flush()
    kind, size = struct.unpack(">cI", read_exact(peer, 5))
    if (kind, size) == (b"N", 0):
        kind, size = struct.unpack(">cI", read_exact(peer, 5))
    assert size <= 8 * 1024 * 1024
    return kind, read_exact(peer, size)


def main(destination):
    root = Path(__file__).resolve().parents[1]
    payload = (root / "desktop.py").read_text() + "\n" + (root / "clipboard.py").read_text()
    name = "TOOLBOX_TEST_" + uuid.uuid4().hex
    payload = payload.replace("Gdk.SELECTION_CLIPBOARD", f"Gdk.Atom.intern('{name}', False)")
    if "Gdk.SELECTION_CLIPBOARD" in payload or payload.count(name) != 1:
        raise RuntimeError("Private selection unavailable")
    with ExitStack() as stack:
        def start():
            peer = stack.enter_context(subprocess.Popen([
                "/usr/bin/ssh", "-T", "-a", "-x", "-S", "none",
                "-oBatchMode=yes", "-oStrictHostKeyChecking=yes",
                "-oClearAllForwardings=yes", "-oConnectTimeout=6", "--", destination,
                "exec /usr/bin/python3 -I -u -c " + shlex.quote(payload)],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE))
            assert read_exact(peer, 1) == b"R"
            return peer

        idle = (b"P", b"")
        a = start()
        assert request(a, b"T", b"pre-existing marker") == idle
        b = start()
        time.sleep(.1)
        assert not select.select([a.stdout, b.stdout], [], [], 0)[0], "unexpected initial notice"
        assert request(b) == request(a) == idle
        for src, dest, kind, data in [
            (a, b, b"T", "中文 🍏\nline 2".encode()),
            (b, a, b"T", b"Ubuntu to Mac\n" * 32768),
            (a, b, b"I", png()), (b, a, b"I", png()),
            (a, b, b"T", b"same"), (a, b, b"T", b"same")]:
            assert request(src, kind, data) == idle
            assert read_exact(dest, 5) == struct.pack(">cI", b"N", 0)
            result, copied = request(dest)
            assert result == kind, "missing copy"
            if kind == b"I":
                assert copied[:24] == data[:24]
            else:
                assert copied == data
            assert request(src) == request(dest) == idle, "clipboard echo"
        # Deliberately leave a notice in flight while the peer copies again.
        for marker in (b"one", b"two", b"three"):
            assert request(a, b"T", marker) == idle
        assert request(b) == (b"T", b"three")
        assert request(b) == idle
        assert request(a, b"T", b"earlier") == idle
        assert request(b, b"T", b"later") == idle
        assert request(a) == (b"T", b"later")
        assert request(b) == idle
        for peer in (a, b):
            peer.stdin.close()
            assert peer.wait(timeout=3) == 0
    print("Private GTK selections over SSH: startup, both directions, Unicode, 448 KiB, PNG, duplicates, no echo and clean disconnect passed")


if __name__ == "__main__":
    main(sys.argv[1])
