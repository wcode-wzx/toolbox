"""Per-connection clipboard peer. Only signal a change until the Mac is ready to read."""
import os
import struct
import sys
import time

if "desktop_display" not in globals():  # Bundled inline by the SSH launcher.
    from desktop import desktop_display

LIMIT = 8 * 1024 * 1024
HEADER = struct.Struct(">cI")
IDLE = HEADER.pack(b"P", 0)
NOTICE = HEADER.pack(b"N", 0)
PNG = b"\x89PNG\r\n\x1a\n"
EXCLUDED = ("text/uri-list", "copied-files", "file-list", "password", "keepass",
            "bitwarden", "concealed", "transient", "confidential", "sensitive",
            "x-kde-passwordmanagerhint")


def allowed(kind, data):
    if not 0 < len(data) <= LIMIT:
        return False
    if kind == b"T":
        try:
            return "\0" not in data.decode("utf-8")
        except UnicodeError:
            return False
    if kind == b"I" and len(data) >= 33 and data.startswith(PNG + b"\0\0\0\rIHDR"):
        width, height = struct.unpack_from(">II", data, 16)
        return 0 < width <= 16384 and 0 < height <= 16384 and width * height <= 16777216
    return False


def permitted(types):
    return not any(mark in name.lower() for name in types for mark in EXCLUDED)


def next_request(buf):
    if len(buf) < HEADER.size:
        return None
    kind, length = HEADER.unpack_from(buf)
    if kind == b"P" and not length:
        return kind, b""
    if kind not in (b"T", b"I") or not 0 < length <= LIMIT:
        raise ValueError("invalid frame")
    if len(buf) < HEADER.size + length:
        return None
    data = bytes(memoryview(buf)[HEADER.size:HEADER.size + length])
    if not allowed(kind, data):
        raise ValueError("invalid payload")
    return kind, data


class Selection:
    def __init__(self, board, atom, gdk, pixbuf):
        self.board = board
        self.atom = atom
        self.gdk = gdk
        self.pixbuf = pixbuf
        self.owner = None
        self.dirty = False
        board.connect("owner-change", self.changed)

    def changed(self, _board, event):
        # Ignore our own GTK invisible window, including delayed notifications.
        self.dirty = event.owner is not None and event.owner != self.owner

    def put(self, kind, data):
        if kind == b"T":
            self.board.set_text(data.decode("utf-8"), -1)
        else:
            loader = self.pixbuf.PixbufLoader.new_with_type("png")
            loader.write(data)
            loader.close()
            self.board.set_image(loader.get_pixbuf())
        self.owner = self.gdk.selection_owner_get_for_display(self.board.get_display(), self.atom)
        self.dirty = False
        if self.owner is None:
            raise RuntimeError("clipboard owner unavailable")

    def take(self):
        if not self.dirty:
            return IDLE
        self.dirty = False
        ok, targets = self.board.wait_for_targets()
        names = {t.name() for t in targets} if ok else set()
        if not permitted(names) or self.dirty:
            return IDLE
        if names.intersection({"UTF8_STRING", "TEXT", "STRING", "text/plain", "text/plain;charset=utf-8"}):
            kind = b"T"
            data = (self.board.wait_for_text() or "").encode("utf-8")
        elif "image/png" in names:
            kind = b"I"
            image = self.board.wait_for_contents(self.gdk.Atom.intern("image/png", False))
            data = image.get_data() if image and 0 < image.get_length() <= LIMIT else b""
        else:
            return IDLE
        if self.dirty or not data or not allowed(kind, data):
            return IDLE
        return HEADER.pack(kind, len(data)) + data


def serve(selection, glib):
    loop = glib.MainLoop()
    last = time.monotonic()
    buf = bytearray()
    notified = False

    def notify(*_):
        nonlocal notified
        # A single small notice can cross a Mac write without filling two
        # opposite pipes. Later copies replace the pending selection in GTK.
        if selection.dirty and not notified:
            notified = True
            try:
                if os.write(1, NOTICE) != len(NOTICE):
                    loop.quit()
            except OSError:
                loop.quit()

    def receive(_fd, condition):
        nonlocal last, notified
        try:
            if condition & (glib.IO_HUP | glib.IO_ERR):
                raise EOFError
            part = os.read(0, 65536)
            if not part:
                raise EOFError
            last = time.monotonic()
            buf.extend(part)
            frame = next_request(buf)
            if frame is None:
                return True
            kind, data = frame
            if len(buf) != HEADER.size + len(data):
                raise ValueError("unexpected second request")
            buf.clear()
            # GTK may deliver owner-change recursively during wait_for_text.
            # Do not interleave notifications with the response frame.
            notified = True
            if kind == b"P":
                reply = selection.take()
            else:
                selection.put(kind, data)
                reply = IDLE
            pending = memoryview(reply)
            while pending:
                pending = pending[os.write(1, pending):]
            notified = False
            notify()
            return True
        except Exception:
            loop.quit()
            return False

    def expire():
        if time.monotonic() - last > 12:
            loop.quit()
            return False
        return True

    selection.board.connect_after("owner-change", notify)
    glib.io_add_watch(0, glib.PRIORITY_DEFAULT, glib.IO_IN | glib.IO_HUP | glib.IO_ERR, receive)
    glib.timeout_add_seconds(2, expire)
    os.write(1, b"R")
    loop.run()


def main():
    try:
        display = desktop_display(allow_xwayland=True)
        if not display:
            raise RuntimeError
        os.environ.update(DISPLAY=display, GDK_BACKEND="x11")
        import gi
        gi.require_version("Gtk", "3.0")
        from gi.repository import Gtk, Gdk, GdkPixbuf, GLib
        if not Gtk.init_check()[0] or not Gdk.Display.get_default().supports_selection_notification():
            raise RuntimeError
        atom = Gdk.SELECTION_CLIPBOARD
        selection = Selection(Gtk.Clipboard.get(atom), atom, Gdk, GdkPixbuf)
    except Exception:
        os.write(1, b"U")
        return
    serve(selection, GLib)


if __name__ == "__main__":
    main()
