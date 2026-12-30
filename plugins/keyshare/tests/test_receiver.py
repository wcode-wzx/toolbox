import io
import os
from pathlib import Path
import sys
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import receiver as r


def events(stream):
    return [row[2:] for row in r.EVENT.iter_unpack(stream.getvalue())]


class ReceiverTest(unittest.TestCase):
    def setUp(self):
        self.keyboard = io.BytesIO()
        self.mouse = io.BytesIO()
        self.seat = r.Seat(self.keyboard, self.mouse)
        self.seat.dispatch(b"e 1 -1")

    def test_stream(self):
        self.assertEqual((r.EVENT.size, r.SETUP.size), (24, 92))
        with patch.object(r.select, "select", return_value=([0], [], [])), \
             patch.object(r.os, "read", side_effect=[
                 b"k 2", b"9 1\nk 29 1\nk 272 1\nm -5 7\nw 0 -2\np\nr\n", b""
             ]), patch.object(r.os, "write") as send:
            r.serve(self.seat)
            send.assert_called_once_with(1, b"P")
        self.assertFalse(self.seat.held)
        sync = (0, 0, 0)
        self.assertEqual(events(self.keyboard), [(1, 29, 1), sync, (1, 29, 0), sync])
        self.assertEqual(events(self.mouse), [
            (1, 272, 1), sync, (2, 0, -5), (2, 1, 7), sync,
            (2, 6, 0), (2, 8, -2), sync, (1, 272, 0), sync
        ])

    def test_eof_and_stalled_link_release_inputs(self):
        for eof in (True, False):
            read, write = os.pipe()
            try:
                os.write(write, b"k 30 1\nk 273 1\n")
                if eof:
                    os.close(write)
                r.serve(self.seat, read, 0.02)
                self.assertFalse(self.seat.held)
                self.assertEqual(events(self.keyboard)[-2], (1, 30, 0))
                self.assertEqual(events(self.mouse)[-2], (1, 273, 0))
            finally:
                os.close(read)
                if not eof:
                    os.close(write)

    def test_invalid_frames(self):
        for line in (b"k 0 1", b"k 30 2", b"k -1 0", b"m 65536 0", b"x 0 0", b"m",
                     b"e 0 10", b"e -256 10", b"e 1 -2", b"e 2 65536"):
            with self.assertRaises(ValueError):
                self.seat.dispatch(line)
        self.assertEqual(events(self.keyboard)+events(self.mouse), [])

    def test_both_edges_and_input_after_return(self):
        for side, x, edge in ((1, 6, 0), (-1, 1913, 1919)):
            pointer = Mock()
            pointer.geometry.return_value = (1920, 1080)
            seat = r.Seat(io.BytesIO(), io.BytesIO(), pointer)
            seat.dispatch(f"e {side*7} 32768".encode())
            pointer.warp.assert_called_once_with(x, 540)
            with patch.object(r.os, "write") as send:
                pointer.position.return_value = (edge, 1079, 0)
                seat.dispatch(f"m {side} 0".encode())
                self.assertIsNone(seat.crossing.delay(r.time.monotonic(), seat.held))
                send.assert_not_called()
                seat.dispatch(f"m {-side} 0".encode())
                self.assertIsNone(seat.crossing.delay(r.time.monotonic(), seat.held))
                send.assert_called_once_with(1, b"B\x07\xff\xff")
                seat.dispatch(b"k 30 1")
                self.assertEqual(events(seat.keyboard), [])
                seat.dispatch(b"r")
                seat.dispatch(b"e 8 -1")
                pointer.warp.assert_called_once()
                seat.dispatch(b"k 30 1")
                self.assertTrue(seat.held)
                seat.dispatch(b"r")
                self.assertFalse(seat.held)

    def test_fast_sampling_only_near_the_shared_edge(self):
        for side, far, close in ((1, 1600, 40), (-1, 100, 1880)):
            pointer = Mock()
            pointer.geometry.return_value = (1920, 1080)
            crossing = r.Crossing(pointer)
            crossing.enter(side, -1)
            crossing.motion(-side, set())
            now = r.time.monotonic()
            pointer.position.return_value = (far, 123, 0)
            self.assertEqual(crossing.delay(now, set()), .008)
            pointer.position.return_value = (close, 123, 0)
            self.assertEqual(crossing.delay(now + .010, set()), .002)
            self.assertIsNone(crossing.delay(now + .090, set()))
            self.assertEqual(pointer.position.call_count, 2)

    def test_no_return_on_drag_keys_or_stale_motion(self):
        pointer = Mock()
        pointer.geometry.return_value = (1920, 1080)
        pointer.position.return_value = (0, 0, 0)
        seat = r.Seat(io.BytesIO(), io.BytesIO(), pointer)
        seat.dispatch(b"e 1 0")
        with patch.object(r.os, "write") as send:
            for code in (30, 272):
                seat.dispatch(f"k {code} 1".encode())
                seat.dispatch(b"m -10 0")
                seat.dispatch(f"k {code} 0".encode())
                self.assertIsNone(seat.crossing.delay(r.time.monotonic(), seat.held))
            seat.dispatch(b"m -10 0")
            self.assertIsNone(seat.crossing.delay(r.time.monotonic()+0.2, seat.held))
            seat.dispatch(b"m -5 0")
            pointer.position.return_value = (0, 0, 0x100)
            now = r.time.monotonic()
            self.assertIsNotNone(seat.crossing.delay(now, seat.held))
            send.assert_not_called()
            pointer.position.return_value = (0, 0, 0)
            self.assertIsNone(seat.crossing.delay(now+0.01, seat.held))
            send.assert_called_once_with(1, b"B\x01\x00\x00")

    def test_wayland_does_not_attach_to_xwayland(self):
        info = f"Type=wayland\nDisplay=:0\nRemote=no\nActive=yes\nUser={os.getuid()}"
        with patch("subprocess.check_output", side_effect=["3", info]):
            self.assertIsNone(r.desktop_display())
        self.seat.dispatch(b"m -40 0")
        self.assertIsNone(self.seat.crossing.delay(r.time.monotonic(), set()))

    def test_startup_errors(self):
        for exc, code in ((PermissionError, b"A"), (FileNotFoundError, b"U")):
            with patch.object(r.sys, "platform", "linux"), patch.object(r, "device", side_effect=exc), \
                 patch.object(r.os, "write") as send:
                r.main()
                send.assert_called_once_with(1, code)
