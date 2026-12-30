"""Run in the foreground over SSH. Only stdin can drive these two devices."""
import fcntl
import os
import select
import struct
import sys
import time
from contextlib import ExitStack

if "desktop_display" not in globals():  # Bundled inline by the SSH launcher.
    from desktop import desktop_display

# Linux uapi/linux/{input,uinput}.h, Ubuntu amd64 and arm64.
EV_KEY, EV_REL = 1, 2
REL_X, REL_Y, REL_HWHEEL, REL_WHEEL = 0, 1, 6, 8
BUTTONS = (272, 273, 274, 275, 276)
KEYS = (*range(1, 84), 86, 87, 88, *range(96, 112), 117, 119, 125, 126,
        *range(183, 191))
EVENT = struct.Struct("@llHHi")
SETUP = struct.Struct("@HHHH80sI")


def device(stack, name, keys, axes=()):
    handle = stack.enter_context(open("/dev/uinput", "wb", buffering=0))
    fcntl.ioctl(handle, 0x40045564, EV_KEY)  # UI_SET_EVBIT
    for key in keys:
        fcntl.ioctl(handle, 0x40045565, key)  # UI_SET_KEYBIT
    if axes:
        fcntl.ioctl(handle, 0x40045564, EV_REL)
        for axis in axes:
            fcntl.ioctl(handle, 0x40045566, axis)  # UI_SET_RELBIT
    fcntl.ioctl(handle, 0x405C5503, SETUP.pack(3, 1, 1, 1, name, 0))
    fcntl.ioctl(handle, 0x5501)  # UI_DEV_CREATE, destroyed on last close
    return handle


def emit(handle, *events):
    packet = b"".join(EVENT.pack(0, 0, *ev) for ev in (*events, (0, 0, 0)))
    if handle.write(packet) != len(packet):
        raise OSError("short input write")


class XPointer:
    """Use the desktop's actual cursor after X11 acceleration. Never capture input."""
    def __init__(self, name):
        import ctypes as c
        self.c = c
        self.lib = lib = c.CDLL("libX11.so.6")
        ptr, win, integer, uint = c.c_void_p, c.c_ulong, c.c_int, c.c_uint
        ip, up, wp = c.POINTER(integer), c.POINTER(uint), c.POINTER(win)
        lib.XOpenDisplay.argtypes = [c.c_char_p]
        lib.XOpenDisplay.restype = ptr
        lib.XCloseDisplay.argtypes = [ptr]
        lib.XDefaultRootWindow.argtypes = [ptr]
        lib.XDefaultRootWindow.restype = win
        lib.XGetGeometry.argtypes = [ptr, win, wp, ip, ip, up, up, up, up]
        lib.XQueryPointer.argtypes = [ptr, win, wp, wp, ip, ip, ip, ip, up]
        lib.XWarpPointer.argtypes = [ptr, win, win, integer, integer, uint, uint, integer, integer]
        lib.XSync.argtypes = [ptr, integer]
        # Use the logged-in account's normal Xlib authentication.
        self.display = lib.XOpenDisplay(name.encode("ascii"))
        if not self.display:
            raise OSError("X11 unavailable")
        self.root = lib.XDefaultRootWindow(self.display)

    def close(self):
        self.lib.XCloseDisplay(self.display)

    def geometry(self):
        c = self.c
        width, height = c.c_uint(), c.c_uint()
        if not self.lib.XGetGeometry(self.display, self.root, c.c_ulong(), c.c_int(),
                                     c.c_int(), width, height, c.c_uint(), c.c_uint()):
            raise OSError("X11 geometry unavailable")
        if not (16 <= width.value <= 32767 and 2 <= height.value <= 32767):
            raise ValueError("unsupported X11 geometry")
        return width.value, height.value

    def position(self):
        c = self.c
        x, y, mask = c.c_int(), c.c_int(), c.c_uint()
        if not self.lib.XQueryPointer(self.display, self.root, c.c_ulong(), c.c_ulong(),
                                      x, y, c.c_int(), c.c_int(), mask):
            return None
        return x.value, y.value, mask.value

    def warp(self, x, y):
        self.lib.XWarpPointer(self.display, 0, self.root, 0, 0, 0, 0, x, y)
        self.lib.XSync(self.display, 0)


def open_pointer(stack):
    import subprocess
    try:
        name = desktop_display()
        if name:
            pointer = XPointer(name)
            stack.callback(pointer.close)
            pointer.geometry()
            if pointer.position() is not None:
                return pointer
    except (OSError, AttributeError, ValueError, subprocess.SubprocessError):
        pass  # Wayland, missing Xlib or no readable desktop: keep Fn + Tab.
    return None


class Crossing:
    """Only watch briefly after Mac pointer movement towards the shared edge."""
    def __init__(self, pointer):
        self.pointer = pointer
        self.until = self.next_check = 0
        self.transfer = 0

    def enter(self, transfer, level):
        if not 1 <= abs(transfer) <= 255 or not -1 <= level <= 65535:
            raise ValueError("invalid crossing")
        self.transfer = transfer
        self.until = self.next_check = 0
        if self.pointer:
            self.width, self.height = self.pointer.geometry()
            if level >= 0:  # manual switches keep the existing Ubuntu cursor
                x = self.width - 1 - 6 if transfer < 0 else 6
                self.pointer.warp(x, round(level * (self.height - 1) / 65535))

    def motion(self, dx, held):
        if not self.pointer or not self.transfer:
            return
        if held or dx * self.transfer > 0:
            self.until = 0
        elif dx * self.transfer < 0:
            # uinput writes complete before the compositor applies motion.
            self.until = time.monotonic() + 0.080

    def delay(self, now, held):
        if held:
            self.until = 0
        if now >= self.until:
            return None
        if now < self.next_check:
            return self.next_check - now
        interval = 0.008
        point = self.pointer.position()
        if point:
            x, y, mask = point
            distance = self.width - 1 - x if self.transfer < 0 else x
            if distance <= 0 and not mask & 0x1f00:  # X11 mouse buttons 1-5
                y = max(0, min(self.height - 1, y))
                level = round(65535 * y / (self.height - 1))
                os.write(1, struct.pack(">cBH", b"B", abs(self.transfer), level))
                self.until = 0
                self.transfer = 0
                return None
            if distance <= 128:
                interval = 0.002
        self.next_check = now + interval
        return interval


class Seat:
    def __init__(self, keyboard, mouse, pointer=None):
        self.crossing = Crossing(pointer)
        self.keyboard = keyboard
        self.mouse = mouse
        self.held = set()

    def key(self, code, value):
        if code not in KEYS + BUTTONS or value not in (0, 1):
            raise ValueError("invalid key")
        if bool(value) == (code in self.held):
            return
        emit(self.mouse if code in BUTTONS else self.keyboard, (EV_KEY, code, value))
        if value:
            self.held.add(code)
        else:
            self.held.remove(code)

    def release(self):
        for code in tuple(self.held):
            self.key(code, 0)

    def dispatch(self, line):
        if line == b"p":
            os.write(1, b"P")
        elif line == b"r":
            self.release()
            self.crossing.transfer = self.crossing.until = 0
        else:
            op, x, y = line.split()
            x, y = int(x), int(y)
            if op == b"e":
                self.release()
                self.crossing.enter(x, y)
            elif not self.crossing.transfer:
                # Ignore any trailing input in flight after an edge return.
                if op not in (b"k", b"m", b"w"):
                    raise ValueError("invalid event")
            elif op == b"k":
                self.crossing.until = 0
                self.key(x, y)
            elif op in (b"m", b"w") and max(abs(x), abs(y)) <= 32767:
                ax, ay = (REL_X, REL_Y) if op == b"m" else (REL_HWHEEL, REL_WHEEL)
                emit(self.mouse, (EV_REL, ax, x), (EV_REL, ay, y))
                if op == b"m":
                    self.crossing.motion(x, self.held)
            else:
                raise ValueError("invalid event")


def serve(seat, fd=0, timeout=3):
    pending = b""
    try:
        deadline = time.monotonic() + timeout
        while True:
            now = time.monotonic()
            if now >= deadline:
                break
            delay = seat.crossing.delay(now, seat.held)
            wait = deadline - now if delay is None else min(delay, deadline - now)
            if not select.select([fd], [], [], wait)[0]:
                continue
            chunk = os.read(fd, 8192)
            deadline = time.monotonic() + timeout
            if not chunk:
                break
            *lines, pending = (pending + chunk).split(b"\n")
            if len(pending) > 48:
                raise ValueError("incomplete event")
            for line in lines:
                if len(line) > 48:
                    raise ValueError("oversized event")
                seat.dispatch(line)
    finally:
        seat.release()


def main():
    if sys.platform != "linux" or EVENT.size != 24 or SETUP.size != 92:
        os.write(1, b"L")
        return
    with ExitStack() as stack:
        try:
            keyboard = device(stack, b"Toolbox Keyboard", KEYS)
            mouse = device(stack, b"Toolbox Mouse", BUTTONS,
                           (REL_X, REL_Y, REL_HWHEEL, REL_WHEEL))
        except PermissionError:
            os.write(1, b"A")
            return
        except OSError:
            os.write(1, b"U")
            return
        time.sleep(0.8)  # allow the desktop to discover both devices
        pointer = open_pointer(stack)
        os.write(1, b"X" if pointer else b"R")
        serve(Seat(keyboard, mouse, pointer))


if __name__ == "__main__":
    main()
