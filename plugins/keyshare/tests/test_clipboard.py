import os
from pathlib import Path
import struct
import sys
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import clipboard as c


class ClipboardTest(unittest.TestCase):
    def test_bounded_frames(self):
        self.assertEqual(c.next_request(c.IDLE), (b"P", b""))
        text = "你好 🍎\nline 2".encode()
        frame = c.HEADER.pack(b"T", len(text)) + text
        for i in range(len(frame)):
            self.assertIsNone(c.next_request(frame[:i]))
        self.assertEqual(c.next_request(frame), (b"T", text))
        for header in [(b"T", 0), (b"I", c.LIMIT + 1), (b"P", 1), (b"Z", 0)]:
            with self.assertRaises(ValueError):
                c.next_request(c.HEADER.pack(*header))
        for data in [b"\xff", b"\0", b"text\0more"]:
            self.assertFalse(c.allowed(b"T", data))
        self.assertFalse(c.allowed(b"I", b"bad data"))
        png = c.PNG + b"\0\0\0\rIHDR" + struct.pack(">II", 8192, 8192) + bytes(9)
        self.assertFalse(c.allowed(b"I", png))

    def test_no_initial_read_no_echo_and_exclusions(self):
        pb, gdk = Mock(), Mock()
        selection = c.Selection(pb, "private", gdk, None)
        self.assertEqual(selection.take(), c.IDLE)
        selection.put(b"T", b"abc")
        selection.changed(pb, Mock(owner=selection.owner))
        self.assertEqual(selection.take(), c.IDLE)
        pb.wait_for_targets.assert_not_called()
        target, marker = Mock(), Mock()
        target.name.return_value = "UTF8_STRING"
        for mark in ["text/uri-list", "x-special/gnome-copied-files", "x-kde-passwordManagerHint"]:
            marker.name.return_value = mark
            pb.wait_for_targets.return_value = True, [target, marker]
            selection.changed(pb, Mock(owner="external"))
            self.assertEqual(selection.take(), c.IDLE)
        pb.wait_for_text.assert_not_called()
        pb.wait_for_targets.return_value = True, [target]
        pb.wait_for_text.return_value = "abc"
        selection.changed(pb, Mock(owner="external"))
        self.assertEqual(selection.take(), b"T\0\0\0\x03abc")
        self.assertEqual(selection.take(), c.IDLE)

    def test_only_local_active_desktop(self):
        info = f"Type=wayland\nDisplay=:0\nRemote=no\nActive=yes\nUser={os.getuid()}"
        with patch("subprocess.check_output", side_effect=["3", info]):
            self.assertEqual(c.desktop_display(allow_xwayland=True), ":0")
        for rejected in [info.replace("Active=yes", "Active=no"), info.replace("Remote=no", "Remote=yes"),
                         info.replace("User=", "User=99"), info.replace(":0", "elsewhere:0")]:
            with patch("subprocess.check_output", side_effect=["3", rejected]):
                self.assertIsNone(c.desktop_display(allow_xwayland=True))


if __name__ == "__main__":
    unittest.main()
